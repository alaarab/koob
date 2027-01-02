//! Which edit made a replay go another way. Undoes one edit after the other in memory and plays the replay again: if the
//! first difference goes away or comes later, that edit made it.
use crate::{drive, project::Project, replay::Trace};
use std::collections::BTreeMap;

/// A replay that went another way.
pub(crate) struct Changed<'a> {
    pub name: String,
    pub text: String,
    pub before: &'a Trace,
    pub tick: i64,
    pub same_end: bool,
}

/// Lines of a file that were edited, one after the other.
#[derive(Debug, PartialEq)]
struct Edit {
    file: usize,
    /// The first line and the one after the last, from 0, before and now.
    old: (usize, usize),
    new: (usize, usize),
}

// More than these would take longer than a person waits after a save.
const EDITS: usize = 16;
const REPLAYS: usize = 64;

/// The source files of a project by where they are in it.
pub(crate) fn sources(p: &Project) -> BTreeMap<String, String> {
    let inside = p.inside();
    p.parsed_files().map(|(i, _)| (inside[i].clone(), p.source_text(i).to_string())).collect()
}

/// The places where two texts differ. Lines that both have stay out, as long as the two aren't too long to compare.
fn compare(old: &[&str], new: &[&str], file: usize, out: &mut Vec<Edit>) {
    let first = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let last = old[first..].iter().rev().zip(new[first..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (a, b) = (&old[first..old.len() - last], &new[first..new.len() - last]);
    if a.is_empty() && b.is_empty() {
        return;
    }
    if a.len().saturating_mul(b.len()) > 4_000_000 {
        return out.push(Edit { file, old: (first, first + a.len()), new: (first, first + b.len()) });
    }
    // How many lines the rest of both has in common, from each pair of lines on.
    let wide = b.len() + 1;
    let mut same = vec![0u32; (a.len() + 1) * wide];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            same[i * wide + j] = if a[i] == b[j] { same[(i + 1) * wide + j + 1] + 1 } else { same[(i + 1) * wide + j].max(same[i * wide + j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        let (from, to) = (i, j);
        while (i < a.len() || j < b.len()) && !(i < a.len() && j < b.len() && a[i] == b[j]) {
            if j == b.len() || i < a.len() && same[(i + 1) * wide + j] >= same[i * wide + j + 1] { i += 1 } else { j += 1 }
        }
        if (from, to) != (i, j) {
            out.push(Edit { file, old: (first + from, first + i), new: (first + to, first + j) });
        }
        while i < a.len() && j < b.len() && a[i] == b[j] {
            (i, j) = (i + 1, j + 1);
        }
    }
}

/// Says for each edit which replays it changed.
pub(crate) fn report(p: &Project, before: &BTreeMap<String, String>, changed: &[Changed]) {
    if changed.is_empty() {
        return;
    }
    let (inside, names) = (p.inside(), p.file_names());
    let files: Vec<(usize, Vec<&str>, Vec<&str>)> = p.parsed_files().filter_map(|(i, _)| {
        Some((i, before.get(&inside[i])?.split_inclusive('\n').collect(), p.source_text(i).split_inclusive('\n').collect()))
    }).collect();
    let mut edits = vec![];
    for (k, (_, old, new)) in files.iter().enumerate() {
        compare(old, new, k, &mut edits);
    }
    // A file that came or went can't be undone alone, since others import it.
    let whole = p.parsed_files().count() == files.len() && before.len() == files.len();
    if edits.is_empty() {
        return;
    }
    // The earliest differences say the most.
    let mut order: Vec<usize> = (0..changed.len()).collect();
    order.sort_by_key(|&i| changed[i].tick);
    order.truncate(REPLAYS);
    let mut causes: Vec<Vec<usize>> = edits.iter().map(|_| vec![]).collect();
    if edits.len() == 1 && whole {
        causes[0] = (0..changed.len()).collect();
    } else {
        for (edit, found) in edits.iter().zip(&mut causes).take(EDITS) {
            *found = without(p, edit, &files, changed, &order);
        }
    }
    for (edit, found) in edits.iter().zip(&causes).filter(|c| !c.1.is_empty()) {
        let (file, old, new) = &files[edit.file];
        let first = found.iter().copied().min_by_key(|&i| changed[i].tick).unwrap();
        let ends = found.iter().filter(|&&i| !changed[i].same_end).count();
        let replays = |n: usize| if n == 1 { "1 replay".to_string() } else { format!("{n} replays") };
        println!("{}:{}: changed {}, {ends} with another end, first {} at tick {}", names[*file], edit.new.0 + 1, replays(found.len()), changed[first].name, changed[first].tick);
        let show = |sign: char, lines: &[&str]| if let Some(l) = lines.iter().find(|l| !l.trim().is_empty()) { println!("  {sign} {}", l.trim()) };
        show('-', &old[edit.old.0..edit.old.1]);
        show('+', &new[edit.new.0..edit.new.1]);
    }
    let alone = order.iter().filter(|i| !causes.iter().any(|c| c.contains(i))).count();
    if alone > 0 {
        println!("{alone} of {} changed by no single edit: undoing one alone leaves them as they are or doesn't compile", changed.len());
    }
    if edits.len() > EDITS {
        println!("only the first {EDITS} of {} edits were undone", edits.len());
    }
}

/// The replays whose first difference is gone or comes later without this edit.
fn without(p: &Project, edit: &Edit, files: &[(usize, Vec<&str>, Vec<&str>)], changed: &[Changed], order: &[usize]) -> Vec<usize> {
    let names = p.file_names();
    let mut trial = Project::open(&p.dir.display().to_string(), false);
    for (i, _) in p.parsed_files() {
        trial.open.insert((&names[i]).into(), p.source_text(i).to_string());
    }
    let (file, old, new) = &files[edit.file];
    let text = [&new[..edit.new.0], &old[edit.old.0..edit.old.1], &new[edit.new.1..]].concat().concat();
    trial.open.insert((&names[*file]).into(), text);
    let mut found = vec![];
    if trial.refresh().is_err() {
        return found;
    }
    let Ok(game) = drive::game(&trial) else { return found };
    let scripts: Vec<(&str, &str)> = order.iter().map(|&i| (changed[i].name.as_str(), changed[i].text.as_str())).collect();
    let mut next = order.iter();
    drive::samples(&mut trial, &game, &scripts, &mut |now, result| {
        let &i = next.next().unwrap();
        if let Some(now) = now {
            // A run that fails says nothing about what would have come after that.
            let later = match changed[i].before.difference(&now, result.is_err()) {
                Ok(None) => result.is_ok(),
                Ok(Some((tick, ..))) => tick > changed[i].tick,
                Err(_) => false,
            };
            if later {
                found.push(i);
            }
        }
        true
    });
    found
}

#[test]
fn edits_are_the_lines_that_differ() {
    let of = |old: &str, new: &str| {
        let mut out = vec![];
        let lines = |s: &'static str| s.split_inclusive('\n').collect::<Vec<_>>();
        let (old, new): (&'static str, &'static str) = (old.to_string().leak(), new.to_string().leak());
        compare(&lines(old), &lines(new), 0, &mut out);
        out.into_iter().map(|e| (e.old, e.new)).collect::<Vec<_>>()
    };
    assert_eq!(of("a\nb\nc\n", "a\nb\nc\n"), []);
    assert_eq!(of("a\nb\nc\nd\n", "a\nx\nc\ny\n"), [((1, 2), (1, 2)), ((3, 4), (3, 4))]);
    assert_eq!(of("a\nb\nc\n", "a\nc\n"), [((1, 2), (1, 1))]);
    assert_eq!(of("a\nc\n", "n\na\nb\nc\nd\n"), [((0, 0), (0, 1)), ((1, 1), (2, 3)), ((2, 2), (4, 5))]);
}
