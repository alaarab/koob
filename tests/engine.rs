//! Checks functions in Rust that the code calls, and whole lists that go between the two.
use koob::{Engine, Script, UncheckedCase, Value, NAME};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const RULES: &str = r#"
interface Vec3 { x: number, y: number, z: number }
type Mood = "calm" | "angry"
interface Rat { id: int, at: Vec3, angry: boolean, name: string, mood: Mood }
interface World { rats: Rat[], places: Vec3[], ids: int[], names: string[], seen: number }
declare function raycast(from: Vec3, direction: Vec3, length: number): number { return -1 }
declare function slide(id: int, by: Vec3): Vec3 { return by }
declare function say(what: string, loud: boolean): string { return what }
function start(): World { return { rats: [], places: [], ids: [], names: ["x"], seen: 3 } }
function update(w: World, dt: number): World uses Engine {
  w.seen = 0
  for (let i = 0; i < w.places.length; i++) {
    const free = raycast(w.places[i], { x: 1, y: 0, z: 0 }, 10)
    w.places[i] = w.places[i].slide2(i, free * dt)
    w.seen += free
  }
  for (const r of w.rats) r.name = say(r.name + "!", r.angry)
  return w
}
function slide2(at: Vec3, id: int, by: number): Vec3 uses Engine {
  const d = slide(id, { x: by, y: 0, z: 0 })
  return { x: at.x + d.x, y: at.y + d.y, z: at.z + d.z }
}
function twice(): int uses Engine { const a = raycast({ x: 0, y: 0, z: 0 }, { x: 0, y: 0, z: 0 }, 1); raycast({ x: 0, y: 0, z: 0 }, { x: 0, y: 0, z: 0 }, 1); return a == raycast({ x: 0, y: 0, z: 0 }, { x: 0, y: 0, z: 0 }, 1) ? 1 : 0 }
test("the stand-in", { Engine: fake }, () => {
  let w = start()
  w.places.push({ x: 1, y: 2, z: 3 })
  w = update(w, 1)
  expect(w.places[0].x).toBe(0)
})
"#;

fn folder(name: &str, code: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("engine-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join(format!("rules.{NAME}")), code).unwrap();
    d
}

#[test]
fn a_callback_cannot_make_match_choose_a_nonexistent_case() {
    let dir = folder("callback-case", "enum Side { Left, Right }
declare function side(n: int): Side { return Side.Left }
function choose(n: int): int uses Engine {
  return match (side(n)) { Left => 11, Right => 22 }
}");
    let mut engine = Engine::default();
    engine.give("side", |n: i64| UncheckedCase(n as u8));
    let script = Script::load_with(&dir, engine).unwrap();
    let choose = script.quick::<i64, i64>("choose").unwrap();
    assert_eq!(choose.call(0).unwrap(), 11);
    let error = choose.call(200).unwrap_err();
    assert!(error.contains("enum case"), "{error}");
    assert!(error.contains(&format!("rules.{NAME}:4:")), "{error}");
    assert_eq!(choose.call(1).unwrap(), 22);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn callbacks_check_only_the_active_payload_in_each_version() {
    let code = "enum Side { Left, Right }
enum Color { Red, Green, Blue }
enum Pick { Turn(Side), Paint(Color), Wait }
type Order = { id: int, pick: Pick }
declare function order(n: int): Order { return { id: n, pick: Pick.Wait } }
function next(n: int): Order uses Engine { return order(n) }";
    let dir = folder("callback-payload", code);
    let mut engine = Engine::default();
    engine.give("order", |n: i64| (7_i64, UncheckedCase(n as u8), UncheckedCase(2)));
    let mut script = Script::load_with(&dir, engine).unwrap();
    type Order = (i64, UncheckedCase, UncheckedCase);
    let old = script.quick::<i64, Order>("next").unwrap();
    assert!(old.call(0).unwrap_err().contains("enum case"));
    assert_eq!(old.call(1).unwrap(), (7, UncheckedCase(1), UncheckedCase(2)));
    assert_eq!(old.call(2).unwrap().1, UncheckedCase(2));
    std::fs::write(dir.join(format!("rules.{NAME}")), code.replace("Left, Right", "Left, Right, Back")).unwrap();
    assert!(script.reload().unwrap());
    assert_eq!(script.quick::<i64, Order>("next").unwrap().call(0).unwrap().2, UncheckedCase(2));
    assert!(old.call(0).unwrap_err().contains("enum case"));
    std::fs::remove_dir_all(dir).unwrap();
}

fn check(code: &str) {
    let dir = folder("a", code);
    let calls = Arc::new(Mutex::new(vec![]));
    let mut e = Engine::default();
    let c = calls.clone();
    e.give("raycast", move |(from, _, length): ([f32; 3], [f32; 3], f64)| {
        c.lock().unwrap().push(from[0]);
        length - from[0] as f64
    });
    e.give("slide", |(id, by): (i64, [f32; 3])| [by[0], id as f32, 0.5]);
    e.give("say", |(what, loud): (String, bool)| if loud { what.to_uppercase() } else { what });
    let mut s = Script::load_with(&dir, e).unwrap();
    let mut w = s.call("start", []).unwrap();
    w.write("places", "", vec![[1f32, 2., 3.], [4., 5., 6.]]).unwrap();
    w.arrange("rats", &[None, None]).unwrap();
    w.write("rats", "name", vec!["ann".to_string(), "bob".into()]).unwrap();
    w.write("rats", "angry", vec![false, true]).unwrap();
    w.write("rats", "id", vec![7i64, 8]).unwrap();
    w.write("rats", "at", vec![[1f64, 2., 3.], [4., 5., 6.]]).unwrap();
    w.write("rats", "at.y", vec![20f32, 50.]).unwrap();
    w.write("rats", "mood", vec![UncheckedCase(0), UncheckedCase(1)]).unwrap();
    w.write("ids", "", vec![4i64, 5, 6]).unwrap();
    let before = w.clone();
    let w = s.call("update", [w, 0.5.into()]).unwrap();
    assert_eq!(*calls.lock().unwrap(), [1., 4.]);
    assert_eq!(w.read::<[f32; 3]>("places", "").unwrap(), [[5.5, 2., 3.5], [7., 6., 6.5]]);
    assert_eq!(before.read::<[f64; 3]>("places", "").unwrap(), [[1., 2., 3.], [4., 5., 6.]]);
    assert_eq!(w.read::<String>("rats", "name").unwrap(), ["ann!", "BOB!"]);
    assert_eq!(w.read::<f32>("rats", "at.y").unwrap(), [20., 50.]);
    assert_eq!(w.read::<(i64, [f32; 3], bool, String, UncheckedCase)>("rats", "").unwrap()[1], (8, [4., 50., 6.], true, "BOB!".into(), UncheckedCase(1)));
    assert_eq!(w.get("rats.1.mood").unwrap().object().case(), "angry");
    assert_eq!((w.len_at("rats").unwrap(), w.get("seen").unwrap().float()), (2, 15.));
    // Rows move, come and go.
    let mut r = w.clone();
    r.arrange("rats", &[Some(1), None, Some(0), Some(1)]).unwrap();
    assert_eq!(r.read::<String>("rats", "name").unwrap(), ["BOB!", "", "ann!", "BOB!"]);
    assert_eq!(w.len_at("rats").unwrap(), 2);
    // Calls that only copy.
    let quick = s.quick::<([f32; 3], i64, f64), [f32; 3]>("slide2").unwrap();
    assert_eq!(quick.call(([1., 2., 3.], 7, 4.)).unwrap(), [5., 9., 3.5]);
    let join = s.quick::<(String, bool), String>("say").unwrap();
    assert_eq!(join.call(("ab".into(), true)).unwrap(), "AB");
    assert!(s.quick::<(String, i64), String>("say").is_err() && s.quick::<(), i64>("none").is_err());
    // Calls stay, even if nothing uses what they return.
    calls.lock().unwrap().clear();
    assert_eq!(s.call("twice", []).unwrap().int(), 1);
    assert_eq!(calls.lock().unwrap().len(), 3);
    // Mistakes.
    for bad in [w.read::<f32>("rats", "at").err(), w.read::<f32>("rats", "nose").err(), w.read::<f32>("seen", "").err(), r.write("rats", "id", vec![1i64]).err(), r.arrange("rats", &[Some(4)]).err()] {
        assert!(bad.is_some());
    }
    assert_eq!(s.fields("Vec3").unwrap()[1], ("y".into(), "number".into()));
    assert_eq!(s.cases("Mood").unwrap(), ["calm", "angry"]);
    assert_eq!(s.signature("update").unwrap(), (vec!["World".into(), "number".into()], "World".into()));
    // A new field starts as what a fresh state has.
    let new = code.replace("seen: number }", "seen: number, speed: number }").replace("seen: 3 }", "seen: 3, speed: 9 }");
    std::fs::write(dir.join(format!("rules.{NAME}")), new).unwrap();
    assert!(s.reload().unwrap());
    let base = s.call("start", []).unwrap();
    let n = s.adopt_into(&w, Some(base)).unwrap();
    assert_eq!((n.get("speed").unwrap().float(), n.get("seen").unwrap().float()), (9., 15.));
    assert_eq!(n.read::<String>("names", "").unwrap(), ["x"]);
    assert_eq!(n.len_at("rats").unwrap(), 2);
    drop((n, w, r, before));
    assert_eq!(Script::live(), 0);
    std::fs::remove_dir_all(dir).unwrap();
}

/// One test, so that nothing else is on the heap when it counts what is left.
#[test]
fn engine() {
    check(RULES);
    check(&format!("const FLOAT_BITS = 32\n{RULES}"));

    // Without the program around it, the code's own functions run.
    let dir = folder("b", RULES);
    let s = Script::load(&dir).unwrap();
    let mut w = s.call("start", []).unwrap();
    w.write("places", "", vec![[1f32, 2., 3.]]).unwrap();
    assert_eq!(s.call("update", [w, 1.0.into()]).unwrap().get("places.0.x").unwrap().float(), 0.);

    // What doesn't fit is found when it loads.
    let mut e = Engine::default();
    e.give("raycast", |_: f64| 1.0);
    assert!(Script::load_with(&dir, e).err().unwrap().contains("`raycast` takes"));
    let mut e = Engine::default();
    e.give("raycast", |_: ([f32; 3], [f32; 3], f64)| -> f64 { panic!("on purpose") });
    let s = Script::load_with(&dir, e).unwrap();
    let mut w: Value = s.call("start", []).unwrap();
    w.write("places", "", vec![[1f32, 2., 3.]]).unwrap();
    assert!(s.call("update", [w, 1.0.into()]).unwrap_err().contains("around this one failed"));
    for (code, why) in [
        ("declare function f(a: int[]) { }", "holds a list"),
        ("declare function f(a: int): int { a++; return a }", "can't change"),
        ("declare function f(a: int): int { return a }\nfunction g(): int { return f(1) }", "uses Engine"),
    ] {
        std::fs::write(dir.join(format!("rules.{NAME}")), code).unwrap();
        let e = Script::load(&dir).err().unwrap();
        assert!(e.contains(why), "{e}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_failed_host_call_names_the_line_that_called_it() {
    let dir = folder("host-line", "declare function host(): int { return 0 }\nfunction add(): int uses Engine {\n  return 1 + host()\n}");
    let mut e = Engine::default();
    e.give("host", |(): ()| -> i64 { panic!("on purpose") });
    let s = Script::load_with(&dir, e).unwrap();
    let error = s.call("add", []).unwrap_err();
    std::fs::remove_dir_all(dir).unwrap();
    assert!(error.contains(&format!("rules.{NAME}:3:")), "{error}");
}
