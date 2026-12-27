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
    Some(Part { view, graph: graph?, inputs, names })
}

pub(super) fn independent(p: &Project) -> Option<(View, Graph)> {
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
    // Keep tests contiguous and in source order, after all other nodes.
    let first = parts.iter().map(|part| part.graph.nodes.len() - part.graph.tests.len()).sum::<usize>();
    let mut view = View { paths: vec![String::new()], definitions: vec![], tests: vec![], imports: vec![] };
    let mut nodes = Vec::with_capacity(first);
    let mut tests = vec![];
    let mut inputs = vec![];
    for Part { view: mut v, graph, inputs: files, .. } in parts {
        let offset = view.tests.len();
        for d in &mut v.definitions { d.file += offset; }
        view.paths.extend(v.paths.into_iter().skip(1).take(v.tests.len()));
        view.tests.extend(v.tests);
        view.definitions.extend(v.definitions);
        inputs.extend(files);
        let base = nodes.len();
        let test = first + tests.len();
        for (i, mut node) in graph.nodes.into_iter().enumerate() {
            if node.file != 0 { node.file += offset; }
            for (user, _) in &mut node.users {
                *user = if graph.tests.contains(user) {
                    test + (*user - graph.tests.start)
                } else if *user < graph.tests.start {
                    base + *user
                } else {
                    base + *user - graph.tests.len()
                };
            }
            if graph.tests.contains(&i) { tests.push(node); } else { nodes.push(node); }
        }
    }
    nodes.extend(tests);
    let graph = Graph { tests: first..nodes.len(), nodes };
    cache::save(p, &view, &graph, inputs.into_iter());
    Some((view, graph))
}
