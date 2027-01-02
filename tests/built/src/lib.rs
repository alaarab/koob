//! Plays code that is built into this program, and says what came out. Every system has to say
//! the same as expected.txt, which comes from a program that loaded the code live.
use koob::{built, Built, Engine, Script, Value};
use std::fmt::Write;
mod decimals;

koob::fields! {
    struct Vec3 { x: f32, y: f32, z: f32 }
    struct Swapped { x: f32, z: f32, y: f32 }
}
koob::cases! {
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Side { Left, Right }
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Turned { Right, Left }
}

const EXPECTED: &str = include_str!("../expected.txt");

fn engine() -> Engine {
    let mut e = Engine::default();
    e.give("raycast", |(from, _, length): (Vec3, [f32; 3], f64)| length - from.x as f64 / 3.0);
    e.give("say", |(what, loud): (String, bool)| if loud { what.to_uppercase() } else { what });
    e.give("facing", |s: Side| if s == Side::Left { Side::Right } else { Side::Left });
    e
}

/// How many steps the code may take at least for this call to work, which has to be the same
/// everywhere, too.
fn steps<const N: usize>(s: &mut Script, name: &str, args: impl Fn() -> [Value; N]) -> i64 {
    let (mut from, mut to) = (0, s.limit);
    while from < to {
        s.limit = (from + to) / 2;
        if s.call(name, args()).is_ok() { to = s.limit } else { from = s.limit + 1 }
    }
    s.limit = 100_000_000;
    from
}

fn play(out: &mut String, name: &str, s: &mut Script) -> Result<(), String> {
    let mut world = s.call("start", [])?;
    let mut seed = 1u64;
    let mut random = |n: u64| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 33) % n
    };
    let mut input = s.make("Input")?;
    let mut middle = None;
    for step in 0..6000 {
        for key in ["left", "right", "up", "down", "fire", "touching", "tapped"] {
            input.set(key, random(3) == 0)?;
        }
        input.set("x", random(4800) as f64 / 10.0)?;
        input.set("y", random(6400) as f64 / 10.0)?;
        if step == 3000 {
            middle = Some((world.clone(), world.hash()));
            let bytes = world.save()?;
            world = s.restore(&bytes)?;
            assert_eq!(world.save()?, bytes);
            assert_eq!(world.hash(), middle.as_ref().unwrap().1);
        }
        world = s.call("update", [world, input.clone(), (1.0 / 60.0).into()])?;
    }
    let (then, hash) = middle.unwrap();
    assert_eq!(then.hash(), hash, "a snapshot changed");
    let count = steps(s, "update", || [world.clone(), input.clone(), (1.0 / 60.0).into()]);
    writeln!(out, "{name}: {:016x} in the middle, {:016x} at the end, {count} steps", hash, world.hash()).unwrap();
    Ok(())
}

fn wide(s: &Script) -> Result<(), String> {
    type Sheet = ([i64; 64], String);
    let cells = std::array::from_fn(|i| i as i64 + 10);
    let page = (cells, String::from("first"));
    let mut edited = page.clone();
    edited.0[63] += 1;
    edited.1.push('!');
    let edit = s.quick::<Sheet, (i64, Sheet)>("edit")?;
    assert_eq!(edit.call(page.clone())?, (10, edited.clone()));
    let mut book = s.make("Book")?;
    book.write("pages", "", vec![page.clone()])?;
    let old = book.clone();
    let saved = book.save()?;
    let restored = s.restore(&saved)?;
    assert_eq!(restored, book);
    let book = s.call("annotate", [book])?;
    assert_eq!(s.call("annotate", [restored])?, book);
    assert_eq!(old.save()?, saved);
    assert_eq!(book.read::<Sheet>("pages", "")?, [edited]);
    assert_eq!(book.get("notes.0")?.text(), "first!");
    assert_eq!(old.read::<Sheet>("pages", "")?, [page]);
    let sheet = book.get("pages.0")?;
    let (_, next) = s.quick::<Value, (i64, Value)>("edit")?.call(sheet.clone())?;
    assert_eq!(next.get("title")?.text(), "first!!");
    assert_eq!(sheet.get("title")?.text(), "first!");
    let other = Script::built(built!("parts"), engine())?;
    let selection = s.call("selected", [next])?;
    assert_eq!(other.call("title", [other.adopt(&selection)?])?.text(), "first!!");
    Ok(())
}

fn parts(out: &mut String, s: &mut Script) -> Result<(), String> {
    assert_eq!(steps(s, "hashRounds", || [100.into(), 20.into()]), 1 + 101 + 21 + 20 * 101);
    for len in [254, 255, 256, 6400] {
        let text = "x".repeat(len);
        assert_eq!(steps(s, "shareRounds", || [text.as_str().into(), 80.into()]), 82);
        assert_eq!(steps(s, "copyRounds", || [text.as_str().into(), 80.into()]), 82 + 80 * ((len as i64 + 1) / 256));
        assert_eq!(steps(s, "nestedRounds", || [text.as_str().into(), 80.into(), false.into()]), 82 + (len as i64 + 80) / 256);
        let copies: i64 = (1..=80).map(|k| (len as i64 + k) / 256).sum();
        assert_eq!(steps(s, "nestedRounds", || [text.as_str().into(), 80.into(), true.into()]), 82 + copies);
    }
    wide(s)?;
    assert!(s.call("unknownNumber", [])?.float().is_nan());
    let rows = s.call("samples", [])?;
    let (name, changed) = s.quick::<Value, (String, Value)>("changed")?.call(rows.clone())?;
    assert_eq!(name, "é");
    assert_eq!(changed.get("0.points.0")?.float(), 1.25);
    assert_eq!(rows.get("0.points.0")?.float(), 0.25);
    assert_eq!(rows.get("0.points.1")?.float(), 16_777_216.0);
    let other = Script::built(built!("parts"), engine())?;
    assert_eq!(other.adopt(&rows)?.hash(), rows.hash());
    assert_eq!(s.quick::<f64, f64>("identity")?.call(16_777_217.0)?, 16_777_216.0);
    let mut expr = s.call("negative", [])?;
    // A fixed file shared by live code, built code and WebAssembly. The payload
    // of Neg is stored in a one-item list of Expr.
    let saved = b"state\x02\x01\x02\x01\x12./parts.koob::Expr\x03\x03Num\x01\x00\x00\x03Neg\x01\x05\x01\x04Many\x01\x05\x00\x02\x04\x01\x01\x00\x0e\xb9\x94\x03;\xc5\x9d\xba\xc8";
    assert_eq!(expr.save()?, saved);
    assert_eq!(s.restore(saved)?, expr);
    assert!(expr.arrange("0", &[]).is_err());
    assert_eq!(expr.get("0.0")?.int(), 7);
    #[cfg(target_arch = "wasm32")]
    {
        // The reservation alone must fail, before any stores or the loop's step limit.
        let limit = s.limit;
        s.limit = 16;
        for n in [1_i64 << 29, 1 << 28] {
            let why = s.call("fill", [0.into(), n.into()]).unwrap_err();
            assert!(why.ends_with("ran out of memory"), "{why}");
        }
        s.limit = limit;
    }
    let mut w = s.call("start", [])?;
    for _ in 0..500 {
        w = s.call("update", [w, 0.01f32.into()])?;
    }
    writeln!(out, "parts: {:016x}, {} steps", w.hash(), steps(s, "update", || [w.clone(), 0.01.into()])).unwrap();
    writeln!(out, "{:?}\n{:?}\n{:?}", w.get("last")?, w.get("rats.7")?, w.get("log")?).unwrap();
    writeln!(out, "{:?}", w.read::<[f32; 3]>("places", "")?.last()).unwrap();
    let mut xs = vec![0.0, -0.0, 1.0, 0.1, -2.5, 1e21, 1e20, 123456789.0, 1e-6, 1e-7, 16777216.0, 16777218.0, f64::INFINITY, -f64::INFINITY, f64::NAN, 3.4e38, 1e-45];
    xs.extend((0..200).map(|i| (i as f64 * 0.37).exp() * 1e-20));
    writeln!(out, "{}", s.call("numbers", [xs.into()])?.text()).unwrap();
    for n in [0, -1, 700, i64::MAX, i64::MIN] {
        writeln!(out, "{}", s.call("whole", [n.into()])?.text()).unwrap();
    }
    for n in [0, 1, 65, -66, i64::MAX, i64::MIN] {
        writeln!(out, "{}", s.call("bits", [n.into()])?.text()).unwrap();
    }
    writeln!(out, "{:?}", s.call("shuffle", [1.into()])).unwrap();
    writeln!(out, "{:?}", s.quick::<i64, (i64, i64)>("shuffle").unwrap().call(1)).unwrap();
    let batch = s.batch::<[i64; 2], i64>("share")?;
    let mut out_rows = [0; 2];
    assert!(batch.call(&[[7, 2], [5, 0]], &mut out_rows).unwrap_err().contains("item 1"));
    batch.call(&[[7, 2], [-7, 2]], &mut out_rows)?;
    assert_eq!(out_rows, [3, -3]);
    assert!(s.batch::<f64, f64>("identity").is_err()); // this module rounds to f32
    let quick = s.quick::<(i64, i64), i64>("share")?;
    writeln!(out, "{:?} {:?} {:?}", quick.call((-7, 2)), quick.call((7, 0)), quick.call((i64::MIN, -1))).unwrap();
    let places = w.get("places")?;
    let mut at = s.make("Vec3")?;
    at.set("x", 0.3)?;
    let pulled = s.call("pull", [at.clone(), places.clone()])?;
    writeln!(out, "{pulled:?} {:016x}, {} steps", pulled.hash(), steps(s, "pull", || [at.clone(), places.clone()])).unwrap();
    let low = || [places.clone(), 4.5.into()];
    writeln!(out, "{:?}, {} steps", s.call("skips", low())?, steps(s, "skips", low)).unwrap();
    for (from, to) in [(0, 1000), (3, 3), (4, 3), (-7, -2), (i64::MAX, i64::MIN), (i64::MAX - 3, i64::MAX)] {
        writeln!(out, "{:?}, {} steps", s.call("between", [from.into(), to.into()])?, steps(s, "between", || [from.into(), to.into()])).unwrap();
    }
    for (from, to) in [(0, i64::MAX), (i64::MIN, i64::MAX), (i64::MIN, 0), (-1, i64::MAX)] {
        writeln!(out, "{:?}", s.call("between", [from.into(), to.into()])).unwrap();
    }
    let pull = s.quick::<([f32; 3], &[[f32; 3]]), [f32; 3]>("pull")?;
    writeln!(out, "{:?}", pull.call(([0.3, 0.0, 0.0], &w.read("places", "")?))).unwrap();
    // Borrow the same memory from Rust and from the rule, also on phones and the web.
    let shared = s.quick::<([f32; 3], &Value), [f32; 3]>("pull")?;
    let view = places.slice::<[f32; 3]>("")?;
    assert_eq!(shared.call(([0.3, 0.0, 0.0], &places))?, pull.call(([0.3, 0.0, 0.0], view))?);
    let mut items = s.call("fill", [0.into(), 3.into()])?;
    let saved = items.clone();
    let original = saved.slice::<i64>("")?;
    items.slice_mut::<i64>("")?[0] = 42;
    let index = s.quick::<(&Value, i64), i64>("pick")?;
    assert!(index.call((&items, 3)).is_err());
    assert_eq!(index.call((&items, 0))?, 42);
    assert_eq!(original, [0, 1, 2]);
    let mut resident = s.list(original)?;
    resident.as_mut_slice()?[1] = 17;
    assert_eq!(index.call((resident.value(), 1))?, 17);
    assert_eq!(resident.as_slice(), [0, 17, 2]);
    // Small lists that never leave the function, also in a state that was saved in between.
    let mut tally = s.call("noTally", [])?;
    for n in [0, 1, 7, 30, 200] {
        let count = steps(s, "tallied", || [tally.clone(), n.into(), 3.into()]);
        let next = s.call("tallied", [tally.clone(), n.into(), 3.into()])?;
        writeln!(out, "{n} in small lists: {next:?}, {count} steps").unwrap();
        tally = s.restore(&next.save()?)?;
    }
    for at in [4, -1, i64::MIN] {
        writeln!(out, "{:?}", s.call("tallied", [tally.clone(), 5.into(), at.into()])).unwrap();
    }
    // Compiled code says where it is before an operation that takes steps itself.
    let limit = s.limit;
    s.limit = 60;
    let names: Vec<String> = (0..5000).map(|i| format!("name {}", 5000 - i)).collect();
    let why = s.call("sortedLate", [names.iter().map(|n| n.as_str()).collect::<Vec<_>>().into()]).unwrap_err();
    assert!(why.ends_with(":121: took too long"), "{why}");
    s.limit = limit;
    // Each of these fails, and nothing is lost by that.
    let pick = s.quick::<(&[i64], i64), i64>("pick")?;
    s.limit = 1_000_000_000;
    let live = Script::live();
    for _ in 0..3 {
        writeln!(out, "{:?}", s.call("pick", [vec![1i64, 2].into(), 2.into()])).unwrap();
        writeln!(out, "{:?} {:?}", pick.call((&[5, 6], 1)), pick.call((&[], 0))).unwrap();
        writeln!(out, "{:?}", s.call("grow", [i64::MAX.into()])).unwrap();
        writeln!(out, "{:?}", s.call("share", [1.into(), 0.into()])).unwrap();
        writeln!(out, "{:?}", s.call("wrong", [5.into()])).unwrap();
        writeln!(out, "{:?}", s.call("key", [w.clone()])).unwrap();
        // Where this ends depends on the system, and in a browser the line is missing.
        let deep = s.call("deep", [0.into()]).unwrap_err();
        assert!(deep.contains("ran out of stack"), "{deep}");
        s.limit = 1_000_000;
        writeln!(out, "{:?}", s.call("forever", [1.into()])).unwrap();
    }
    writeln!(out, "{} more in memory", Script::live() - live).unwrap();
    writeln!(out, "{:?}", s.call("pick", [vec![1i64, 2].into(), 1.into()])).unwrap();
    writeln!(out, "{:?} {:?}", s.reload(), s.signature("update")).unwrap();
    Ok(())
}

fn all(load: impl Fn(&str, Built, &str) -> Result<Script, String>) -> Result<String, String> {
    let plain = load("plain", built!("plain"), "../save_web/plain")?;
    let added = load("added", built!("added"), "../save_web/added")?;
    let mut world = plain.call("update", [plain.call("start", [])?, plain.make("Input")?, (1.0 / 60.0).into()])?;
    let tick = world.save()?;
    for version in [&plain, &added, &plain] {
        world = version.restore(&world.save()?)?;
        assert_eq!(world.get("item.id")?.int(), 43);
        assert_eq!(world.get("bag.rows.0.id")?.int(), 17);
        assert_eq!(world.save()?, tick);
    }
    let deep = load("deep", built!("deep"), "../save_web/deep")?;
    let (boxed, losses) = deep.restore_report(&tick, None)?;
    assert_eq!(boxed, deep.call("start", [])?);
    assert_eq!(losses, ["`World.tree.Expr.Wrap[0].lives` was removed or renamed (old int, new <removed>)"]);
    assert_eq!(deep.restore(&tick).unwrap_err(), losses[0]);
    let (flat, losses) = plain.restore_report(&boxed.save()?, None)?;
    assert_eq!(flat.get("tree.0.n")?.int(), 7);
    assert_eq!(flat.get("tree.0.lives")?.int(), 0);
    assert_eq!(losses.len(), 1);
    assert!(losses[0].contains("World.tree.Expr.Wrap[0].next"));
    let moved = load("moved", built!("moved"), "../save_web/moved")?;
    let from = "./main.koob::Item";
    let to = "./items.koob::Entry";
    let names = [(from, to), ("./main.koob::Box<./main.koob::Item>", "./main.koob::Box<./items.koob::Entry>")];
    assert!(moved.restore(&tick).unwrap_err().contains("World.item"));
    assert!(moved.restore_mapped(&tick, None, &[(from, to), (from, to)]).is_err());
    assert!(moved.restore_mapped(&tick, None, &[(from, "./main.koob::Part")]).is_err());
    let (back, losses) = moved.restore_mapped(&tick, None, &names)?;
    assert!(losses.is_empty());
    assert_eq!(back, moved.call("start", [])?);
    let old = load("old", built!("old"), "../save_web/old")?;
    let new = load("new", built!("new"), "../save_web/new")?;
    let bytes = old.call("start", [])?.save()?;
    let hex = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    assert_eq!(hex, include_str!("../../save_web/start.txt").trim());
    let (state, changes) = new.restore_report(&bytes, None)?;
    assert_eq!(state.get("hp")?.int(), -17);
    assert_eq!(state.get("more")?.int(), 0);
    assert_eq!(state.get("log.Busy.0")?.text(), "b");
    assert_eq!(changes.len(), 2);
    decimals::check(load("decimals", built!("decimals"), "../decimals")?)?;
    let mut out = String::new();
    play(&mut out, "rocks", &mut load("rocks", built!("rocks"), "../../examples/rocks")?)?;
    play(&mut out, "swarm", &mut load("swarm", built!("swarm"), "../../examples/swarm")?)?;
    parts(&mut out, &mut load("parts", built!("parts"), "parts")?)?;
    Ok(out)
}

pub fn run() -> Result<String, String> {
    let missing = Script::built(built!("parts"), Engine::default()).err().unwrap();
    assert!(missing.contains("`raycast`"), "{missing}");
    let built = all(|_, code, _| Script::built(code, engine()))?;
    let mut other = engine();
    other.give("raycast", |(from, _, _): (Swapped, [f32; 3], f64)| (from.x + from.y + from.z) as f64);
    let swapped = Script::built(built!("parts"), other).err().unwrap();
    assert!(swapped.ends_with("`raycast` takes `y` where Rust has `z`"), "{swapped}");
    let mut other = engine();
    other.give("facing", |s: Turned| s);
    let turned = Script::built(built!("parts"), other).err().unwrap();
    assert!(turned.ends_with("`facing` takes a value with the case `Left` where Rust has `Right`"), "{turned}");
    let mut other = engine();
    other.give("facing", |s: bool| s);
    let number = Script::built(built!("parts"), other).err().unwrap();
    assert!(number.contains("`facing` takes a value that is an enum where Rust has no names for the cases"), "{number}");
    let s = Script::built(built!("parts"), engine())?;
    assert_eq!(s.quick::<Side, Side>("around")?.call(Side::Left)?, Side::Right);
    let mut other = engine();
    other.give("facing", |_: Side| koob::UncheckedCase(200));
    let bad = Script::built(built!("parts"), other)?;
    let error = bad.quick::<Side, koob::UncheckedCase>("around")?.call(Side::Left).unwrap_err();
    assert!(error.contains("enum case"), "{error}");
    assert!(error.contains(&format!("parts.{}:78:", koob::NAME)), "{error}");
    // Two names that are one in C.
    for (built, n) in [(built!("names-1"), 1), (built!("names_1"), 2)] {
        assert_eq!(Script::built(built, Engine::default())?.call("which", [])?.int(), n);
    }
    // Two types of the same name, in two files.
    let homes = || Script::built(built!("homes"), Engine::default());
    let (from, mut to) = (homes()?, vec![homes()?]);
    if Script::LIVE {
        to.push(Script::load(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("homes"))?);
    }
    for s in to {
        for (name, path, n) in [("start", "hp", 17), ("other", "coins", 3)] {
            let bytes = from.call(name, [])?.save()?;
            let back = s.restore(&bytes)?;
            assert_eq!(back.get(path)?.int(), n);
            assert_eq!(back.save()?, bytes);
        }
        assert_eq!(s.adopt(&from.call("start", [])?)?.get("hp")?.int(), 17);
        assert_eq!(s.adopt(&from.call("other", [])?)?.get("coins")?.int(), 3);
        assert_eq!(from.adopt(&s.call("other", [])?)?.get("coins")?.int(), 3);
    }
    let turned = s.quick::<Turned, Turned>("around").err().unwrap();
    assert_eq!(turned, "`around` takes a value with the case `Left` where Rust has `Right`");
    if Script::LIVE {
        let live = all(|name, _, path| {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
            Script::load_with(path, engine()).map_err(|e| format!("{name}: {e}"))
        })?;
        // Built code doesn't know where its files were on this computer.
        let above = [concat!(env!("CARGO_MANIFEST_DIR"), "/"), concat!(env!("CARGO_MANIFEST_DIR"), "\\")];
        let live = above.iter().fold(live.replace("\\\\", "\\"), |s, a| s.replace(a, "")).replace("parts\\", "parts/");
        compare("loaded live", &live)?;
    } else {
        assert!(Script::load("parts").is_err());
    }
    compare("built in", &built)?;
    Ok(format!("{} lines are the same{}", built.lines().count(), if Script::LIVE { ", also when the code is loaded live" } else { "" }))
}

fn compare(what: &str, got: &str) -> Result<(), String> {
    if std::env::var_os("SAVE").is_some() {
        std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/expected.txt"), got).unwrap();
        return Ok(());
    }
    // Git can change the ends of lines.
    let mut expected = EXPECTED.replace('\r', "");
    // Without the optimizer the code takes more steps, and that is all.
    let mut got = got.to_string();
    if std::env::var_os("SKIP_OPTIMIZER").is_some() {
        for s in [&mut got, &mut expected] {
            *s = s.lines().map(|l| l.strip_suffix(" steps").and_then(|l| l.rsplit_once(", ")).map_or(l, |(l, _)| l)).collect::<Vec<_>>().join("\n");
        }
    }
    match got.lines().zip(expected.lines()).find(|(a, b)| a != b) {
        Some((a, b)) => Err(format!("{what}, the code says\n{a}\nand not\n{b}")),
        None if got.lines().count() != expected.lines().count() => Err(format!("{what}, the code says\n{got}")),
        None => Ok(()),
    }
}

/// For a browser, and for Node.
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn check() -> String {
    run().and_then(|said| {
        check_failed_call(false)?;
        check_failed_call(true)?;
        Ok(said)
    }).unwrap_or_else(|e| format!("FAILED: {e}"))
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn host_failure_names_the_call_in_the_loop() {
    check_failed_call(false).unwrap();
    check_failed_call(true).unwrap();
}

#[cfg(any(test, all(target_family = "wasm", target_os = "unknown")))]
fn check_failed_call(nested: bool) -> Result<(), String> {
    let mut e = engine();
    let other = Script::built(built!("parts"), engine())?;
    let pick = other.quick::<(&[i64], i64), i64>("pick")?;
    e.give("raycast", move |_: (Vec3, [f32; 3], f64)| -> f64 {
        if nested {
            // Its error has already been handled before this callback fails.
            assert!(pick.call((&[], 0)).is_err());
        }
        panic!("on purpose")
    });
    let s = Script::built(built!("parts"), e)?;
    let w = s.call("start", [])?;
    let error = s.call("update", [w, 1.0.into()]).unwrap_err();
    if !error.contains(&format!("parts.{}:23:", koob::NAME)) || !error.ends_with("a function of the program around this one failed") {
        return Err(format!("wrong failure from a Rust callback (nested = {nested}): {error}"));
    }
    Ok(())
}
