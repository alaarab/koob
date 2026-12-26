//! Checks the way in from Rust.
use koob::{Script, Value, NAME};
use std::path::PathBuf;

const RULES: &str = r#"
enum Mode { Calm, Angry }
type Point = { x: number, y: number }
type Enemy = { at: Point, name: string, mode: Mode, hits: int[] }
type World = { step: int, enemies: Enemy[], title: string, seen: Record<string, Point>, moods: Record<Mode, int> }
function start(count: int): World {
  let w: World = { step: 0, enemies: [], title: "literal", seen: {}, moods: {} }
  for (let i = 0; i < count; i++) {
    w.enemies.push({ at: { x: i, y: 0 }, name: "e" + i, mode: Mode.Calm, hits: [i] })
  }
  return w
}
function update(w: World, seconds: number): World {
  w.step++
  for (let i = 0; i < w.enemies.length; i++) { w.enemies[i].at.x += seconds }
  return w
}
function meet(ref w: World) { w.seen["a b"] = { x: 1, y: 2 }; w.seen["c"] = w.seen["a b"]; w.moods[Mode.Angry] = 4 } function count(ref w: World): int { w.step++; return w.step }
function total(w: World): number { let t = 0.0; for (const e of w.enemies) { t += e.at.x } return t }
function furthest(ps: Point[], names: string[]): string { let best = 0; for (let i = 0; i < ps.length; i++) { if (ps[i].x > ps[best].x) { best = i } } return names[best] }
function digest(w: World): int { return hash(w) }
function names(w: World): string[] { let out: string[] = []; for (const e of w.enemies) { out.push(e.name) } return out }
function broken(w: World): int {
  const copy = update(w, 1)
  return copy.enemies[99].hits[0]
}
function deep(n: int): int { return deep(n + 1) + 1 }
function forever(n: int): int { while (true) { } return n }
function fib(n: int): int { return n < 2 ? n : fib(n - 1) + fib(n - 2) }
function divide(a: int, b: int): int { return Math.trunc(a / b) }
function rem(a: int, b: int): int { return a % b }
"#;

fn folder(name: &str, code: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("script-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join(format!("rules.{NAME}")), code).unwrap();
    d
}

const EVENTS: &str = r#"
enum Event { Quit, Hit(int, string), Move(int[], Point) }
type Point = { x: number }
type Log = { last: Event, all: Event[] }
function log(): Log { return { last: Event.Quit, all: [] } }
function add(l: Log, e: Event): Log { l.all.push(l.last); l.last = e; return l }
function damage(e: Event): int { return match (e) { Hit(n, who) => n + who.length, Move(steps, _) => steps.length, Quit => 0 } }
function fall(e: Event): Event { return match (e) { Move(steps, p) => Event.Move(steps, { x: p.x + 1 }), _ => e } }
"#;

/// Enums that hold values.
fn cases() {
    let dir = folder("cases", EVENTS);
    let mut s = Script::load(&dir).unwrap();
    let hit = |n: i64| Value::Case("Hit".into(), vec![n.into(), "rat".into()]);
    assert_eq!(s.call("damage", [hit(4)]).unwrap().int(), 7);
    assert_eq!(s.call("damage", ["Quit".into()]).unwrap().int(), 0);
    let mut l = s.call("log", []).unwrap();
    for n in 0..3 {
        l = s.call("add", [l, hit(n)]).unwrap();
    }
    assert_eq!(format!("{l:?}"), r#"Log { last: Hit(2, "rat"), all: [Quit, Hit(0, "rat"), Hit(1, "rat")] }"#);
    assert_eq!(l.get("last.1").unwrap().text(), "rat");
    assert!(l.get("last.2").is_err());
    let old = l.clone();
    l.set("all.1.0", 9).unwrap();
    assert_eq!((l.get("all.1.0").unwrap().int(), old.get("all.1.0").unwrap().int()), (9, 0));
    // What doesn't fit changes nothing.
    for bad in ["Hit".into(), "None".into(), Value::Case("Hit".into(), vec!["a".into(), hit(1)]), Value::Case("Hit".into(), vec![1.into(), 2.into()])] {
        assert!(l.set("last", bad).is_err());
    }
    let moved = Value::Case("Move".into(), vec![vec![1i64, 2].into(), l.get("last").unwrap()]);
    assert!(l.set("last", moved).is_err());
    assert_eq!(l.get("last.0").unwrap().int(), 2);
    l.set("last", "Quit").unwrap();
    assert_eq!(l.get("last").unwrap().object().case(), "Quit");

    // New code, in which the cases have moved and one of them holds something else.
    let new = EVENTS.replace("Quit, Hit(int, string)", "Hit(int, string, int[]), Wait(string), Quit").replace("Hit(n, who)", "Hit(n, who, _)").replace("Quit => 0", "Wait | Quit => 0");
    std::fs::write(dir.join(format!("rules.{NAME}")), new).unwrap();
    assert!(s.reload().unwrap());
    let n = s.adopt(&l).unwrap();
    assert_eq!(format!("{n:?}"), r#"Log { last: Quit, all: [Quit, Hit(9, "rat", []), Hit(1, "rat", [])] }"#);
    assert_eq!(s.call("damage", [n.get("all.1").unwrap()]).unwrap().int(), 12);
    std::fs::remove_dir_all(dir).unwrap();
}

/// One test, so that nothing else is on the heap when it counts what is left.
#[test]
fn script() {
    deep_code_in_a_small_thread();
    imports();
    shared_tree();
    odd_cases();
    cases();
    assert_eq!(Script::live(), 0);
    let dir = folder("a", RULES);
    let mut s = Script::load(&dir).unwrap();

    let why = s.call("rem", [i64::MIN.into(), (-1_i64).into()]).unwrap_err();
    assert!(why.ends_with(":31: integer overflow, or division by zero"), "{why}");
    assert_eq!(s.call("rem", [i64::MIN.into(), 3.into()]).unwrap().int(), -2);

    let start = s.call("start", [3.into()]).unwrap();
    let mut w = start.clone();
    for _ in 0..10 {
        w = s.call("update", [w, 0.5.into()]).unwrap();
    }
    // The snapshot hasn't changed.
    assert_eq!(start.get("step").unwrap().int(), 0);
    assert_eq!(start.get("enemies.2.at.x").unwrap().float(), 2.0);
    assert_eq!(w.get("enemies.2.at.x").unwrap().float(), 7.0);
    assert_eq!(s.call("total", [w.clone()]).unwrap().float(), 18.0);
    assert_eq!(s.call("digest", [w.clone()]).unwrap().int(), w.hash());
    assert_eq!(format!("{:?}", s.call("names", [w.clone()]).unwrap()), r#"["e0", "e1", "e2"]"#);
    assert!(w != start && w == w.clone());

    // Playing from a snapshot again leads to the same state.
    let mut again = start.clone();
    for _ in 0..10 {
        again = s.call("update", [again, 0.5.into()]).unwrap();
    }
    assert!(again == w && again.hash() == w.hash());

    // Rust can change the state.
    let before = w.clone();
    w.set("enemies.1.at.x", 100.0).unwrap();
    w.set("enemies.1.mode", "Angry").unwrap();
    w.set("enemies.1.name", "boss").unwrap();
    let moved = w.get("enemies.0.at").unwrap();
    w.set("enemies.2.at", moved).unwrap();
    assert_eq!(before.get("enemies.1.at.x").unwrap().float(), 6.0);
    assert_eq!(format!("{:?}", w.get("enemies.1").unwrap()), r#"Enemy { at: Point { x: 100.0, y: 0.0 }, name: "boss", mode: Angry, hits: [1] }"#);
    assert_eq!(w.get("enemies").unwrap().object().len(), 3);
    assert_eq!(w.set("enemies.1.at.x", 1).unwrap_err(), "this has to be number, not 1");
    assert_eq!(w.set("enemies.7.at", 1).unwrap_err(), "there is no item `7` in a list of 3");
    assert_eq!(w.set("enemies.1.zip", 1).unwrap_err(), "Enemy has no `zip`");
    assert_eq!(w.set("enemies.1.mode", "Sad").unwrap_err(), "this has to be Mode, not Sad");
    let mut p = s.make("Point").unwrap();
    p.set("y", 2.0).unwrap();
    assert_eq!(format!("{p:?}"), "Point { x: 0.0, y: 2.0 }");
    assert_eq!(s.call("total", [p.clone()]).unwrap_err(), "argument 1 of `total`: this has to be World, not Point");
    assert_eq!(s.call("update", [w.clone(), w.clone()]).unwrap_err(), "argument 2 of `update`: this has to be number, not World");
    assert_eq!(s.call("nope", []).unwrap_err(), "there is no function `nope`");
    // Two results at once can't be told apart here, only with `quick`.
    assert_eq!(s.call("count", [w.clone()]).unwrap_err(), "`count` gives back 2 values, and only `quick` can take more than one");
    let (step, counted) = s.quick::<Value, (i64, Value)>("count").unwrap().call(w.clone()).unwrap();
    assert_eq!((step, counted.get("step").unwrap().int()), (w.get("step").unwrap().int() + 1, step));
    drop(counted);
    drop((again, before, p));

    // Maps.
    let mut met = s.call("meet", [w.clone()]).unwrap();
    met.set("seen.a b.x", 5.0).unwrap();
    assert_eq!(format!("{:?}", met.get("seen").unwrap()), r#"{"a b": Point { x: 5.0, y: 2.0 }, "c": Point { x: 1.0, y: 2.0 }}"#);
    assert_eq!(met.get("moods.Angry").unwrap().int(), 4);
    assert_eq!(met.get("seen").unwrap().object().len(), 2);
    assert_eq!(met.get("seen.z").unwrap_err(), "there is no key `z` in the map");
    assert!(met.set("seen.z", 1.0).is_err() && met.set("seen.keys", 1).is_err());

    // Lists made in Rust.
    let point = |x: f64| {
        let mut p = s.make("Point").unwrap();
        p.set("x", x).unwrap();
        p
    };
    assert_eq!(s.call("furthest", [vec![point(3.0), point(9.0)].into(), vec!["a", "b"].into()]).unwrap(), Value::from("b"));
    let e = s.call("furthest", [vec![point(3.0), 1.into(), point(4.0)].into(), Value::List(vec![])]).unwrap_err();
    assert_eq!(e, "argument 1 of `furthest`: this has to be Point, not 1");
    assert!(s.call("furthest", [1.into(), vec![point(1.0)].into()]).is_err());
    assert!(s.call("total", [vec![point(1.0)].into()]).unwrap_err().ends_with("not a list"));

    // A mistake in the script is an error in Rust, also on other threads.
    std::thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| {
                for _ in 0..50 {
                    assert!(s.call("deep", [1.into()]).unwrap_err().ends_with("forever"));
                    assert!(s.call("divide", [1.into(), 0.into()]).unwrap_err().contains(":30: integer overflow"));
                    assert_eq!(s.call("divide", [7.into(), 2.into()]).unwrap().int(), 3);
                    assert_eq!(s.call("total", [w.clone()]).unwrap().float(), w.clone().get("enemies.0.at.x").unwrap().float() * 2.0 + 100.0);
                }
            });
        }
    });
    let live = Script::live();
    assert!(s.call("broken", [w.clone()]).unwrap_err().contains("there is no item 99 in a list or string of 3"));
    // The failed call leaves nothing behind, and doesn't harm what was there.
    assert_eq!(Script::live(), live);

    // A script can't hang the program.
    assert!(s.call("forever", [1.into()]).unwrap_err().ends_with(":28: took too long"));
    assert!(s.call("fib", [90.into()]).unwrap_err().ends_with(":29: took too long"));
    s.limit = 177;
    assert_eq!(s.call("fib", [10.into()]).unwrap().int(), 55);
    s.limit = 176;
    assert!(s.call("fib", [10.into()]).is_err());
    s.limit = 1000;

    // New code takes over the running state.
    assert!(!s.reload().unwrap());
    let new = RULES.replace("type Enemy = { at", "type Enemy = { armor: int, tags: string[], at").replace("hits: [i] }", "hits: [i], armor: 1, tags: [] }");
    std::fs::write(dir.join(format!("rules.{NAME}")), new.replace("+= seconds", "-= seconds").replace("Calm, Angry", "Angry, Calm")).unwrap();
    assert!(s.reload().unwrap());
    assert!(s.call("total", [w.clone()]).unwrap_err().contains("adopt"));
    let met_too = s.adopt(&met).unwrap();
    assert_eq!(met_too.get("seen.a b.x").unwrap().float(), 5.0);
    // The cases of Mode have changed places, so a map with Mode as its key starts over.
    assert_eq!(met_too.get("moods").unwrap().object().len(), 0);
    drop((met, met_too));
    let n = s.adopt(&w).unwrap();
    assert_eq!(n.get("title").unwrap(), Value::from("literal"));
    assert_eq!(format!("{:?}", n.get("enemies.1").unwrap()), r#"Enemy { armor: 0, tags: [], at: Point { x: 100.0, y: 0.0 }, name: "boss", mode: Angry, hits: [1] }"#);
    let n = s.call("update", [n, 1.0.into()]).unwrap();
    assert_eq!(n.get("enemies.1.at.x").unwrap().float(), 99.0);

    // A broken save keeps the old code.
    std::fs::write(dir.join(format!("rules.{NAME}")), "function start( {").unwrap();
    assert!(s.reload().unwrap_err().contains(":1: "));
    s.call("update", [n, 1.0.into()]).unwrap();

    drop((w, start));
    assert_eq!(Script::live(), 0);
    std::fs::remove_dir_all(dir).unwrap();
    failures();
}

const MATCH: &str = r#"
enum Order { Wait, Go(int[], string) }
type Unit = { id: int, name: string, path: int[], order: Order, bag: Record<string, int[]> }
type World = { tick: int, units: Unit[], log: string[], groups: Unit[][] }
function start(): World { let w: World = { tick: 0, units: [], log: [], groups: [] }; for (let i = 0; i < 12; i++) spawn(w); return w }
function spawn(ref w: World) {
  const n = w.tick * 10 + w.units.length
  w.units.push({ id: n, name: `unit ${n}`, path: [n], order: Order.Wait, bag: { "gold": [n] } })
}
function update(w: World): World {
  w.tick++
  for (const u of w.units) {
    u.path.push(w.tick)
    u.order = u.id % 2 == 0 ? Order.Go(u.path, u.name) : Order.Wait
    u.bag[`${w.tick % 3}`] = [...u.path, u.id]
    if (u.path.length > 4) u.path.shift()
  }
  w.units = w.units.filter(u => (u.id + w.tick) % 7 != 0)
  while (w.units.length < 12) spawn(w)
  w.groups = [w.units.slice(0, 2), w.units.sortBy(u => -u.id)]
  w.log = [...w.log.slice(-3), w.units.map(u => u.name).join(" ")]
  return w
}
function broken(w: World): World { let next = update(w); next.units[0].id = [1, 2][w.units.length]; return next }
function peek(w: World, names: string[]): string { return names[w.tick] + names[w.units.length] }
function endless(n: int): int { let all: int[] = []; while (true) all.push(n); return all.length }
function past(n: int): int { const all = [n, n]; return all[n + 2] }
function below(n: int): int { expect(n < 0); return n }
function same(n: int): int { expect(`${n}!`).toBe(`${n}?`); return n }
function said(name: string): string { return name + `${name.length}`.slice(0, 1) + [name][name.length] }
"#;

/// Calls that fail at any moment, while Rust holds other states. Nothing may be lost or harmed.
fn failures() {
    let dir = folder("failures", MATCH);
    let mut s = Script::load(&dir).unwrap();
    let mut states = vec![s.call("start", []).unwrap()];
    for i in 0..8 {
        states.push(s.call("update", [states[i].clone()]).unwrap());
    }
    // Rust also holds parts of them.
    let parts = [states[8].get("units").unwrap(), states[8].get("groups.1.2").unwrap(), states[3].get("units.0.order").unwrap()];
    let all = |v: &[Value]| v.iter().map(|x| (x.hash(), format!("{x:?}"))).collect::<Vec<_>>();
    let (want, want_parts, live) = (all(&states), all(&parts), Script::live());
    // Each time, the call gets a little further before it has to stop.
    let mut stopped = 0;
    for limit in 0.. {
        s.limit = limit;
        let i = limit as usize % 8;
        let result = s.call("update", [states[i].clone()]);
        s.limit = 1_000_000;
        match result {
            Ok(w) if i == 7 => {
                assert!(w == states[8]);
                break;
            }
            Ok(w) => assert!(w == states[i + 1]),
            Err(_) => stopped += 1,
        }
        assert_eq!(Script::live(), live, "after {limit} steps");
        // A state that only the failed call had.
        let mut own = s.call("update", [states[i].clone()]).unwrap();
        own.set("units.1.path", vec![1i64, 2]).unwrap();
        assert!(s.call("broken", [own]).is_err());
        assert_eq!(Script::live(), live, "after {limit} steps");
    }
    assert!(stopped > 50, "{stopped}");
    assert!(all(&states) == want && all(&parts) == want_parts);

    let quick = s.quick::<String, String>("said").unwrap();
    let mut fail = || {
        assert!(s.call("broken", [states[8].clone()]).is_err());
        assert!(s.call("peek", [states[0].clone(), vec!["a", "b"].into()]).is_err());
        assert!(quick.call("someone".into()).is_err());
        for name in ["past", "below", "same"] {
            assert!(s.call(name, [5.into()]).is_err());
        }
    };
    (0..100).for_each(|_| fail());
    let before = memory();
    (0..10_000).for_each(|_| fail());
    let grown = memory() - before;
    assert!(grown < 1000, "10,000 failures took {grown} kB");
    // This one has 16 MB in the end, and each time the same.
    s.limit = 1_000_000;
    let mut endless = || assert!(s.call("endless", [1.into()]).unwrap_err().contains("took too long"));
    (0..3).for_each(|_| endless());
    let before = memory();
    (0..100).for_each(|_| endless());
    let grown = memory() - before;
    assert!(grown < 1000, "100 calls that didn't end took {grown} kB");
    assert_eq!(Script::live(), live);
    assert!(all(&states) == want && all(&parts) == want_parts);
    // What the counts say is still right, so a state that nothing else holds can go on in place.
    drop(parts);
    while let Some(w) = states.pop() {
        s.call("update", [w]).unwrap();
        assert!(all(&states) == want[..states.len()]);
    }
    assert_eq!(Script::live(), 0);
    std::fs::remove_dir_all(dir).unwrap();
}

/// How much memory this program has, in kB. Windows has no such command.
fn memory() -> i64 {
    if cfg!(windows) {
        return 0;
    }
    let out = std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output().unwrap();
    String::from_utf8(out.stdout).unwrap().trim().parse().unwrap()
}

/// A file outside of the folder is part of the program when something imports from it, also when it changes.
fn imports() {
    let dir = folder("imports", "import { twice as double } from \"../script-shared\"\nfunction f(n: int): int { return double(n) + twice() }\nfunction twice(): int { return 1 }");
    let shared = dir.parent().unwrap().join(format!("script-shared.{NAME}"));
    let write = |by: i32| std::fs::write(&shared, format!("export function twice<T extends int | number>(n: T): T {{ return n * {by} }}")).unwrap();
    write(2);
    let mut s = Script::load(&dir).unwrap();
    assert_eq!(s.call("f", [5.into()]).unwrap().int(), 11);
    assert!(!s.reload().unwrap());
    std::thread::sleep(std::time::Duration::from_millis(20));
    write(30);
    assert!(s.reload().unwrap());
    assert_eq!(s.call("f", [5.into()]).unwrap().int(), 151);
    std::fs::remove_file(shared).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

/// A game can load code in any thread, and most have a small stack.
fn deep_code_in_a_small_thread() {
    let load = |name: &str, value: String| Script::load(folder(name, &format!("function f(): int {{ return {value} }}")));
    let sum = |n: usize| vec!["1"; n].join(" + ");
    let s = load("long", sum(900)).unwrap();
    assert_eq!(s.call("f", []).unwrap().int(), 900);
    load("deep", format!("{}1{}", "(".repeat(90), ")".repeat(90))).unwrap();
    for (name, value) in [("longer", sum(100_000)), ("deeper", "(".repeat(100_000))] {
        let e = load(name, value).err().unwrap();
        assert!(e.contains("too long") || e.contains("too deeply"), "{e}");
    }
}

/// Each level adds one list, including after migration.
fn shared_tree() {
    let dir = folder("shared-tree", r#"
        type Tree = { n: int, kids: Tree[] }
        function tree(): Tree {
            let t: Tree = { n: 0, kids: [] }
            for (let i = 0; i < 12; i++) t = { n: i, kids: [t, t] }
            return t
        }
    "#);
    let tree = Script::load(&dir).unwrap().call("tree", []).unwrap();
    let next = Script::load(&dir).unwrap();
    let before = Script::live();
    let mut adopted = next.adopt(&tree).unwrap();
    assert_eq!(Script::live() - before, 12);
    assert_eq!(adopted.hash(), tree.hash());
    adopted.set("kids.0.kids.0.n", 100).unwrap();
    assert_eq!(adopted.get("kids.1.kids.0.n").unwrap().int(), 9);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A case can be any text, also one that looks like a name that the compiler marked.
fn odd_cases() {
    let dir = folder("odd-cases", r#"
        type Odd = "a\u00011" | "a"
        function odd(first: boolean): Odd { return first ? "a\u00011" : "a" }
    "#);
    let mut script = Script::load(&dir).unwrap();
    assert_eq!(script.call("odd", [true.into()]).unwrap().object().case(), "a\u{1}1");
    assert_eq!(script.call("odd", [false.into()]).unwrap().object().case(), "a");
    std::fs::remove_dir_all(dir).unwrap();
}
