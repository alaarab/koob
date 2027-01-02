//! Replay the same scripts on each save. Compare against the first successful
//! run so that a broken edit or an undo cannot silently move the baseline.
use crate::{cause::{self, Changed}, drive, project::Project, replay::Trace, syntax::RULE, NAME};
use std::collections::BTreeMap;
use std::ffi::OsString;

#[derive(Default)]
pub(crate) struct Baseline {
    replays: BTreeMap<OsString, (blake3::Hash, Trace)>,
    // Relative file, title and occurrence (test names can repeat).
    definitions: BTreeMap<(String, String, usize), ([u8; 32], String)>,
    sources: BTreeMap<String, String>,
}

// A command to paste in the same directory. Declaration names are
// identifiers, but the project's path may have spaces or quotes.
fn map_command(p: &Project, name: &str) -> String {
    let path = p.dir.display().to_string();
    let path = if path.bytes().all(|b| b.is_ascii_alphanumeric() || b"./_-".contains(&b)) {
        path
    } else {
        format!("'{}'", path.replace('\'', "'\\''"))
    };
    format!("{NAME} map {path} {name} --tests")
}

// Show edits as navigation hints. A changed definition need not have run.
fn edits(p: &Project, old: Option<&Baseline>, next: &mut Baseline) {
    let paths = p.inside();
    let names = p.file_names();
    for (i, file) in p.parsed_files() {
        let mut occurrences = BTreeMap::new();
        let mut see = |kind: &str, name: String, line, tokens| {
            let label = format!("{kind} {name}");
            let number = occurrences.entry(label.clone()).or_insert(0);
            *number += 1;
            let key = (paths[i].clone(), label, *number);
            let place = format!("{}:{line}", names[i]);
            if let Some(old) = old {
                let change = match old.definitions.get(&key) {
                    None => "added",
                    Some((before, _)) if *before != tokens => "edited",
                    _ => "",
                };
                if !change.is_empty() {
                    let hint = if matches!(kind, "test" | "rule") { String::new() } else { format!("  ·  {}", map_command(p, &name)) };
                    println!("{place}: {change} {}{hint}", key.1);
                }
            }
            next.definitions.insert(key, (tokens, place));
        };
        for m in &file.imports {
            for &(name, alias) in &m.names {
                let target = format!("{}:{}", m.from, p.names.get(name));
                see("import", p.names.plain(alias), m.line, *blake3::hash(target.as_bytes()).as_bytes());
            }
        }
        for f in &file.funcs {
            if p.names.get(f.name).starts_with(RULE) {
                if let Some(rule) = file.rules.iter().find(|r| r.func == f.name) {
                    see("rule", format!("{:?}", rule.title), rule.line, f.print.tokens);
                }
            } else {
                see("function", p.names.plain(f.name), f.line, f.print.tokens);
            }
        }
        for c in &file.consts { see("const", p.names.plain(c.name), c.line, c.print.tokens); }
        for t in &file.structs { see("type", p.names.plain(t.name), t.line, t.print.tokens); }
        for e in &file.enums { see("enum", p.names.plain(e.name), e.line, e.print.tokens); }
        for t in &file.tests { see("test", format!("{:?}", t.name), t.line, t.print.tokens); }
    }
    if let Some(old) = old {
        for (key, (_, place)) in &old.definitions {
            if !next.definitions.contains_key(key) {
                println!("{place}: removed {} (baseline)", key.1);
            }
        }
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
    next.sources = cause::sources(p);
    let (mut changed, mut compared, mut skipped) = (0, 0, 0);
    // What a later part of the report needs to find the edit behind each difference.
    let mut others = Vec::new();
    let paths = match p.replay_paths() {
        Ok(paths) => paths,
        Err(e) => {
            println!("FAIL {e}");
            return 2;
        }
    };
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
    let (mut total, mut bytes_kept) = (0, 0);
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
            let text = match crate::bots::read_recording(path) {
                Ok(t) => t,
                Err(e) => {
                    skip = Some(format!("FAIL {name}: {e}"));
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
        let text = |name: &str| scripts.iter().find(|s| s.0 == name).unwrap().1.to_string();
        if !scripts.is_empty() && !drive::samples(p, &game, &scripts, &mut |now, result| {
            let &(key, ref name, _, hash, before) = items.next().unwrap();
            if let Err(e) = result {
                if let (Some((_, old)), Some(now)) = (before, now) {
                    // A truncated run says nothing about the missing steps.
                    if let Ok(Some((tick, change, same_end))) = old.difference(&now, true) {
                        others.push(Changed { name: name.clone(), text: text(name), before: old, tick, same_end });
                        println!("{name}: first difference at tick {tick}, replay failed\n  {change}");
                    }
                }
                println!("FAIL {name}\n  {e}");
                skipped += 1;
                return true;
            }
            let now = now.unwrap();
            if let Some((_, old)) = before {
                let difference = match old.difference(&now, false) {
                    Ok(d) => d,
                    Err(e) => {
                        println!("FAIL {name}\n  {e}");
                        skipped += 1;
                        return true;
                    }
                };
                compared += 1;
                if let Some((tick, change, same_end)) = difference {
                    let end = if same_end { "same" } else { "different" };
                    println!("{name}: first difference at tick {tick}, {end} final state\n  {change}");
                    others.push(Changed { name: name.clone(), text: text(name), before: old, tick, same_end });
                    changed += 1;
                }
            } else {
                total += now.len();
                bytes_kept += now.size();
                if total > 4_000_000 || bytes_kept > 512 << 20 {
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
    if let Some(old) = baseline.as_ref() {
        cause::report(p, &old.sources, &others);
        println!("{changed} of {compared} replays changed, {skipped} not compared");
    } else if skipped > 0 {
        println!("no baseline, {skipped} failed");
    } else {
        println!("baseline: {} replays", next.replays.len());
        *baseline = Some(next);
    }
    if skipped > 0 { 2 } else { i32::from(changed > 0) }
}
