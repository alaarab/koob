//! For large directories, try checking disjoint sets of files in parallel.
//! Keep the answers only if every set checked on its own AND no declaration
//! could mean anything in another set. Otherwise check the project as usual.
use super::{cache, Graph, View};
use crate::project::{find, Project};
use std::collections::HashSet;
use std::path::PathBuf;

struct Part {
    view: View,
    graph: Graph,
    encoded: Vec<u8>,
    inputs: Vec<(PathBuf, blake3::Hash)>,
    names: HashSet<String>,
}

fn check(paths: &[PathBuf]) -> Option<Part> {
    let mut p = Project::open("", false);
    p.references = true;
    p.refresh_files(paths.to_vec()).ok()?;
    // Imports, pages and user-defined list operations can affect how
    // another file is read, before the checker even sees its names.
    let (operations, modules) = p.operations();
    if modules || !operations.is_empty() || p.parsed_files().any(|(_, f)| f.page) {
        return None;
    }
    let mut graph = None;
    p.checked(|prog| graph = Some(Graph::new(prog))).ok()?;
    let view = View::new(&p);
    let inputs = p.source_hashes().collect();
    let names = p.names.spellings().map(String::from).collect();
    let graph = graph?;
    let encoded = cache::encode(&view, &graph);
    Some(Part { view, graph, inputs, names, encoded })
}

pub(super) fn independent(p: &Project) -> Option<Vec<(View, Graph)>> {
    let mut paths = vec![];
    find(&p.dir, &mut paths).ok()?;
    let workers = std::thread::available_parallelism().ok()?.get().min(4);
    if workers < 2 || paths.len() < workers ||
        paths.iter().map(|f| f.metadata().map_or(0, |m| m.len())).sum::<u64>() < 512 * 1024 {
        return None;
    }
    paths.sort();
    let parts = std::thread::scope(|scope| {
        let workers = paths.chunks(paths.len().div_ceil(workers)).map(|chunk| {
            std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(scope, || check(chunk)).ok()
        }).collect::<Option<Vec<_>>>()?;
        workers.into_iter().map(|w| w.join().ok()?).collect::<Option<Vec<_>>>()
    })?;
    for (i, part) in parts.iter().enumerate() {
        for d in &part.view.definitions {
            // Includes library names, duplicate definitions and even local
            // variables that happen to have the name of a global elsewhere.
            if d.name.contains('.') || d.name == "FLOAT_BITS" ||
                parts.iter().enumerate().any(|(j, other)| i != j && other.names.contains(&d.name)) {
                return None;
            }
        }
    }
    if parts.iter().map(|part| part.view.definitions.len()).sum::<usize>() >= cache::MINIMUM {
        let inputs = parts.iter().flat_map(|part| part.inputs.iter().cloned());
        let groups: Vec<_> = parts.iter().map(|part| part.encoded.as_slice()).collect();
        cache::save(p, inputs, &groups);
    }
    Some(parts.into_iter().map(|part| (part.view, part.graph)).collect())
}
