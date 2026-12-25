//! Checks that names of fields in Rust have to be the ones in the code.
use koob::{Engine, Script, NAME};
use std::path::PathBuf;

fn folder(name: &str, code: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("fields-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join(format!("rules.{NAME}")), code).unwrap();
    d
}

koob::fields! {
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Out { taken: i64, left: i64 }
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct At { x: f64, y: f64 }
    #[derive(Clone, PartialEq, Debug)]
    struct Unit { at: At, r#type: i64, name: String }
    struct Only { n: i64 }
}

#[test]
fn names_of_fields() {
    const CODE: &str = "type Out = { taken: int, left: int }
type At = { x: number, y: number }
type Unit = { at: At, type: int, name: string }
type World = { units: Unit[], both: Out }
declare function near(at: At, by: int): Out { return { taken: by, left: 0 } }
function f(x: int): Out { return { taken: 1, left: 2 } }
function move(u: Unit, by: At): Unit { return { ...u, at: { x: u.at.x + by.x, y: u.at.y + by.y } } }
function look(at: At, by: int): Out uses Engine { return near(at, by) }
function start(): World { return { units: [move({ at: { x: 1, y: 2 }, type: 3, name: \"a\" }, { x: 1, y: 1 })], both: f(1) } }
";
    let engine = || {
        let mut e = Engine::default();
        e.give("near", |(at, by): (At, i64)| Out { taken: at.x as i64 + by, left: at.y as i64 });
        e
    };
    let dir = folder("names", CODE);
    let s = Script::load_with(&dir, engine()).unwrap();
    assert_eq!(s.quick::<i64, Out>("f").unwrap().call(5).unwrap(), Out { taken: 1, left: 2 });
    assert_eq!(s.quick::<(At, i64), Out>("look").unwrap().call((At { x: 7., y: 9. }, 1)).unwrap(), Out { taken: 8, left: 9 });
    let unit = Unit { at: At { x: 1., y: 2. }, r#type: 3, name: "b".into() };
    let moved = s.quick::<(Unit, At), Unit>("move").unwrap().call((unit.clone(), At { x: 1., y: -1. })).unwrap();
    assert_eq!(moved, Unit { at: At { x: 2., y: 1. }, ..unit });
    // Names in Rust are only looked at where there are some.
    assert!(s.quick::<i64, [i64; 2]>("f").is_ok() && s.quick::<(([f64; 2], i64, String), At), (At, i64, String)>("move").is_ok());
    let mut w = s.call("start", []).unwrap();
    assert_eq!(w.read::<Unit>("units", "").unwrap()[0].at, At { x: 2., y: 3. });
    w.write("units", "at", vec![At { x: 5., y: 6. }]).unwrap();
    assert_eq!(w.read::<At>("units", "at").unwrap(), [At { x: 5., y: 6. }]);
    let why = |e: Option<String>| e.unwrap();
    assert_eq!(why(s.quick::<Only, Out>("f").err()), "`f` takes a value without a name where Rust has `n`");

    // The types stay the same, so only the names can tell.
    let load = |from: &str, to: &str| Script::load_with(folder("names", &CODE.replace(from, to)), engine());
    let s = load("taken: int, left: int }\n", "left: int, taken: int }\n");
    assert!(why(s.err()).ends_with("`near` returns `left` where Rust has `taken`"));
    let s = Script::load(&dir).unwrap();
    assert_eq!(why(s.quick::<i64, Out>("f").err()), "`f` returns `left` where Rust has `taken`");
    let s = load("x: number, y: number }\n", "y: number, x: number }\n");
    assert!(why(s.err()).ends_with("`near` takes `y` where Rust has `x`"));
    let s = Script::load(&dir).unwrap();
    assert_eq!(why(s.quick::<(Unit, At), Unit>("move").err()), "`move` takes `at.y` where Rust has `at.x`");
    let w = s.call("start", []).unwrap();
    assert_eq!(why(w.read::<At>("units", "at").err()), "At has `y` where Rust has `x`");
    std::fs::remove_dir_all(dir).unwrap();
}
