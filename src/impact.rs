//! Replay the same scripts on each save. Compare against the first successful
//! run so that a broken edit or an undo cannot silently move the baseline.
use crate::{drive, project::Project};
use std::collections::BTreeMap;
use std::ffi::OsString;

type Trace = Vec<[i64; 2]>;
#[derive(Default)]
pub(crate) struct Baseline {
    replays: BTreeMap<OsString, (blake3::Hash, Trace)>,
    definitions: BTreeMap<(String, String), [u8; 32]>,
}

fn first(a: &[[i64; 2]], b: &[[i64; 2]]) -> Option<i64> {
    let same = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    a.get(same).or_else(|| b.get(same)).map(|x| x[0])
}

// Show edits as navigation hints. A changed definition need not have run.
fn edits(p: &Project, old: Option<&Baseline>, next: &mut Baseline) {
    let paths = p.inside();
    let names = p.file_names();
    for (i, file) in p.parsed_files() {
        let mut see = |kind, name, line, tokens| {
            let key = (paths[i].clone(), format!("{kind} {}", p.names.plain(name)));
            if let Some(old) = old {
                if old.definitions.get(&key) != Some(&tokens) {
                    println!("{}:{line}: edited {}", names[i], key.1);
                }
            } else {
                next.definitions.insert(key, tokens);
            }
        };
        for f in &file.funcs { see("function", f.name, f.line, f.print.tokens); }
        for c in &file.consts { see("const", c.name, c.line, c.print.tokens); }
        for t in &file.structs { see("type", t.name, t.line, t.print.tokens); }
        for e in &file.enums { see("enum", e.name, e.line, e.print.tokens); }
    }
}

/// Status for a one-shot comparison. Incomplete evidence takes precedence over changes.
pub(crate) fn report(p: &mut Project, baseline: &mut Option<Baseline>) -> i32 {
    let game = match drive::game(p) {
        Ok(game) => game,
        Err(e) => {
            println!("{e}");
            return 2;
        }
    };
    let mut next = Baseline::default();
    edits(p, baseline.as_ref(), &mut next);
    let (mut changed, mut compared, mut skipped) = (0, 0, 0);
    let paths = p.replay_paths();
    if let Some(old) = baseline.as_ref() {
        for name in old.replays.keys() {
            if paths.binary_search_by(|path| path.file_name().unwrap().cmp(name)).is_err() {
                println!("{}: replay removed", name.to_string_lossy());
                skipped += 1;
            }
        }
    } else if paths.is_empty() {
        println!("no baseline, need a replay in replays/*.play");
        return 2;
    }
    let mut total = 0;
    let mut paths = paths.iter().peekable();
    while paths.peek().is_some() {
        // Bound the amount of generated code held at once. Stop at an
        // unreadable or edited replay to keep the output in filename order.
        let mut batch = Vec::new();
        let mut bytes = 0;
        let mut skip = None;
        for path in paths.by_ref().take(512) {
            let key = path.file_name().unwrap();
            let name = path.display().to_string();
            let text = match std::fs::read_to_string(path) {
                Ok(t) => t,
                Err(e) => {
                    skip = Some(format!("{name}: {e}"));
                    break;
                }
            };
            let hash = blake3::hash(text.as_bytes());
            let before = baseline.as_ref().and_then(|old| old.replays.get(key));
            if baseline.is_some() && before.map(|b| b.0) != Some(hash) {
                skip = Some(format!("{name}: new or edited replay"));
                break;
            }
            bytes += text.len();
            batch.push((key, name, text, hash, before));
            if bytes >= 256 * 1024 {
                break;
            }
        }
        let scripts: Vec<_> = batch.iter().map(|(_, name, text, ..)| (name.as_str(), text.as_str())).collect();
        let mut items = batch.iter();
        if !scripts.is_empty() && !drive::samples(p, &game, &scripts, &mut |now, result| {
            let &(key, ref name, _, hash, before) = items.next().unwrap();
            if let Err(e) = result {
                if let Some((_, old)) = before {
                    // A truncated run says nothing about the missing steps.
                    let n = old.len().min(now.len());
                    if let Some(tick) = first(&old[..n], &now[..n]) {
                        println!("{name}: first difference at tick {tick}, replay failed");
                    }
                }
                println!("FAIL {name}\n  {e}");
                skipped += 1;
                return true;
            }
            if let Some((_, old)) = before {
                compared += 1;
                if let Some(tick) = first(old, &now) {
                    let end = if old.last().map(|x| x[1]) == now.last().map(|x| x[1]) { "same" } else { "different" };
                    println!("{name}: first difference at tick {tick}, {end} final state");
                    changed += 1;
                }
            } else {
                total += now.len();
                if total > 4_000_000 {
                    println!("too many samples for a baseline");
                    return false;
                }
                next.replays.insert(key.to_owned(), (hash, now));
            }
            true
        }) {
            return 2;
        }
        if let Some(message) = skip {
            println!("{message}");
            skipped += 1;
        }
    }
    if baseline.is_some() {
        println!("{changed} of {compared} replays changed, {skipped} not compared");
    } else if skipped > 0 {
        println!("no baseline, {skipped} failed");
    } else {
        println!("baseline: {} replays", next.replays.len());
        *baseline = Some(next);
    }
    if skipped > 0 { 2 } else { i32::from(changed > 0) }
}
