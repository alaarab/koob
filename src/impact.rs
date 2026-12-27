//! Replay the same scripts on each save. Compare against the first successful
//! run so that a broken edit or an undo cannot silently move the baseline.
use crate::{drive, project::Project};
use std::collections::BTreeMap;
use std::path::PathBuf;

type Trace = Vec<[i64; 2]>;
pub(crate) type Baseline = BTreeMap<PathBuf, (blake3::Hash, Trace)>;

fn first(a: &Trace, b: &Trace) -> Option<i64> {
    let same = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    a.get(same).or_else(|| b.get(same)).map(|x| x[0])
}

pub(crate) fn report(p: &mut Project, baseline: &mut Option<Baseline>) {
    let game = match drive::game(p) {
        Ok(game) => game,
        Err(e) => return println!("{e}"),
    };
    let mut next = Baseline::new();
    let (mut changed, mut compared, mut skipped) = (0, 0, 0);
    let paths = p.replay_hashes();
    if let Some(old) = baseline.as_ref() {
        for path in old.keys() {
            if paths.binary_search_by_key(&path, |(p, _)| p).is_err() {
                println!("{}: replay removed", path.display());
                skipped += 1;
            }
        }
    } else if paths.is_empty() {
        return println!("waiting for a replay in replays/*.play");
    }
    let mut total = 0;
    for (path, _) in paths {
        let name = path.display().to_string();
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                println!("{name}: {e}");
                skipped += 1;
                continue;
            }
        };
        let hash = blake3::hash(text.as_bytes());
        let before = baseline.as_ref().and_then(|old| old.get(&path));
        if baseline.is_some() && before.map(|b| b.0) != Some(hash) {
            println!("{name}: new or edited replay");
            skipped += 1;
            continue;
        }
        let now = match drive::samples(p, &game, &name, &text) {
            Ok(samples) => samples,
            Err(e) => {
                println!("FAIL {name}\n  {e}");
                skipped += 1;
                continue;
            }
        };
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
                return println!("too many samples for a baseline");
            }
            next.insert(path, (hash, now));
        }
    }
    if baseline.is_some() {
        println!("{changed} of {compared} replays changed, {skipped} not compared");
    } else if skipped > 0 {
        println!("no baseline, {skipped} failed");
    } else {
        println!("baseline: {} replays", next.len());
        *baseline = Some(next);
    }
}
