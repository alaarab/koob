//! Every value is its own copy, also in Rust. This keeps some values whose parts are shared in memory, changes one
//! of them in every way that there is, and looks whether another one moved. At the end, nothing may be left in memory.
//!
//!     cargo run --release --features live --manifest-path tests/built/Cargo.toml --bin copies [SEED] [ROUNDS]
//!
//! asan.sh runs this where memory that was given back can't be used any more.
use koob::{built, Engine, Script, Value, NAME};
use std::collections::BTreeMap;

struct Random(u64);
impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) % n as u64) as usize
    }
}

koob::fields! {
    #[derive(Clone, PartialEq, Debug)]
    struct Row { a: i64, b: i64 }
}

const CODE: &str = include_str!("../copies/copies.koob");
const WAYS: [&str; 18] = ["cloned", "from the end", "joined in the code", "changed in the code", "a call that fails", "a call that runs out of steps", "set to a number", "set to a text",
    "set to a part of another value", "a column written", "a list written", "arranged", "adopted", "taken out as items", "a list for quick", "a state for quick", "a state for quick that fails", "saved and restored"];

/// All that a value holds, and what `get` finds inside.
fn text(w: &Value) -> String {
    format!("{w:?} {} {:?}", w.hash(), w.get("mids.0.leaves").unwrap())
}

struct Pool {
    all: Vec<(Value, String)>,
    ways: BTreeMap<&'static str, u32>,
}
impl Pool {
    fn add(&mut self, w: Value) {
        let t = text(&w);
        self.all.push((w, t));
    }
    fn check(&self, after: &str) {
        for (k, (w, t)) in self.all.iter().enumerate() {
            assert_eq!(&text(w), t, "value {k} moved: {after}");
        }
    }
}

/// `other` has the same code, so its values have to be adopted.
fn play(mut s: Script, other: Script, seed: u64, rounds: usize, mut reload: impl FnMut(&mut Script)) -> String {
    let mut r = Random(seed);
    let mut p = Pool { all: vec![], ways: BTreeMap::new() };
    (0..3).for_each(|n| p.add(s.call("start", [n.into()]).unwrap()));
    // A retained slice can outlive both the call and the value passed to it.
    let mut world = s.call("start", [7.into()]).unwrap();
    let mut views = s.call("snapshots", [world.clone()]).unwrap();
    world.set("mids.0.leaves.0.xs.0", 10).unwrap();
    drop(world);
    for k in 0..3 {
        let path = format!("{k}.0.leaves.0.xs.0");
        assert_eq!(views.get(&path).unwrap().int(), 7);
        views.set(&path, k as i64 + 11).unwrap();
    }
    drop(views);
    p.add(s.call("template", []).unwrap());
    for round in 0..rounds {
        if round % 250 == 249 {
            // Without any value, the scripts have nothing in memory. A reload can take the old memory along, so this looks often.
            p.all.clear();
            assert_eq!(Script::live(), 0, "something is left in memory");
            (0..3).for_each(|n| p.add(s.call("start", [n.into()]).unwrap()));
            p.add(s.call("template", []).unwrap());
        }
        let (i, j, n) = (r.below(p.all.len()), r.below(p.all.len()), r.below(90) as i64 + 10);
        // Sometimes the value itself moves into a call and is gone, so it can be changed in place.
        let from = p.all[j].0.clone();
        let mut w = if r.below(3) == 0 && p.all.len() > 3 { p.all.swap_remove(i).0 } else { p.all[i].0.clone() };
        let (how, then) = (r.below(10) as i64, r.below(10) as i64);
        let way = WAYS[r.below(WAYS.len())];
        *p.ways.entry(way).or_default() += 1;
        let after = format!("{way}, round {round}, {how} and {then} with {n}");
        match way {
            "cloned" => {}
            "from the end" => w = s.call("changeLast", [w, (-1_i64).into(), n.into()]).unwrap(),
            "joined in the code" => w = s.call("both", [w, from, how.into(), then.into(), n.into()]).unwrap(),
            "changed in the code" => w = s.call("change", [w, then.into(), n.into()]).unwrap(),
            "a call that fails" => {
                let e = s.call("fails", [w.clone(), from, how.into(), then.into()]).unwrap_err();
                assert!(e.contains("there is no item"), "{e}");
            }
            "a call that runs out of steps" => {
                s.limit = r.below(60) as i64;
                let made = s.call("both", [w.clone(), from, how.into(), then.into(), n.into()]);
                s.limit = 100_000_000;
                w = made.unwrap_or(w);
            }
            "set to a number" => {
                let path = ["mids.0.leaves.0.xs.0", "mids.1.leaves.0.n", "grid.0.0.0", "mids.0.by.a.0", "spare.xs.0", "id"][r.below(6)];
                if let Some(list) = path.strip_suffix(".0") {
                    let old = w.clone();
                    let before = old.slice::<i64>(list).unwrap();
                    let was = before[0];
                    let mut resident = s.list(before).unwrap();
                    resident.as_mut_slice().unwrap()[0] = n + 2;
                    let held = resident.value().clone().into_list::<i64>().unwrap();
                    resident.as_mut_slice().unwrap()[0] = n + 3;
                    assert_eq!(held.as_slice()[0], n + 2, "{after}");
                    assert_eq!(resident.as_slice()[0], n + 3, "{after}");
                    w.slice_mut::<i64>(list).unwrap()[0] = n + 1;
                    assert_eq!(w.get(path).unwrap().int(), n + 1);
                    assert_eq!(before[0], was, "{after}");
                }
                w.set(path, n).unwrap();
                assert_eq!(w.get(path).unwrap().int(), n);
            }
            "set to a text" => {
                let path = ["mids.0.leaves.0.name", "names.0", "spare.name"][r.below(3)];
                w.set(path, format!("new {n}").as_str()).unwrap();
                assert_eq!(w.get(path).unwrap().text(), format!("new {n}"));
            }
            "set to a part of another value" => {
                let path = ["mids", "mids.0", "mids.0.leaves", "mids.0.leaves.0", "mids.0.leaves.0.xs", "grid", "grid.0", "grid.0.0", "maybe", "spare", "mids.0.by", "mids.0.by.a", "names"][r.below(13)];
                // Also from another place in the same value.
                let part = if r.below(2) == 0 { from.get(path) } else { w.get(&path.replacen("mids.0", "mids.1", 1)) }.unwrap();
                w.set(path, part.clone()).unwrap();
                assert_eq!(format!("{:?}", w.get(path).unwrap()), format!("{part:?}"));
                // And then the part itself.
                if path.ends_with("xs") || path.ends_with("0.0") || path.ends_with(".a") {
                    let (mut own, had) = (part.clone(), format!("{part:?}"));
                    own.set("0", n).unwrap();
                    assert_eq!(format!("{part:?}"), had, "{after}");
                    assert_eq!(format!("{:?}", w.get(path).unwrap()), had, "{after}");
                }
            }
            "a column written" => {
                let list = ["mids.0.leaves", "mids.1.leaves"][r.below(2)];
                let new: Vec<i64> = (0..w.len_at(list).unwrap() as i64).map(|k| k + n).collect();
                w.write(list, "n", new.clone()).unwrap();
                assert_eq!(w.read::<i64>(list, "n").unwrap(), new);
                let new: Vec<String> = new.iter().map(|k| format!("name {k}")).collect();
                w.write(list, "name", new.clone()).unwrap();
                assert_eq!(w.read::<String>(list, "name").unwrap(), new);
            }
            "a list written" => {
                let list = ["mids.0.leaves.0.xs", "grid.0.0", "grid.1.0", "mids.0.by.a", "spare.xs"][r.below(5)];
                let new: Vec<i64> = (0..1 + r.below(5) as i64).map(|k| k + n).collect();
                w.write(list, "", new.clone()).unwrap();
                assert_eq!(w.read::<i64>(list, "").unwrap(), new);
            }
            "arranged" => {
                let list = ["mids", "mids.0.leaves", "grid", "grid.0", "names"][r.below(5)];
                let len = w.len_at(list).unwrap();
                // The code counts on two of each.
                let rows: Vec<Option<usize>> = (0..2 + r.below(2)).map(|_| Some(r.below(len))).collect();
                w.arrange(list, &rows).unwrap();
                assert_eq!(w.len_at(list).unwrap(), rows.len());
            }
            "adopted" => {
                let there = other.adopt(&w).unwrap();
                assert_eq!(there.hash(), w.hash());
                let (had, moved) = (text(&there), other.call("change", [there.clone(), then.into(), n.into()]).unwrap());
                assert_eq!(text(&there), had);
                w = s.adopt(&moved).unwrap();
                assert_eq!(w.hash(), moved.hash());
                if r.below(8) == 0 {
                    reload(&mut s);
                    // The old ones go on beside those that the new code has.
                    let new: Vec<Value> = p.all.iter().map(|w| s.adopt(&w.0).unwrap()).collect();
                    let changed = new.first().map(|w| s.call("change", [w.clone(), then.into(), n.into()]).unwrap());
                    p.check(&after);
                    p.all.clear();
                    new.into_iter().chain(changed).for_each(|w| p.add(w));
                    w = s.adopt(&w).unwrap();
                }
            }
            "taken out as items" => {
                let mut items = w.get("mids.0.leaves").unwrap().object().items();
                let had: Vec<String> = items.iter().map(|x| format!("{x:?}")).collect();
                items[0].set("xs.0", n).unwrap();
                items[0].set("name", "changed").unwrap();
                assert_eq!(format!("{:?}", w.get("mids.0.leaves.0").unwrap()), had[0]);
                w.set("mids.1.leaves.0", items.swap_remove(0)).unwrap();
            }
            "a state for quick" => {
                let quick = s.quick::<(Value, Value, i64, i64, i64), (Vec<String>, Value, Value)>("pair").unwrap();
                let slow = s.call("both", [w.clone(), from.clone(), how.into(), then.into(), n.into()]).unwrap();
                let slow_from = s.call("change", [from.clone(), ((then + 3) % 10).into(), n.into()]).unwrap();
                // Sometimes one value is both of them.
                let both = if r.below(4) == 0 { w.clone() } else { from };
                let same = both == w;
                let borrowed = s.quick::<(&Value, &Value, i64, i64, i64), (Vec<String>, Value, Value)>("pair").unwrap();
                let had = [text(&w), text(&both)];
                let result = borrowed.call((&w, &both, how, then, n)).unwrap();
                assert_eq!([text(&w), text(&both)], had, "{after}");
                let (names, new, other) = quick.call((w, both, how, then, n)).unwrap();
                assert_eq!((&result.0, &result.1, &result.2), (&names, &new, &other), "{after}");
                assert_eq!(names, new.read::<String>("names", "").unwrap(), "{after}");
                if !same {
                    assert_eq!((text(&new), text(&other)), (text(&slow), text(&slow_from)), "{after}");
                }
                let leaves = s.quick::<Value, Value>("leaves").unwrap().call(new.clone()).unwrap();
                let (mut own, had) = (leaves.clone(), format!("{leaves:?}"));
                own.set("0.xs.0", n + 1).unwrap();
                assert_eq!((format!("{leaves:?}"), format!("{:?}", new.get("mids.0.leaves").unwrap())), (had.clone(), had), "{after}");
                p.add(other);
                w = new;
            }
            "saved and restored" => {
                let bytes = w.save().unwrap();
                // Sometimes into the parts of another value, which has to stay as it was.
                let made = if r.below(2) == 0 { s.restore(&bytes) } else { s.restore_into(&bytes, Some(from)) }.unwrap();
                assert_eq!(text(&made), text(&w), "{after}");
                let mut cut = bytes.clone();
                cut[r.below(bytes.len())] ^= 1;
                assert!(s.restore(&cut).is_err());
                w = s.call("change", [made, then.into(), n.into()]).unwrap();
            }
            "a state for quick that fails" => {
                let quick = s.quick::<(Value, Value, i64, i64), i64>("fails").unwrap();
                let borrowed = s.quick::<(&Value, &Value, i64, i64), i64>("fails").unwrap();
                let held = w.slice::<i64>("grid.0.0").unwrap();
                let had = held.to_vec();
                let failed = borrowed.call((&w, &from, how, then)).unwrap_err();
                let e = quick.call((w.clone(), from, how, then)).unwrap_err();
                assert_eq!(e, failed);
                assert_eq!(held, had, "{after}");
                assert!(e.contains("there is no item"), "{e}");
            }
            _ => {
                let quick = s.quick::<(&[Row], i64), i64>("rows").unwrap();
                let given: Vec<Row> = (0..r.below(6) as i64).map(|k| Row { a: k, b: k * n }).collect();
                let want = |g: &[Row]| (g.iter().skip(1).map(|x| x.a).sum::<i64>() + n + if g.is_empty() { 0 } else { n }) * 1000 + g.iter().map(|x| x.b + n).sum::<i64>();
                let had = given.clone();
                for _ in 0..2 {
                    assert_eq!(quick.call((&given, n)).unwrap(), want(&given), "{after}");
                }
                assert_eq!(given, had);
            }
        }
        p.check(&after);
        p.add(w);
        while p.all.len() > 7 {
            p.all.swap_remove(r.below(7));
        }
    }
    assert!(rounds < 1000 || p.ways.len() == WAYS.len() && p.ways.values().all(|&n| n as usize > rounds / 30), "{:?}", p.ways);
    let out = p.all.iter().map(|w| format!("{:x} ", w.0.hash())).collect();
    // This has to come before the scripts go, with all they have.
    drop(p);
    assert_eq!(Script::live(), 0, "something is left in memory");
    out
}

/// A `match` on a parameter doesn't count what it looks into, so what Rust gives has to stay for the whole call.
fn trees(s: &Script) {
    let graft = s.quick::<(Value, i64), Value>("graft").unwrap();
    let swap = s.quick::<(Value, Value), (Value, Value)>("swap").unwrap();
    for n in 0..6 {
        let tree = s.call("grow", [n.into()]).unwrap();
        let (kept, had) = (tree.clone(), format!("{tree:?}"));
        let new = s.call("graft", [tree.clone(), n.into()]).unwrap();
        let grafted = format!("{new:?}");
        assert!(grafted != had && grafted.contains("new"), "{grafted}");
        assert_eq!(format!("{:?}", graft.call((tree.clone(), n)).unwrap()), grafted);
        // One value is both arguments, and one of them changes.
        let (first, changed) = swap.call((tree.clone(), tree.clone())).unwrap();
        let now = [&first, &changed].map(|w| format!("{w:?}"));
        assert!(had.contains(&now[0]) && now[1].contains("new"), "{now:?}");
        // New values would take the memory of anything that was given back too early.
        let more: Vec<Value> = (0..20).map(|k| s.call("grow", [(k % 5).into()]).unwrap()).collect();
        assert_eq!([&tree, &kept].map(|w| format!("{w:?}")), [had.clone(), had.clone()]);
        assert_eq!([&first, &changed].map(|w| format!("{w:?}")), now);
        assert_eq!(format!("{new:?}"), grafted);
        // Way 4 fails in the middle of its loops, and the others leave them early. Nothing of that may stay.
        for how in 0..6 {
            let (a, b) = (s.call("wander", [tree.clone(), how.into(), 0.into()]), s.call("wander", [tree.clone(), how.into(), 0.into()]));
            assert_eq!(a.is_err(), how == 4, "{a:?}");
            assert_eq!(format!("{a:?}"), format!("{b:?}"));
            assert_eq!(format!("{tree:?}"), had);
        }
        // This moves the last one that Rust has into the call.
        drop((kept, more, first, changed));
        assert_eq!(format!("{:?}", s.call("graft", [tree, n.into()]).unwrap()), grafted);
    }
    assert_eq!(Script::live(), 0, "something is left in memory");
}

fn main() {
    let number = |i: usize, or: u64| std::env::args().nth(i).map_or(or, |a| a.parse().unwrap());
    let (seed, rounds) = (number(1, 1), number(2, 3000) as usize);
    let parts = || Script::built(built!("copies"), Engine::default()).unwrap();
    trees(&parts());
    let result = play(parts(), parts(), seed, rounds, |s| *s = parts());
    println!("built in: {rounds} changes, and no other value moved. {result}");
    if Script::LIVE {
        let folder = std::env::temp_dir().join(format!("copies-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join(format!("rules.{NAME}"));
        std::fs::write(&file, CODE).unwrap();
        let load = || Script::load(&folder).unwrap();
        trees(&load());
        let mut version = 0;
        let live = play(load(), load(), seed, rounds, |s| {
            version += 1;
            // Another length each time, so that the change is seen at once.
            std::fs::write(&file, CODE.to_string() + &"// more\n".repeat(version)).unwrap();
            assert!(s.reload().unwrap());
        });
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(live, result, "the live code has another result");
        println!("loaded live: the same after {version} reloads");
    }
}
