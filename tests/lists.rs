//! Checks the lists that Rust gives to a function.
use koob::{Script, UncheckedCase, Value, NAME};

koob::fields! {
    #[derive(Clone, PartialEq, Debug)]
    struct Item { x: i64, y: i64, side: i64, alive: bool, gone: bool }
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct At { x: f32, y: f32 }
    struct Swapped { y: i64, x: i64, side: i64, alive: bool, gone: bool }
}

const CODE: &str = "type Item = { x: int, y: int, side: int, alive: boolean, gone: boolean }
type At = { x: number, y: number }
enum Mood { Calm, Angry, Gone }
type State = { all: Item[], ages: Record<string, int>, names: string[], moods: Mood[] }
type Wide = { a: Item, b: Item, c: Item, d: Item, e: Item, f: Item, g: Item, h: Item, i: Item, j: Item, k: Item, l: Item }
function pick(items: Item[], me: Item, had: int): int {
  let best = had
  let near = 1000000
  for (let i = 0; i < items.length; i += 1) {
    const it = items[i]
    const far = (it.x - me.x) * (it.x - me.x) + (it.y - me.y) * (it.y - me.y)
    if (it.alive && !it.gone && it.side !== me.side && far < near) {
      near = far
      best = i
    }
  }
  return best
}
function all(n: int): int[] { return [n, n] }
function some(n: int): Item[] { return [{ x: n, y: 2, side: 3, alive: true, gone: false }] }
function start(): State { return { all: [], ages: { ann: 3 }, names: [\"a\"], moods: [Mood.Gone, Mood.Calm] } }
function joined(names: string[], end: string): string {
  let s = \"\"
  for (const n of names) { s = s + n }
  return s + end
}
function middle(a: At[], b: At[]): At {
  let x = 0.0
  let y = 0.0
  for (const p of a) { x += p.x }
  for (const p of b) { y += p.y }
  return { x: x, y: y }
}
function longer(xs: int[]): int {
  let own = xs
  own.push(4)
  own[0] = 100
  return own[0] + own[own.length - 1]
}
function at(xs: int[], i: int): int { return xs[i] }
function last(w: Wide[]): int { return w[w.length - 1].l.side }
function ages(a: Record<string, int>): int { return a.length }
function deep(xs: int[][]): int { return xs.length }
";

fn load(name: &str, code: &str) -> Script {
    let d = std::env::temp_dir().join(format!("lists-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join(format!("rules.{NAME}")), code).unwrap();
    let s = Script::load(&d).unwrap();
    std::fs::remove_dir_all(d).unwrap();
    s
}
fn item(n: i64) -> Item {
    Item { x: n * 7 % 31, y: n * 5 % 17, side: n % 2, alive: n % 3 != 0, gone: n % 5 == 0 }
}
/// The same as in the code.
fn pick(items: &[Item], me: &Item, had: i64) -> i64 {
    let far = |i: &Item| (i.x - me.x).pow(2) + (i.y - me.y).pow(2);
    let fits = items.iter().enumerate().filter(|(_, i)| i.alive && !i.gone && i.side != me.side);
    fits.min_by_key(|(_, i)| far(i)).map_or(had, |(k, _)| k as i64)
}

/// One test, because `Script::live` counts what every script in the program has.
#[test]
fn lists() {
    borrowed();
    push_range();
    nested_lists();
    empty_update();
    right_lists();
    wrong_lists();
}

fn push_range() {
    let s = load("range", "function range(start: int, end: int): int[] {
        let xs = [7]
        for (let i = start; i < end; i++) xs.push(i)
        return xs
    }");
    let range = s.quick::<(i64, i64), Vec<i64>>("range").unwrap();
    assert_eq!(range.call((i64::MAX, i64::MIN)).unwrap(), [7]);
    assert_eq!(range.call((i64::MIN, i64::MIN + 2)).unwrap(), [7, i64::MIN, i64::MIN + 1]);
    assert_eq!(range.call((-1, 2)).unwrap(), [7, -1, 0, 1]);
}

fn nested_lists() {
    let mut s = load("nested", "type Tree = { value: int, kids: Tree[] }
        function tree(n: int, twice: boolean, leaf: int): Tree {
            let t: Tree = { value: leaf, kids: [] }
            for (let i = 0; i < n; i++) {
                t = { value: i, kids: twice ? [t, t] : [t] }
            }
            return t
        }
        function same(a: Tree, b: Tree): boolean { return a == b }
        function digest(a: Tree): int { return hash(a) }");
    // The original depth-first order, including both visits to each shared child.
    assert_eq!(s.call("tree", [2.into(), true.into(), 7.into()]).unwrap().hash(), 6049206558750535472);
    for (n, twice) in [(200_000i64, false), (40, true)] {
        let make = |x: i64| s.call("tree", [n.into(), twice.into(), x.into()]).unwrap();
        let (a, b, c) = (make(7), make(7), make(8));
        assert!(a == b && a != c);
        assert!(s.call("same", [a.clone(), b]).unwrap().bool());
        assert!(!s.call("same", [a.clone(), c]).unwrap().bool());
        if twice {
            let before = Script::live();
            s.limit = 1000;
            assert!(s.call("digest", [a.clone()]).unwrap_err().contains("took too long"));
            assert_eq!(Script::live(), before);
            s.limit = 100_000_000;
        } else {
            assert_eq!(s.call("digest", [a.clone()]).unwrap().int(), a.hash());
        }
    }
}

fn empty_update() {
    let s = load("update", "function start(): int[] { return [1, 2, 3] }
        function update(ref xs: int[], n: int, after: boolean) {
            for (let i = 0; i < n; i++) xs[i] += 1
            if (after) xs[0] = 9
        }");
    let xs = s.call("start", []).unwrap();
    let before = Script::live();
    let update = |n: i64, after: bool| s.call("update", [xs.clone(), n.into(), after.into()]).unwrap();
    let unchanged = update(0, false);
    assert_eq!(Script::live(), before);
    assert_eq!(update(0, true).read::<i64>("", "").unwrap(), [9, 2, 3]);
    assert_eq!(update(2, false).read::<i64>("", "").unwrap(), [2, 3, 3]);
    assert_eq!(unchanged.read::<i64>("", "").unwrap(), [1, 2, 3]);
}

fn right_lists() {
    for code in [CODE.to_string(), format!("const FLOAT_BITS = 32\n{CODE}")] {
        let s = load("all", &code);
        let before = Script::live();
        {
            let quick = s.quick::<(&[Item], Item, i64), i64>("pick").unwrap();
            let mut w = s.call("start", []).unwrap();
            for n in 0..100 {
                // This one goes away before the next call, so no lifetime can be fixed.
                let items: Vec<Item> = (0..n % 23).map(|i| item(i * n + 1)).collect();
                let me = item(n);
                let right = pick(&items, &me, -1);
                assert_eq!(quick.call((&items, me.clone(), -1)).unwrap(), right);
                w.write("all", "", items.clone()).unwrap();
                assert_eq!(w.read::<Item>("all", "").unwrap(), items);
                let mine = s.call("some", [n.into()]).unwrap().read::<Item>("", "").unwrap();
                assert_eq!(mine, [Item { x: n, y: 2, side: 3, alive: true, gone: false }]);
            }
            let joined = s.quick::<(&[String], String), String>("joined").unwrap();
            assert_eq!(joined.call((&["a".into(), "żó".into(), "".into()], "!".into())).unwrap(), "ażó!");
            assert_eq!(joined.call((&[], "!".into())).unwrap(), "!");
            let ats = [At { x: 1.5, y: 2. }, At { x: 3., y: 4. }];
            assert_eq!(s.quick::<(&[At], &[At]), At>("middle").unwrap().call((&ats, &ats[1..])).unwrap(), At { x: 4.5, y: 4. });
            assert_eq!(s.quick::<(&[[f64; 2]], &[(f32, f64)]), [f64; 2]>("middle").unwrap().call((&[[1., 2.]], &[(3., 4.)])).unwrap(), [1., 4.]);

            // The code can change what it got, and Rust's own stays as it is.
            let mine = vec![1i64, 2, 3];
            for _ in 0..3 {
                assert_eq!(s.quick::<&[i64], i64>("longer").unwrap().call(&mine).unwrap(), 104);
            }
            assert_eq!(mine, [1, 2, 3]);

            let wide: Vec<[(i64, [i64; 2], bool, bool); 12]> = (0..3).map(|k| std::array::from_fn(|i| (1, [2, k * 100 + i as i64], true, false))).collect();
            assert_eq!(s.quick::<&[[(i64, [i64; 2], bool, bool); 12]], i64>("last").unwrap().call(&wide).unwrap(), 211);

            // A call that fails leaves nothing behind.
            let mut at = s.quick::<(&[i64], i64), i64>("at").unwrap();
            assert_eq!(at.call((&mine, 2)).unwrap(), 3);
            assert!(at.call((&mine, 3)).is_err());
            at = s.quick("at").unwrap();
            assert_eq!(at.call((&mine, 0)).unwrap(), 1);
        }
        assert_eq!(Script::live(), before);
    }
}

fn wrong_lists() {
    let s = load("wrong", CODE);
    let why = |e: Option<String>| e.unwrap();
    assert_eq!(why(s.quick::<(&[Swapped], Item, i64), i64>("pick").err()), "`pick` takes a list: Item has `x` where Rust has `y`");
    assert_eq!(why(s.quick::<&[f64], i64>("longer").err()), "`longer` takes a list: int is [Int], not [Float]");
    assert_eq!(why(s.quick::<&[i64], i64>("deep").err()), "`deep` takes a list: int[] is [List], not [Int]");
    // Keys and values could have different lengths.
    assert_eq!(why(s.quick::<(&[String], &[i64]), i64>("ages").err()), "`ages` takes a map, not a list");
    assert!(s.quick::<i64, i64>("longer").is_err() && s.quick::<&[i64], i64>("some").is_err());

    // An empty path is the value itself.
    let mut l = s.call("all", [3.into()]).unwrap();
    assert_eq!((l.read::<i64>("", "").unwrap(), l.len_at("").unwrap()), (vec![3, 3], 2));
    let old = l.clone();
    l.write("", "", vec![7i64, 8, 9]).unwrap();
    l.arrange("", &[Some(2), None, Some(0)]).unwrap();
    assert_eq!((l.read::<i64>("", "").unwrap(), old.read::<i64>("", "").unwrap()), (vec![9, 0, 7], vec![3, 3]));
    assert_eq!(why(l.read::<f64>("", "").err()), "int is [Int], not [Float]");

    let mut w = s.call("start", []).unwrap();
    assert_eq!(why(w.read::<i64>("", "").err()), "this is State, not a list");
    assert_eq!(why(w.read::<i64>("ages", "").err()), "`ages` is Record<string, int>, not a list");
    assert_eq!(why(w.write("names", "", vec![1i64]).err()), "string is [Text], not [Int]");
    assert_eq!(w.read::<String>("names", "").unwrap(), ["a"]);
    // An enum's case is a byte as well, but not every byte is a `bool`.
    assert!(why(w.read::<bool>("moods", "").err()).starts_with("Mood has a value that is an enum where Rust has no names for the cases."));
    assert_eq!(w.read::<UncheckedCase>("moods", "").unwrap(), [UncheckedCase(2), UncheckedCase(0)]);
}

fn borrowed() {
    let code = "type Pair = { x: number, y: number }
type State = { pairs: Pair[], deep: int[][], flags: boolean[] }
function start(): State { return { pairs: [{ x: 1, y: 2 }], deep: [[3, 4]], flags: [true] } }
function change(ref w: State) { w.deep[0][0]++ }
function at(xs: int[], i: int): int { return xs[i] }
function keep(xs: int[]): int[] { return xs }
function empty(): int[] { return [] }
";
    let before = Script::live();
    let s = load("borrow", code);
    let mut w = s.call("start", []).unwrap();
    let old = w.clone();
    let prior = old.slice::<i64>("deep.0").unwrap();
    assert_eq!(w.slice::<i64>("deep.0").unwrap().as_ptr(), prior.as_ptr());
    w.slice_mut::<i64>("deep.0").unwrap()[0] = 7;
    assert_eq!(prior, [3, 4]);
    assert_eq!(w.get("deep.0.0").unwrap().int(), 7);
    assert!(w.slice::<At>("pairs").is_err()); // wrong precision
    assert!(w.slice::<bool>("flags").is_err());
    assert!(w.slice_mut::<i64>("deep.1").is_err());
    assert!(w.slice::<i64>("deep").is_err());
    assert_eq!(w.slice::<[f64; 2]>("pairs").unwrap(), [[1., 2.]]);
    let mut empty = s.call("empty", []).unwrap();
    assert!(empty.slice_mut::<i64>("").unwrap().is_empty());
    let mut resident = s.list(&[5_i64, 6]).unwrap();
    let ptr = resident.as_slice().as_ptr();
    resident.as_mut_slice().unwrap()[0] = 8;
    assert_eq!(ptr, resident.as_slice().as_ptr());
    let snapshot = resident.value().clone();
    resident.as_mut_slice().unwrap()[1] = 9;
    assert_eq!(snapshot.slice::<i64>("").unwrap(), [8, 6]);
    assert_eq!(resident.as_slice(), [8, 9]);
    assert_eq!(s.quick::<(&Value, i64), i64>("at").unwrap().call((resident.value(), 1)).unwrap(), 9);
    assert!(s.list::<i64>(&[]).unwrap().as_mut_slice().unwrap().is_empty());
    assert!(s.list::<bool>(&[false]).is_err());
    assert!(s.list::<At>(&[At { x: 1., y: 2. }]).is_err());
    assert!(w.clone().into_list::<i64>().is_err());
    let typed = w.get("pairs").unwrap().into_list::<[f64; 2]>().unwrap();
    assert_eq!(typed.as_slice(), [[1., 2.]]);
    drop((resident, snapshot, typed));
    let change = s.quick::<&Value, Value>("change").unwrap();
    let changed = change.call(&w).unwrap();
    assert_eq!(changed.get("deep.0.0").unwrap().int(), 8);
    assert_eq!(w.get("deep.0.0").unwrap().int(), 7);
    let list = w.get("deep.0").unwrap();
    let at = s.quick::<(&Value, i64), i64>("at").unwrap();
    let keep = s.quick::<&Value, Value>("keep").unwrap();
    let mut alias = keep.call(&list).unwrap();
    let held = list.slice::<i64>("").unwrap();
    assert_eq!(held.as_ptr(), alias.slice::<i64>("").unwrap().as_ptr());
    alias.slice_mut::<i64>("").unwrap()[0] = 12;
    assert!(at.call((&list, 9)).unwrap_err().contains("there is no item"));
    assert_eq!(at.call((&list, 0)).unwrap(), 7);
    assert_eq!(held, [7, 4]);
    assert_eq!(alias.slice::<i64>("").unwrap(), [12, 4]);
    assert!(at.call((&w, 0)).is_err());
    let other = load("borrow-other", code);
    assert!(other.quick::<&Value, Value>("change").unwrap().call(&w).is_err());
    assert_eq!(prior, [3, 4]);
    drop((w, old, empty, changed, alias, list));
    assert_eq!(Script::live(), before);
}

/// Live code reads a field where its value is first needed, but never after a write that could change it.
/// Only `w` holds the list, so each write goes to the very place that was read before.
#[test]
fn a_field_read_before_a_write_keeps_its_old_value() {
    let s = load("read-before-write", "type Spot = { a: int, b: int }
        type Board = { us: Spot[], n: int }
        function board(): Board { return { us: [{ a: 1, b: 7 }, { a: 2, b: 8 }], n: 5 } }
        function store(ref w: Board, i: int, n: int): int {
            const u = w.us[i]
            w.us[n].b = 50
            if (u.a == n) return -1
            return u.b
        }
        function add(ref w: Board, n: int) { w.us[n].b += w.n }
        function called(ref w: Board, i: int, n: int): int {
            const u = w.us[i]
            add(w, n)
            if (u.a == n) return -1
            return u.b
        }
        function looped(ref w: Board, stop: int): int {
            let sum = 0
            for (let i = 0; i < w.us.length; i++) {
                const u = w.us[i]
                w.us[i].b = 100
                if (u.a == stop) break
                sum += u.b
            }
            return sum
        }
        function test_store(i: int, n: int): int { let w = board(); const x = store(w, i, n); return x * 1000 + w.us[n].b }
        function test_called(i: int, n: int): int { let w = board(); const x = called(w, i, n); return x * 1000 + w.us[n].b }
        function test_looped(stop: int, n: int): int { let w = board(); const x = looped(w, stop); return x * 1000 + w.us[n].b }");
    let wrong: Vec<_> = [
        // The old value, and after it what the write left.
        ("store", 0, 0, 7050), ("store", 1, 1, 8050), ("store", 0, 1, -1000 + 50),
        ("called", 0, 0, 7012), ("called", 1, 1, 8013), ("called", 0, 1, -1000 + 13),
        ("looped", 9, 1, 15100), ("looped", 2, 1, 7100),
    ].into_iter().filter_map(|(f, a, b, want)| {
        let got = s.call(&format!("test_{f}"), [a.into(), b.into()]).unwrap().int();
        (got != want).then(|| format!("{f}({a}, {b}) gave {got}, not {want}"))
    }).collect();
    assert!(wrong.is_empty(), "{wrong:?}");
}
