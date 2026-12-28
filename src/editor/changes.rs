//! Include every dependency of a checked file. Also follow edges back to
//! callers unless their only link is an unchanged, self-contained function.
use crate::project::Project;
use crate::syntax::{File, Sym};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

pub(super) struct Checked {
    inputs: Vec<(PathBuf, blake3::Hash)>,
    owners: HashMap<Sym, usize>,
    links: Vec<Vec<(Sym, usize)>>,
    leaves: HashMap<Sym, [u8; 32]>,
    counts: Vec<usize>,
    types: Vec<Vec<[u8; 32]>>,
}

fn type_declarations(file: &File) -> Vec<[u8; 32]> {
    file.structs.iter().map(|s| s.print.tokens).chain(file.enums.iter().map(|e| e.print.tokens)).collect()
}

fn neighbours(file: &File, owners: &HashMap<Sym, usize>, i: usize) -> Vec<(Sym, usize)> {
    let prints = file.funcs.iter().map(|f| &f.print)
        .chain(file.tests.iter().map(|t| &t.print))
        .chain(file.consts.iter().map(|c| &c.print))
        .chain(file.structs.iter().map(|s| &s.print))
        .chain(file.enums.iter().map(|e| &e.print));
    let found: HashSet<_> = prints.flat_map(|p| &p.names)
        .filter_map(|&n| Some((n, *owners.get(&n)?))).filter(|&(_, j)| j != i).collect();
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
        let links = vec![vec![]; inputs.len() + 1];
        let types = vec![vec![]; inputs.len() + 1];
        let mut checked = Self { inputs, owners, links, counts, types, leaves: HashMap::new() };
        for (i, file) in project.parsed_files() {
            checked.types[i] = type_declarations(file);
            checked.record(i, file);
        }
        Some(checked)
    }

    fn record(&mut self, i: usize, file: &File) {
        self.links[i] = neighbours(file, &self.owners, i);
        for f in &file.funcs {
            // No other project declaration can change the meaning of this
            // function, including through its parameter and return types.
            if f.print.names.iter().all(|&n| n == f.name || !self.owners.contains_key(&n)) {
                self.leaves.insert(f.name, f.print.tokens);
            }
        }
    }

    /// Only a successful check can become the basis of a later edit.
    pub fn advance(&mut self, project: &Project) {
        for ((i, file), (_, hash)) in project.parsed_files().zip(project.source_hashes()) {
            if hash != self.inputs[i - 1].1 {
                self.inputs[i - 1].1 = hash;
                self.leaves.retain(|n, _| self.owners[n] != i);
                self.record(i, file);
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
        let mut same = HashSet::new();
        for (i, _, file, sites, _) in project.documents() {
            count += 1;
            // Tests, constants and types always stay in the program.
            active[i] = changed[i] || !file.tests.is_empty() || !file.consts.is_empty()
                || !file.structs.is_empty() || !file.enums.is_empty();
            if changed[i] {
                // An object literal can depend on a declaration solely by
                // its field names. No name edge leads back to that literal.
                if type_declarations(file) != self.types[i] { return None; }
                if !ordinary(file) || sites.definitions.keys().any(|s| self.owners.get(s) != Some(&i)) ||
                    self.counts[i] != sites.definitions.len() {
                    return None;
                }
                for f in &file.funcs {
                    if self.leaves.get(&f.name) == Some(&f.print.tokens) {
                        same.insert(f.name);
                    }
                }
                // New dependencies are needed too, even if they weren't reachable before.
                graph[i].extend(neighbours(file, &self.owners, i).into_iter().map(|(_, j)| j));
            }
        }
        // An unfinished file must go through normal diagnostics.
        if count != n { return None; }
        for (i, links) in self.links.iter().enumerate() {
            for &(name, j) in links {
                graph[i].push(j);
                let unchanged = if changed[j] { same.contains(&name) } else { self.leaves.contains_key(&name) };
                if !unchanged {
                    graph[j].push(i);
                }
            }
        }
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
