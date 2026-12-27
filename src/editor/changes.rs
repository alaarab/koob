//! Reuse checked files only across a cut with no names crossing it. Keep both
//! sides of every call together, including calls removed by the current edit.
use crate::project::Project;
use crate::syntax::{File, Sym};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

pub(super) struct Checked {
    inputs: Vec<(PathBuf, blake3::Hash)>,
    owners: HashMap<Sym, usize>,
    links: Vec<Vec<usize>>,
    counts: Vec<usize>,
}

fn neighbours(file: &File, owners: &HashMap<Sym, usize>, i: usize) -> Vec<usize> {
    let prints = file.funcs.iter().map(|f| &f.print)
        .chain(file.tests.iter().map(|t| &t.print))
        .chain(file.consts.iter().map(|c| &c.print))
        .chain(file.structs.iter().map(|s| &s.print))
        .chain(file.enums.iter().map(|e| &e.print));
    let found: HashSet<_> = prints.flat_map(|p| &p.names).filter_map(|n| owners.get(n).copied()).filter(|&j| j != i).collect();
    found.into_iter().collect()
}

fn ordinary(file: &File) -> bool {
    !file.page && file.imports.is_empty() && file.rules.is_empty() &&
        file.funcs.iter().all(|f| f.types.is_empty() && !f.takes_functions())
}

impl Checked {
    pub fn new(project: &Project) -> Option<Self> {
        let inputs: Vec<_> = project.source_hashes().collect();
        if inputs.len() < 2 || !project.independent_syntax() {
            return None;
        }
        let mut owners = HashMap::new();
        let mut counts = vec![0; inputs.len() + 1];
        for (i, _, file, sites, _) in project.documents() {
            if !ordinary(file) { return None; }
            counts[i] = sites.definitions.len();
            for &n in sites.definitions.keys() {
                let name = project.names.get(n);
                if name.contains('.') || name == "FLOAT_BITS" || owners.insert(n, i).is_some() {
                    return None;
                }
            }
        }
        let mut links = vec![vec![]; inputs.len() + 1];
        for (i, file) in project.parsed_files() {
            links[i] = neighbours(file, &owners, i);
        }
        Some(Self { inputs, owners, links, counts })
    }

    /// Only a successful check can become the basis of a later edit.
    pub fn advance(&mut self, project: &Project) {
        for ((i, file), (_, hash)) in project.parsed_files().zip(project.source_hashes()) {
            if hash != self.inputs[i - 1].1 {
                self.inputs[i - 1].1 = hash;
                self.links[i] = neighbours(file, &self.owners, i);
            }
        }
    }

    /// All files on a new declaration, a new directory layout, or any feature
    /// that can affect another file without naming one of its definitions.
    pub fn affected(&self, project: &Project) -> Option<Vec<bool>> {
        let n = self.inputs.len();
        let mut active = vec![false; n + 1];
        let mut graph = vec![vec![]; n + 1];
        let mut changed = vec![false; n + 1];
        let mut inputs = project.source_hashes();
        for (i, (path, hash)) in self.inputs.iter().enumerate() {
            let (now, h) = inputs.next()?;
            if *path != now { return None; }
            changed[i + 1] = *hash != h;
        }
        if inputs.next().is_some() { return None; }
        let mut count = 0;
        for (i, _, file, sites, _) in project.documents() {
            count += 1;
            // Tests, constants and types always stay in the program. Only
            // previously checked, unrelated functions can be left out.
            active[i] = changed[i] || !file.tests.is_empty() || !file.consts.is_empty()
                || !file.structs.is_empty() || !file.enums.is_empty();
            let mut join = |j: usize| {
                graph[i].push(j);
                graph[j].push(i);
            };
            self.links[i].iter().copied().for_each(&mut join);
            if changed[i] {
                if !ordinary(file) || sites.definitions.keys().any(|s| self.owners.get(s) != Some(&i)) ||
                    self.counts[i] != sites.definitions.len() {
                    return None;
                }
                neighbours(file, &self.owners, i).into_iter().for_each(join);
            }
        }
        // An unfinished file must go through normal diagnostics.
        if count != n { return None; }
        let mut work: Vec<_> = (1..=n).filter(|&i| active[i]).collect();
        while let Some(i) = work.pop() {
            for &j in &graph[i] {
                if !std::mem::replace(&mut active[j], true) {
                    work.push(j);
                }
            }
        }
        Some(active)
    }
}
