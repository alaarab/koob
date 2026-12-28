//! Checks that names of fields and cases in Rust have to be the ones in the code.
use koob::{Engine, Script, UncheckedCase, NAME};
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

koob::cases! {
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Kind { Add, Remove, r#Move }
    #[derive(Debug, PartialEq)]
    enum Two { Add, Remove }
    #[derive(Debug, PartialEq)]
    enum Move { Stay, Go }
    #[derive(Debug, PartialEq)]
    enum Moved { Go, Stay }
}
koob::fields! {
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Change { kind: Kind, by: i64 }
    struct Inside { change: Change, on: bool }
    #[derive(Debug)]
    struct Less { kind: Kind }
    #[derive(Debug)]
    struct More { kind: Kind, by: i64, to: i64 }
    #[derive(Debug)]
    struct Text { kind: Kind, by: String }
}

#[test]
fn names_of_cases() {
    const CODE: &str = "enum Kind { Add, Remove, Move }
enum Move { Stay, Go(n: int) }
type Change = { kind: Kind, by: int }
type Inside = { change: Change, on: boolean }
type World = { all: Change[], kinds: Kind[], sum: int }
declare function next(k: Kind): Kind { return k }
function turn(k: Kind): Kind uses Engine { return next(k) }
function apply(sum: int, c: Change): int { return match (c.kind) { Kind.Add => sum + c.by, Kind.Remove => sum - c.by, _ => c.by } }
function total(all: Change[]): int { let sum = 0; for (const c of all) sum = apply(sum, c); return sum }
function both(c: Change): Inside { return { change: c, on: true } }
function go(n: int): Move { return n > 0 ? Move.Go(n) : Move.Stay }
function start(): World { return { all: [{ kind: Kind.Remove, by: 2 }], kinds: [Kind.Move, Kind.Add], sum: 0 } }
";
    let why = |e: Option<String>| e.unwrap();
    let next = |k: Kind| match k { Kind::Add => Kind::Remove, Kind::Remove => Kind::Move, Kind::Move => Kind::Add };
    let engine = || {
        let mut e = Engine::default();
        e.give("next", next);
        e
    };
    let load = |from: &str, to: &str| {
        assert!(CODE.contains(from), "{from}");
        Script::load_with(folder("cases", &CODE.replace(from, to)), engine())
    };
    let s = load("", "").unwrap();
    let turn = s.quick::<Kind, Kind>("turn").unwrap();
    for k in [Kind::Add, Kind::Remove, Kind::Move] {
        assert_eq!(turn.call(k).unwrap(), next(k));
    }
    let change = |kind, by| Change { kind, by };
    let all = [change(Kind::Add, 5), change(Kind::Remove, 2), change(Kind::Add, 1)];
    assert_eq!(s.quick::<&[Change], i64>("total").unwrap().call(&all).unwrap(), 4);
    let both = s.quick::<Change, Inside>("both").unwrap().call(all[1]).unwrap();
    assert!(both.change == all[1] && both.on);
    let mut w = s.call("start", []).unwrap();
    assert_eq!(w.read::<Change>("all", "").unwrap(), [change(Kind::Remove, 2)]);
    assert_eq!(w.read::<Kind>("kinds", "").unwrap(), [Kind::Move, Kind::Add]);
    w.write("all", "", all.to_vec()).unwrap();
    w.write("all", "kind", vec![Kind::Move, Kind::Add, Kind::Remove]).unwrap();
    assert_eq!(w.read::<Change>("all", "").unwrap(), [change(Kind::Move, 5), change(Kind::Add, 2), change(Kind::Remove, 1)]);
    // Without names in Rust, only the number would count. That has to be asked for.
    const ASK: &str = "that is an enum where Rust has no names for the cases. Use `koob::cases!` there, or `koob::UncheckedCase` for the number alone";
    assert_eq!(why(w.read::<bool>("kinds", "").err()), format!("Kind has a value {ASK}"));
    assert_eq!(why(w.read::<(bool, i64)>("all", "").err()), format!("Change has `kind` {ASK}"));
    assert_eq!(why(w.write("all", "kind", vec![true; 3]).err()), format!("Kind has a value {ASK}"));
    assert_eq!(why(s.quick::<bool, UncheckedCase>("turn").err()), format!("`turn` takes a value {ASK}"));
    assert_eq!(why(s.quick::<UncheckedCase, bool>("turn").err()), format!("`turn` returns a value {ASK}"));
    let mut e = Engine::default();
    e.give("next", |k: bool| k);
    assert!(why(Script::load_with(folder("cases", CODE), e).err()).ends_with(&format!("`next` takes a value {ASK}")));
    assert_eq!(why(s.quick::<Change, ((UncheckedCase, i64), UncheckedCase)>("both").err()), "`both` returns `on` that is no enum where Rust has an `UncheckedCase`");
    // An enum whose cases hold something starts with the case.
    assert_eq!(s.quick::<i64, (Move, i64)>("go").unwrap().call(3).unwrap(), (Move::Go, 3));
    assert_eq!(why(s.quick::<i64, (Moved, i64)>("go").err()), "`go` returns a value with the case `Stay` where Rust has `Go`");
    assert_eq!(w.read::<UncheckedCase>("all", "kind").unwrap(), [UncheckedCase(2), UncheckedCase(0), UncheckedCase(1)]);
    assert_eq!(s.quick::<i64, (UncheckedCase, i64)>("go").unwrap().call(3).unwrap(), (UncheckedCase(1), 3));

    // Two cases change places. That is all the same to a number.
    let swapped = load("{ Add, Remove, Move }", "{ Remove, Add, Move }");
    assert!(why(swapped.err()).ends_with("`next` takes a value with the case `Remove` where Rust has `Add`"));
    let without = |from: &str, to: &str| Script::load(folder("cases", &CODE.replace(from, to))).unwrap();
    let s = without("{ Add, Remove, Move }", "{ Remove, Add, Move }");
    let mut w = s.call("start", []).unwrap();
    const OTHER: &str = "with the case `Remove` where Rust has `Add`";
    assert_eq!(why(s.quick::<Kind, Kind>("turn").err()), format!("`turn` takes a value {OTHER}"));
    assert_eq!(why(s.quick::<(i64, Change), i64>("apply").err()), format!("`apply` takes `kind` {OTHER}"));
    assert_eq!(why(s.quick::<&[Change], i64>("total").err()), format!("`total` takes a list: Change has `kind` {OTHER}"));
    assert_eq!(why(s.quick::<(UncheckedCase, i64), Inside>("both").err()), format!("`both` returns `change.kind` {OTHER}"));
    assert_eq!(why(w.read::<Change>("all", "").err()), format!("Change has `kind` {OTHER}"));
    assert_eq!(why(w.read::<Kind>("kinds", "").err()), format!("Kind has a value {OTHER}"));
    assert_eq!(why(w.write("all", "", all.to_vec()).err()), format!("Change has `kind` {OTHER}"));
    assert_eq!(why(w.write("all", "kind", vec![Kind::Add]).err()), format!("Kind has a value {OTHER}"));

    // One more, one less, and no enum at all.
    let s = without("Move }\nenum", "Move, Swap }\nenum");
    assert_eq!(why(s.quick::<Change, Inside>("both").err()), "`both` takes `kind` with the case `Swap`, which Rust doesn't have");
    let s = without("", "");
    assert_eq!(why(s.quick::<Two, Two>("turn").err()), "`turn` takes a value with the case `Move`, which Rust doesn't have");
    let s = Script::load(folder("cases", "enum Kind { Add, Remove }\nfunction f(k: Kind, b: boolean): Kind { return k }")).unwrap();
    assert_eq!(why(s.quick::<(Kind, bool), Two>("f").err()), "`f` takes a value without the case `Move`, which Rust has");
    assert_eq!(why(s.quick::<(Two, Two), Two>("f").err()), "`f` takes a value without the case `Add`, which Rust has");
    assert_eq!(s.quick::<(Two, bool), Two>("f").unwrap().call((Two::Remove, true)).unwrap(), Two::Remove);

    // Where the types differ, the field has a name too.
    let s = without("", "");
    let w = s.call("start", []).unwrap();
    assert_eq!(why(w.read::<Less>("all", "").err()), "Change has `by`, which Rust doesn't have");
    assert_eq!(why(w.read::<More>("all", "").err()), "Change has no `to`, which Rust has");
    assert_eq!(why(w.read::<Text>("all", "").err()), "Change has `by` as Int where Rust has Text");
    assert_eq!(why(s.quick::<Less, Inside>("both").err()), "`both` takes `by`, which Rust doesn't have");
    assert_eq!(why(w.read::<(UncheckedCase, String)>("all", "").err()), "Change is [Byte, Int], not [Byte, Text]");
    std::fs::remove_dir_all(folder("cases", "")).unwrap();
}

#[test]
fn quick_with_two_grids() {
    let code = "type Row = { a: int, b: int, c: int, d: int, e: int, f: int, g: int, h: int }
type Grid = { a: Row, b: Row, c: Row, d: Row, e: Row, f: Row, g: Row, h: Row }
function swap(ref a: Grid, ref b: Grid) { let tmp = a; a = b; b = tmp }
";
    let dir = folder("two-grids", code);
    let s = Script::load(&dir).unwrap();
    type Pair = ([i64; 64], [i64; 64]);
    let swap = s.quick::<Pair, Pair>("swap").unwrap();
    assert_eq!(swap.call(([1; 64], [2; 64])).unwrap(), ([2; 64], [1; 64]));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn raw_case_after_sixty_four_fields() {
    let fields = (0..64).map(|i| format!("f{i}: int")).collect::<Vec<_>>().join(", ");
    let dir = folder("wide-case", &format!("
        enum Side {{ Left, Right }}
        type Row = {{ {fields}, side: Side }}
        function empty(): Row[] {{ return [] }}
    "));
    let script = Script::load(&dir).unwrap();
    let mut rows = script.call("empty", []).unwrap();
    type Row = ([i64; 64], UncheckedCase);
    let items: Vec<Row> = vec![([7; 64], UncheckedCase(1)), ([9; 64], UncheckedCase(0))];
    rows.write("", "", items.clone()).unwrap();
    assert_eq!(rows.read::<Row>("", "").unwrap(), items);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn declarations_from_rust() {
    let mut types = koob::Declarations::default();
    types.add::<Inside>().unwrap();
    types.add::<Change>().unwrap();
    types.add::<Unit>().unwrap();
    assert_eq!(types.source(), "enum Kind { Add, Remove, Move }
type Change = { kind: Kind, by: int }
type Inside = { change: Change, on: boolean }
type At = { x: number, y: number }
type Unit = { at: At, type: int, name: string }
");
    let code = format!("{}function echo(v: Inside): Inside {{ return v }}", types.source());
    let dir = folder("generated", &code);
    let s = Script::load(&dir).unwrap();
    let input = Inside { change: Change { kind: Kind::Remove, by: 7 }, on: true };
    let out = s.quick::<Inside, Inside>("echo").unwrap().call(input).unwrap();
    assert!(out.on && out.change.kind == Kind::Remove && out.change.by == 7);
    std::fs::remove_dir_all(dir).unwrap();

    mod other {
        koob::fields! { pub struct At { z: i64 } }
    }
    assert!(types.add::<other::At>().unwrap_err().contains("At"));
    assert!(types.add::<[f32; 3]>().is_err());
    assert!(types.add::<UncheckedCase>().is_err());
}

#[test]
fn batch_numeric_rules() {
    let code = "type At = { x: number, y: number }
function turn(p: At): At { return { x: p.y, y: -p.x } }
function divide(a: int, b: int): int { return Math.trunc(a / b) }
function flag(x: boolean): boolean { return !x }
function walk(n: int): int { let total = 0; for (let i = 0; i < n; i++) total += i; return total }
";
    let dir = folder("batch", code);
    let mut s = Script::load(&dir).unwrap();
    let batch = s.batch::<[i64; 2], i64>("divide").unwrap();
    let mut out = [0; 3];
    batch.call(&[], &mut []).unwrap();
    assert!(batch.call(&[[1, 2]], &mut out).is_err());
    let why = batch.call(&[[9, 3], [1, 0], [7, 2]], &mut out).unwrap_err();
    assert!(why.contains("item 1") && why.contains(":3:"), "{why}");
    assert_eq!((out[0], out[2]), (3, 0));
    batch.call(&[[9, 3], [5, -2], [7, 2]], &mut out).unwrap();
    assert_eq!(out, [3, -2, 3]);
    let turn = s.batch::<At, At>("turn").unwrap();
    let mut points = [At { x: 0., y: 0. }; 2];
    turn.call(&[At { x: 1., y: 2. }, At { x: -4., y: 5. }], &mut points).unwrap();
    assert_eq!(points, [At { x: 2., y: -1. }, At { x: 5., y: 4. }]);
    assert!(s.batch::<[f32; 2], At>("turn").is_err());
    assert!(s.batch::<bool, bool>("flag").is_err());
    assert!(s.batch::<At, i64>("turn").is_err());
    s.limit = 20;
    let walk = s.batch::<i64, i64>("walk").unwrap();
    walk.call(&[9; 100], &mut [0; 100]).unwrap();
    assert!(walk.call(&[9, 100], &mut [0; 2]).unwrap_err().contains("item 1"));
    std::fs::remove_dir_all(dir).unwrap();
}
