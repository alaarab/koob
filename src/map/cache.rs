//! Reuse the checked graph for different queries on a large, unchanged
//! directory. A timestamp is insufficient even on a local filesystem.
//! Only a fresh compiler check may produce the index. Never use it to
//! compile a program, skip a test or decide which replays to run.
use super::{graph::Node, Definition, Graph, Import, View};
use crate::{project::{find, Project}, NAME};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

fn path(p: &Project) -> PathBuf {
    p.dir.join(format!(".{NAME}-map-cache"))
}

fn key(files: impl Iterator<Item = (PathBuf, blake3::Hash)>) -> blake3::Hasher {
    let mut h = blake3::Hasher::new();
    h.update(env!("BUILD_ID").as_bytes());
    for (path, content) in files {
        let bytes = path.as_os_str().as_encoded_bytes();
        h.update(&(bytes.len() as u64).to_le_bytes()).update(bytes).update(content.as_bytes());
    }
    h
}

// Plain arrays to read with serde_json without adding a derive dependency.
type Saved = (
    Vec<usize>,
    Vec<(usize, u32, String, String)>,
    Vec<(usize, u32, usize, String, String)>,
    (usize, usize),
    Vec<(usize, u32, String, Vec<(usize, u32)>)>,
);

pub(super) const MINIMUM: usize = 1000;
const MAX: u64 = 64 << 20;

pub(super) fn load(p: &Project) -> Option<Vec<(View, Graph)>> {
    let cache = path(p);
    let meta = cache.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX { return None; }
    let mut files = vec![];
    find(&p.dir, &mut files).ok()?;
    files.sort();
    let hashes: Vec<_> = files.iter().map(|f| Some((f.clone(), blake3::hash(&fs::read(f).ok()?)))).collect::<Option<_>>()?;
    let bytes = fs::read(cache).ok()?;
    let (checksum, data) = bytes.split_at_checked(32)?;
    if checksum != key(hashes.into_iter()).update(data).finalize().as_bytes() { return None; }
    let mut remaining = files.as_slice();
    let mut parts = vec![];
    for saved in serde_json::Deserializer::from_slice(data).into_iter::<Saved>() {
        let saved = saved.ok()?;
        let (paths, rest) = remaining.split_at_checked(saved.0.len())?;
        if paths.is_empty() || parts.len() == 4 { return None; }
        parts.push(decode(saved, paths)?);
        remaining = rest;
    }
    (remaining.is_empty() && !parts.is_empty()).then_some(parts)
}

fn decode(saved: Saved, files: &[PathBuf]) -> Option<(View, Graph)> {
    let (tests, definitions, imports, (start, end), nodes) = saved;
    let count = files.len();
    let valid = |i| (1..=count).contains(&i);
    if start > end || end > nodes.len() ||
        tests.iter().try_fold(0usize, |n, &k| n.checked_add(k))? != end - start ||
        definitions.iter().any(|d| !valid(d.0)) || imports.iter().any(|m| !valid(m.0) || !valid(m.2)) ||
        nodes[start..end].iter().any(|n| !valid(n.0)) || nodes.iter().any(|n| n.3.iter().any(|u| u.0 >= nodes.len())) {
        return None;
    }
    let paths = std::iter::once(String::new()).chain(files.iter().map(|f| f.display().to_string())).collect();
    let definitions = definitions.into_iter().map(|(file, line, name, description)| Definition { file, line, name, description }).collect();
    let imports = imports.into_iter().map(|(file, line, target, name, alias)| Import { file, line, target, name, alias }).collect();
    let nodes = nodes.into_iter().map(|(file, line, name, users)| Node { file, line, name, users }).collect();
    Some((View { paths, definitions, imports, tests }, Graph { nodes, tests: start..end }))
}

pub(super) fn encode(view: &View, graph: &Graph) -> Vec<u8> {
    let definitions: Vec<_> = view.definitions.iter().map(|d| (d.file, d.line, &d.name, &d.description)).collect();
    let imports: Vec<_> = view.imports.iter().map(|m| (m.file, m.line, m.target, &m.name, &m.alias)).collect();
    let nodes: Vec<_> = graph.nodes.iter().map(|n| (n.file, n.line, &n.name, &n.users)).collect();
    let tests = (graph.tests.start, graph.tests.end);
    serde_json::to_vec(&(&view.tests, definitions, imports, tests, nodes)).unwrap()
}

// Independent groups keep their own numbering. The checksum covers all
// sources and groups together, so an edit invalidates the entire index.
pub(super) fn save(p: &Project, sources: impl Iterator<Item = (PathBuf, blake3::Hash)>, groups: &[&[u8]]) {
    let mut h = key(sources);
    let mut size = 32;
    for data in groups {
        size += data.len() as u64;
        if size > MAX { return; }
        h.update(data);
    }
    let checksum = h.finalize();
    let dest = path(p);
    let tmp = dest.with_extension(std::process::id().to_string());
    let Ok(mut f) = fs::File::create_new(&tmp) else { return };
    let written = f.write_all(checksum.as_bytes()).and_then(|_| groups.iter().try_for_each(|data| f.write_all(data)));
    drop(f);
    if written.is_err() || fs::rename(&tmp, dest).is_err() {
        let _ = fs::remove_file(tmp);
    }
}
