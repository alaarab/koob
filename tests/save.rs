//! Values as bytes: they come back as they were, also in code that has changed, and bytes that make no sense are an error.
use koob::{Script, Value, NAME};

const CODE: &str = r#"
type Point = { x: number, y: number }
type Empty = {}
enum Mood { Calm, Angry, Sad }
enum Item { Nothing, Coin(int), Named(string, Point), Pack(Item[]) }
type Tree = { n: int, kids: Tree[] }
enum Sum { Num(int), Neg(Sum), Add(Sum, Sum) }
type World = {
  step: int, on: boolean, at: Point, name: string, mood: Mood, item: Item, tree: Tree, none: Empty, nones: Empty[],
  ints: int[], floats: number[], flags: boolean[], names: string[], items: Item[], deep: int[][][],
  seen: Record<string, Point>, moods: Record<Mood, string>, counts: Record<int, int[]>,
  sum: Sum, sums: Sum[], named: Record<string, Sum>
}
function big(): int { return 9223372036854775807 }
function start(n: int): World {
  let kids: Tree[] = []
  for (let i = 0; i < n; i++) kids.push({ n: i, kids: [{ n: -i, kids: [] }] })
  let w: World = {
    step: n, on: n % 2 == 1, at: { x: 0.1 * n, y: -0.0 }, name: `world ${n} é`, mood: Mood.Angry, item: Item.Named(`a ${n}`, { x: 1, y: 2 }),
    tree: { n: -5, kids }, none: {}, nones: [{}, {}, {}],
    ints: [0, -1, 63, 64, -64, -65, big(), -big() - 1, n], floats: [1 / 3, 0.0 / 0.0, 1.0 / 0.0, -1.0 / 0.0, 5e-324, n], flags: [true, false, true],
    names: ["", "x", "two\nlines", "one\0zero"], items: [Item.Nothing, Item.Coin(n), Item.Pack([Item.Pack([]), Item.Coin(3), Item.Named("in", { x: n, y: 0 })])],
    deep: [[], [[]], [[1], [2, 3]]], seen: {}, moods: {}, counts: {},
    sum: Sum.Add(Sum.Neg(Sum.Num(n)), Sum.Num(2)), sums: [Sum.Num(1), Sum.Neg(Sum.Neg(Sum.Num(n)))], named: {}
  }
  w.seen["b"] = { x: 1, y: n }; w.seen[""] = { x: 2, y: 2 }; w.seen["ab"] = { x: 3, y: 3 }
  w.moods[Mood.Sad] = "sad"; w.moods[Mood.Calm] = "calm"
  w.named["s"] = Sum.Add(Sum.Num(n), Sum.Num(1))
  w.counts[-7] = [1, 2]; w.counts[300] = []; w.counts[5] = [n]
  return w
}
function value(s: Sum): int { return match (s) { Num(n) => n % 1000, Neg(x) => -value(x), Add(x, y) => value(x) + value(y) } }
function values(w: World): int { let n = value(w.sum) + value(w.named["s"] ?? Sum.Num(0)); for (const s of w.sums) n += value(s); return n }
function sum(n: int): Sum { return Sum.Neg(Sum.Num(n)) }
function next(ref w: World) {
  if (w.step < 20) w.sum = Sum.Add(w.sum, Sum.Neg(Sum.Num(w.step)))
  w.step++
  w.ints.push(w.step * 1000003)
  w.names[1] += "y"
  w.seen["k" + w.step % 5] = { x: w.step, y: w.at.x }
  w.at.x = w.at.x * 1.01 + 0.3
  w.items[1] = match (w.items[1]) { Coin(c) => if (c > 3) { Item.Nothing } else { Item.Coin(c + 1) }, Named(s, p) => Item.Nothing, Pack(l) => Item.Nothing, Nothing => Item.Named("n", w.at) }
  w.moods[Mood.Angry] = "now"
  w.tree.kids[0].kids.push(w.tree.kids[0])
  if (w.tree.kids[0].kids.length > 3) w.tree.kids[0].kids = []
}
function finds(w: World): string { return (w.moods[Mood.Sad] ?? "none") + (w.moods[Mood.Calm] ?? "none") + (w.seen["ab"] ?? { x: -1, y: 0 }).x + (w.counts[300] ?? [1]).length }
function chain(n: int): Tree { let t: Tree = { n: 0, kids: [] }; for (let i = 1; i < n; i++) t = { n: i, kids: [t] }; return t }
function list(n: int): int[] { return [n, n + 1] }
function flags(): boolean[] { return [false, true] }
function point(): Point { return { x: 1, y: 2 } }
function pair(): Record<string, string> { let m: Record<string, string> = {}; m["a"] = "one"; m["b"] = "two"; return m }
function map(n: int): Record<string, int> { let m: Record<string, int> = {}; m["a"] = n; return m }
"#;

/// A script with this code. It stays until the end, because what it has in memory would go with it, and then nobody could count that.
fn rules(name: &str, code: &str) -> &'static Script {
    let dir = std::env::temp_dir().join(format!("save-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("rules.{NAME}")), code).unwrap();
    let s = Script::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    std::fs::remove_dir_all(&dir).unwrap();
    Box::leak(Box::new(s))
}
fn start(s: &Script, n: i64) -> Value {
    s.call("start", [n.into()]).unwrap()
}
fn text(v: &Value) -> String {
    format!("{v:?} {}", v.hash())
}
/// Bytes with a right sum at the end, so that what is wrong inside gets looked at.
fn signed(bytes: &[u8]) -> Vec<u8> {
    let sum = bytes.iter().fold(0xcbf29ce484222325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    [bytes, &sum.to_le_bytes()].concat()
}
/// The bytes without their sum.
fn made_of(v: &Value) -> Vec<u8> {
    let mut b = v.save().unwrap();
    b.truncate(b.len() - 8);
    b
}
struct Random(u64);
impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) % n as u64) as usize
    }
}

// All in one test, because what is in memory gets counted.
#[test]
fn save() {
    losses();
    private_names();
    same();
    changed();
    limits();
    damaged();
    malformed();
    expansion();
    compact();
    defaults();
    removed_key();
    recursive_defaults();
    messages();
    nesting();
    assert_eq!(Script::live(), 0, "something is left in memory");
}

fn same() {
    let (a, b) = (rules("a", CODE), rules("b", CODE));
    for n in 1..8 {
        let mut w = start(a, n);
        for step in 0..12 {
            let bytes = w.save().unwrap();
            // The same script, and another one with the same code, as on another computer.
            let (here, there) = (a.restore(&bytes).unwrap(), b.restore(&bytes).unwrap());
            assert_eq!((text(&here), text(&there)), (text(&w), text(&w)), "{n} {step}");
            assert!(here.save().unwrap() == bytes && there.save().unwrap() == bytes);
            assert_eq!(b.call("finds", [there.clone()]).unwrap().text(), a.call("finds", [w.clone()]).unwrap().text());
            assert_eq!(b.call("values", [there.clone()]).unwrap().int(), a.call("values", [w.clone()]).unwrap().int());
            // The same in the place of another value, whose texts, lists and maps all go.
            let place = a.call("next", [start(a, n + 1)]).unwrap();
            assert_eq!(text(&a.restore_into(&bytes, Some(place)).unwrap()), text(&w));
            // The game goes on in the same way in all three, and what was restored is a copy of its own.
            let had = text(&here);
            let next = a.call("next", [here.clone()]).unwrap();
            assert_eq!(text(&here), had);
            assert_eq!(text(&b.call("next", [there]).unwrap()), text(&next));
            w = a.call("next", [w]).unwrap();
            assert_eq!(text(&w), text(&next));
        }
    }
    // Every bit of a number stays.
    let w = start(a, 3);
    let bits = |v: &Value| v.read::<f64>("floats", "").unwrap().iter().chain(&v.read::<f64>("at", "y").unwrap_or_default()).map(|x| x.to_bits()).collect::<Vec<_>>();
    let back = b.restore(&w.save().unwrap()).unwrap();
    assert_eq!(bits(&back), bits(&w));
    assert_eq!(back.get("at.y").unwrap().float().to_bits(), (-0.0f64).to_bits());
    // Lists, maps and enums can also be saved alone, and plain values not.
    for name in ["list", "map", "chain"] {
        let x = a.call(name, [4.into()]).unwrap();
        assert_eq!(text(&b.restore(&x.save().unwrap()).unwrap()), text(&x));
    }
    let item = w.get("item").unwrap();
    assert_eq!(text(&b.restore(&item.save().unwrap()).unwrap()), text(&item));
    assert!(Value::Int(3).save().unwrap_err().contains("only a list, a map, a struct or an enum"));
}

/// Later code has other fields, cases in another order, and types that changed.
fn changed() {
    let a = rules("old", CODE);
    let new = CODE
        .replace("enum Mood { Calm, Angry, Sad }", "enum Mood { Happy, Sad, Angry, Calm }")
        .replace("enum Item { Nothing, Coin(int), Named(string, Point), Pack(Item[]) }", "enum Item { Pack(Item[]), Nothing, Named(string, Point) }")
        .replace("type Point = { x: number, y: number }", "type Point = { z: number, y: number, x: number }")
        .replace("step: int, on: boolean,", "more: int, others: string[], step: int, on: int,");
    let new = new[..new.find("function start").unwrap()].to_string() + r#"
function base(): World { return { more: 7, others: ["new"], step: 1, on: 2, at: { x: 0, y: 0, z: 9 }, name: "", mood: Mood.Happy, item: Item.Nothing, tree: { n: 0, kids: [] },
  none: {}, nones: [], ints: [5], floats: [], flags: [], names: [], items: [], deep: [], seen: {}, moods: {}, counts: {}, sum: Sum.Num(0), sums: [], named: {} } }
function finds(w: World): string { return (w.moods[Mood.Sad] ?? "none") + (w.moods[Mood.Calm] ?? "none") + (w.moods[Mood.Happy] ?? "none") + (w.seen["ab"] ?? { x: -1, y: 0, z: 0 }).x }
"#;
    let b = rules("new", &new);
    let w = start(a, 3);
    let bytes = w.save().unwrap();
    let (got, changes) = b.restore_report(&bytes, None).unwrap();
    assert_eq!(b.restore(&bytes).unwrap_err(), changes.join("\n"));
    assert_eq!(changes.len(), 3);
    for path in ["World.on", "World.items[1].Item.Coin", "World.items[2].Item.Pack[0][1].Item.Coin"] {
        assert!(changes.iter().any(|m| m.contains(path)), "{changes:?}");
    }
    let show = |v: &Value, path: &str| format!("{:?}", v.get(path).unwrap());
    for path in ["step", "name", "mood", "item.0", "item.1.x", "item.1.y", "tree", "ints", "floats", "flags", "names", "deep", "counts", "nones", "at.x", "at.y", "seen.b.y", "items.2.0.0", "sum", "sums", "named"] {
        // The order of the cases and fields is another one, and a `Coin` is gone.
        let old = if path == "items.2.0.0" { "Pack([])".into() } else { show(&w, path) };
        assert_eq!(show(&got, path), old, "{path}");
    }
    assert_eq!((show(&got, "more"), show(&got, "others"), show(&got, "on"), show(&got, "at.z")), ("0".into(), "[]".into(), "0".into(), "0.0".into()));
    // What a case that is gone becomes is the first one.
    assert_eq!((show(&got, "items.1"), show(&got, "items.2.0.1")), ("Pack([])".into(), "Pack([])".into()));
    // The code finds keys by their order, which is another one now.
    assert_eq!(b.call("finds", [got.clone()]).unwrap().text(), "sadcalmnone3");
    assert_eq!(text(&b.restore(&got.save().unwrap()).unwrap()), text(&got));
    // It is what `adopt` does, but for the map whose cases moved, which `adopt` leaves empty.
    let adopted = b.adopt(&w).unwrap();
    for path in ["at", "item", "items", "tree", "seen", "counts", "on", "more"] {
        assert_eq!(show(&got, path), show(&adopted, path), "{path}");
    }
    // New fields start as in another value.
    let base = b.call("base", []).unwrap();
    assert_eq!(b.restore_into(&bytes, Some(base.clone())).unwrap_err(), changes.join("\n"));
    let (based, report) = b.restore_report(&bytes, Some(base)).unwrap();
    assert_eq!(changes, report);
    assert_eq!((show(&based, "more"), show(&based, "others"), show(&based, "on"), show(&based, "at.z"), show(&based, "ints")), ("7".into(), "[\"new\"]".into(), "2".into(), "9.0".into(), show(&w, "ints")));
    assert!(b.restore_into(&bytes, Some(3.into())).is_err());
    // A key whose case is gone leaves the map, with its value.
    let fewer = rules("fewer", &new.replace("enum Mood { Happy, Sad, Angry, Calm }", "enum Mood { Happy, Calm }").replace("w.moods[Mood.Sad]", "w.moods[Mood.Happy]"));
    let (got, changes) = fewer.restore_report(&bytes, None).unwrap();
    assert_eq!(fewer.restore(&bytes).unwrap_err(), changes.join("\n"));
    assert!(changes.iter().any(|m| m.contains("World.moods.keys[1].Mood.Sad")), "{changes:?}");
    assert_eq!((got.len_at("moods.keys").unwrap(), got.get("moods.Calm").unwrap().text(), show(&got, "mood")), (1, "calm".into(), "Happy".into()));
    // Without the type there is nothing to restore.
    let other = rules("other", "function f(): int { return 1 }\n");
    let world = format!("./rules.{NAME}::World");
    assert_eq!(other.restore(&bytes).unwrap_err(), format!("the code has no `{world}` at the root (old {world}, new <missing>). Name a matching type with restore_mapped"));
    // A case that needs one more of its own enum can't come from nothing, and a list in its place is another type.
    let more = rules("more", "enum Sum { Num(int), Neg(Sum, Sum) }\nfunction f(s: Sum) {}\n");
    let lists = rules("lists", "enum Sum { Num(int), Neg(Sum[]) }\nfunction f(s: Sum) {}\n");
    let sum = a.call("sum", [7.into()]).unwrap().save().unwrap();
    assert!(more.restore(&sum).unwrap_err().contains("holds its own enum"));
    let (got, changes) = lists.restore_report(&sum, None).unwrap();
    assert_eq!(format!("{got:?}"), "Neg([])");
    assert_eq!(changes.len(), 1);
    assert!(changes[0].contains("Sum.Neg[0]") && changes[0].contains("Sum[]"), "{changes:?}");
    assert_eq!(lists.restore(&sum).unwrap_err(), changes[0]);
    // Floats of 32 bits.
    let single = rules("single", &format!("const FLOAT_BITS = 32\n{}", CODE.replace("5e-324", "1e-40")));
    let w = start(single, 3);
    let bytes = w.save().unwrap();
    assert_eq!(text(&single.restore(&bytes).unwrap()), text(&w));
    assert_eq!(a.restore(&bytes).unwrap().get("at.x").unwrap().float(), w.get("at.x").unwrap().float());
    assert_eq!(single.restore(&start(a, 3).save().unwrap()).unwrap().get("at.x").unwrap().float(), (0.1f64 * 3.0) as f32 as f64);
}

fn limits() {
    let a = rules("limits", CODE);
    let chain = |n: i64| a.call("chain", [n.into()]).unwrap();
    // Each of them is in a list in a struct.
    let most = (1..600).rev().find(|&n| chain(n).save().is_ok()).unwrap();
    assert!(most > 150, "{most}");
    assert_eq!(text(&a.restore(&chain(most).save().unwrap()).unwrap()), text(&chain(most)));
    assert!(chain(most + 1).save().unwrap_err().contains("inside of each other"));
}

fn damaged() {
    let a = rules("damaged", CODE);
    let w = start(a, 2);
    let bytes = w.save().unwrap();
    let inside = &bytes[..bytes.len() - 8];
    assert_eq!(signed(inside), bytes);
    // What an accident does is always seen.
    for n in 0..bytes.len() {
        assert!(a.restore(&bytes[..n]).is_err());
        let mut b = bytes.clone();
        b[n] ^= 1 << (n % 8);
        assert!(a.restore(&b).is_err(), "{n}");
    }
    assert_eq!(a.restore(b"").unwrap_err(), "these bytes are no saved value");
    let mut b = inside.to_vec();
    assert_eq!(&b[..6], b"state\x02");
    b[5] = 1;
    assert!(a.restore(&signed(&b)).unwrap_err().contains("another format"));
    assert_eq!(a.restore_report(&signed(&b), None).unwrap_err(),
        "this value was saved in another format (version 1, expected 2). No values were restored");
    assert_eq!(w.save().unwrap(), bytes);
    // And on purpose, with the right sum: an error, or a value that works.
    let mut r = Random(std::env::var("SAVE_SEED").map_or(1, |s| s.parse().unwrap()));
    let (mut fine, mut wrong) = (0, 0);
    for _ in 0..20000 {
        let mut b = inside.to_vec();
        for _ in 0..1 + r.below(3) {
            let (i, j) = (6 + r.below(b.len() - 6), 6 + r.below(b.len() - 6));
            match r.below(6) {
                0 => b[i] = r.below(256) as u8,
                1 => b[i] ^= 1 << r.below(8),
                2 => drop(b.drain(i.min(j)..i.max(j).min(i.min(j) + 9))),
                3 => (0..1 + r.below(9)).for_each(|_| b.insert(i, [0, 255, 127, 128, 1][r.below(5)])),
                4 => b[i] = b[j],
                _ => {
                    let part = b[i.min(j)..i.max(j).min(i.min(j) + 40)].to_vec();
                    b.splice(i..i, part);
                }
            }
        }
        match a.restore_report(&signed(&b), None) {
            Ok((v, report)) => {
                let strict = a.restore(&signed(&b));
                if report.is_empty() {
                    assert_eq!(text(&strict.unwrap()), text(&v));
                } else {
                    assert_eq!(strict.unwrap_err(), report.join("\n"));
                }
                fine += 1;
                assert_eq!(text(&a.restore(&v.save().unwrap()).unwrap()), text(&v));
                if v.clone().object().type_name() == "World" && v.len_at("names").unwrap() > 1 && v.len_at("items").unwrap() > 1 && v.len_at("tree.kids").unwrap() > 0 {
                    let v = a.restore_report(&signed(&b), None).unwrap().0;
                    a.call("next", [v.clone()]).unwrap();
                    a.call("finds", [v.clone()]).unwrap();
                    a.call("values", [v]).unwrap();
                }
            }
            Err(e) => {
                wrong += 1;
                assert!(e.starts_with("this saved value is damaged") || e.starts_with("the code has no"), "{e}");
            }
        }
    }
    assert!(fine > 1000 && wrong > 1000, "{fine} {wrong}");
    // Each of these is wrong in one place, and right without it.
    let made = |name: &str| a.call(name, []).unwrap().save().unwrap();
    for (bytes, from, to) in [
        // A boolean that is 2, two fields with the same name, two keys that are the same, and a byte too many.
        (made("flags"), &b"\x02\x00\x01"[..], &b"\x02\x00\x02"[..]),
        (made("point"), b"\x01y", b"\x01x"),
        (made("pair"), b"\x01b", b"\x01a"),
        (made("flags"), b"\x02\x00\x01", b"\x02\x00\x01\x00"),
    ] {
        let inside = &bytes[..bytes.len() - 8];
        let at = inside.windows(from.len()).rposition(|w| w == from).unwrap();
        let bad = [&inside[..at], to, &inside[at + from.len()..]].concat();
        assert!(a.restore(&bytes).is_ok());
        assert_eq!(a.restore(&signed(&bad)).unwrap_err(), "this saved value is damaged", "{to:?}");
    }
    // Where an enum holds itself, there is always one value: not none, and not two.
    let bytes = made_of(&a.call("sum", [7.into()]).unwrap());
    let head = bytes.len() - 4;
    assert_eq!(bytes[head..], [1, 1, 0, 14]);
    for bad in [&[1, 0][..], &[1, 2, 0, 14, 0, 14]] {
        assert!(a.restore(&signed(&[&bytes[..head], bad].concat())).unwrap_err().contains("holds its own enum"), "{bad:?}");
    }
    // Lengths that nothing could hold, types that contain themselves, and ones that double each time.
    let head = |types: &[u8]| [&b"state\x02\0"[..], types].concat();
    let long = [255, 255, 255, 255, 255, 255, 255, 255, 127];
    for bad in [
        head(&[&[1, 2, 0][..], &long].concat()),
        head(&long),
        head(&[1, 2, 4]),
        // Tree { kids: Tree }
        head(&[&[1, 0][..], &identity("Tree"), b"\x01\x04kids\x04\0\0\0"].concat()),
        head(&[1, 2, 4, 1, 1, 1, 1, 1]),
    ] {
        assert!(a.restore_report(&signed(&bad), None).is_err());
    }
    let mut double = vec![60, 0];
    double.extend(identity("Tree"));
    double.extend([2, 1, b'a', 5, 1, b'b', 5]);
    for k in 1..60 {
        double.push(0);
        double.extend(identity(&format!("S{k}")));
        double.extend([2, 1, b'a', 5 + k, 1, b'b', 5 + k]);
    }
    *double.last_mut().unwrap() = 0;
    double.extend(vec![0; 500]);
    assert_eq!(a.restore_report(&signed(&head(&double)), None).unwrap_err(), "this saved value is damaged");
}

fn identity(name: &str) -> Vec<u8> {
    let name = format!("./rules.{NAME}::{name}");
    assert!(name.len() < 128);
    [&[name.len() as u8][..], name.as_bytes()].concat()
}

fn malformed() {
    let s = rules("malformed", "enum E { A, B }\nfunction f(e: E, xs: string[]) {}");
    let e = identity("E");
    let make = |data: &[u8]| signed(&[&b"state\x02\0"[..], data].concat());
    let one = |rest: &[u8]| [&[1, 1][..], &e, rest].concat();
    assert!(s.restore(&make(&one(b"\x02\x01A\0\x01B\0\0"))).is_ok());
    for (why, data) in [
        ("invalid UTF-8", vec![1, 2, 3, 1, 1, 255]),
        ("overlong length", vec![1, 2, 3, 128, 0]),
        ("duplicate case", one(b"\x02\x01A\0\x01A\0\0")),
        ("invalid box flag", one(b"\x01\x01A\x01\0\x02\0\0")),
        ("box without list", one(b"\x01\x01A\x01\0\x01\0\0")),
        ("duplicate type", [&[2, 1][..], &e, b"\x01\x01A\0\x01", &e, b"\x01\x01B\0\0"].concat()),
    ] {
        assert_eq!(s.restore_report(&make(&data), None).unwrap_err(), "this saved value is damaged", "{why}");
    }
}

// A short save of empty rows can name a very wide type in today's code.
fn expansion() {
    let fields = (0..64).map(|i| format!("x{i}: int")).collect::<Vec<_>>().join(", ");
    let s = rules("wide", &format!("type Row = {{ {fields} }}\nfunction f(rows: Row[]) {{}}"));
    let mut bytes = b"state\x02\0\x02\x02\x05\0".to_vec();
    bytes.extend(identity("Row"));
    bytes.push(0);
    bytes.push(1);
    bytes.push(0);
    assert_eq!(s.restore(&signed(&bytes)).unwrap().get("0.x63").unwrap().int(), 0);
    bytes.truncate(bytes.len() - 2);
    bytes.extend([0x90, 0x4e]); // 10,000
    bytes.resize(bytes.len() + 10_000, 0);
    assert!(s.restore(&signed(&bytes)).is_err());
}

// A new field in an existing case starts with the game's initial value too.
fn defaults() {
    let old = rules("before", "type P = { n: int }\nenum E { A(P), B }\nfunction f(): E { return E.A({ n: 7 }) }");
    let new = rules("after", "type P = { n: int, label: string }\nenum E { B, A(P) }\nfunction f(): E { return E.A({ n: 0, label: \"new\" }) }");
    let bytes = old.call("f", []).unwrap().save().unwrap();
    let base = new.call("f", []).unwrap();
    let got = new.restore_into(&bytes, Some(base.clone())).unwrap();
    assert_eq!(got.get("0.n").unwrap().int(), 7);
    assert_eq!(base.get("0.n").unwrap().int(), 0);
    assert_eq!(got.get("0.label").unwrap().text(), "new");
}


// A field that went away still needs to be read. Type numbers and values can
// be nested independently, even if none of them is a type of today's code.
fn nesting() {
    let s = rules("depth", "type W = {}\nfunction f(w: W) {}");
    let number = |b: &mut Vec<u8>, n: usize| {
        if n < 128 { b.push(n as u8); } else { b.extend([128 | n as u8, (n >> 7) as u8]); }
    };
    let mut b = b"state\x02\0".to_vec();
    number(&mut b, 600);
    for i in 0..600 {
        b.push(0);
        let name = if i == 0 { "W".to_owned() } else { format!("S{i}") };
        b.extend(identity(&name));
        b.extend([1, 1, b'x']);
        number(&mut b, if i == 599 { 0 } else { 5 + i });
    }
    b.push(0);
    assert_eq!(s.restore_report(&signed(&b), None).unwrap_err(), "this saved value is damaged");
    // A value with hundreds of nested maps.
    let mut b = b"state\x02\0\x02\0".to_vec();
    b.extend(identity("W"));
    b.extend(b"\x01\x01x\x05\x03\0\x05");
    for _ in 0..600 { b.extend([1, 0]); }
    b.push(0);
    assert_eq!(s.restore_report(&signed(&b), None).unwrap_err(), "this saved value is damaged");
}

// The names identify what was lost. A new name alone cannot tell us what it replaced.
fn messages() {
    let a = rules("earlier", "enum E { A, B }\ntype W = { hp: int, old: string, kind: E }\nfunction f(): W { return { hp: 3, old: \"x\", kind: E.B } }");
    let b = rules("later", "enum E { A, C }\ntype W = { health: int, kind: E }\nfunction f(w: W) {}");
    let bytes = a.call("f", []).unwrap().save().unwrap();
    assert!(a.restore_report(&bytes, None).unwrap().1.is_empty());
    let (back, messages) = b.restore_report(&bytes, None).unwrap();
    assert_eq!(back.get("health").unwrap().int(), 0);
    assert_eq!(messages.len(), 3);
    for name in ["W.hp", "W.old", "E.B"] {
        assert!(messages.iter().any(|m| m.contains(name) && m.contains("removed or renamed")), "{messages:?}");
    }
}

// The no-payload case takes one byte on disk even when another case needs
// many slots. A successful save must be readable in the same code.
fn compact() {
    let fields = (0..48).map(|i| format!("x{i}: int")).collect::<Vec<_>>().join(", ");
    let s = rules("compact", &format!("type Row = {{ {fields} }}\nenum E {{ A, B(Row) }}\nfunction f(): E[] {{ let xs: E[] = []; for (let i = 0; i < 4000; i++) xs.push(E.A); return xs }}"));
    let xs = s.call("f", []).unwrap();
    let bytes = xs.save().unwrap();
    assert_eq!(s.restore(&bytes).unwrap(), xs);
}

fn recursive_defaults() {
    let old = rules("old-child", "enum E { A(int), Next(E) }
function f(): E { return E.Next(E.A(7)) }");
    let new = rules("new-child", "enum E { A(int, int), Next(E) }
function f(): E { return E.Next(E.A(0, 42)) }");
    let value = old.call("f", []).unwrap();
    let fresh = new.call("f", []).unwrap();
    let adopted = new.adopt_into(&value, Some(fresh.clone())).unwrap();
    assert_eq!(adopted.get("0.1").unwrap().int(), 42);
    let restored = new.restore_into(&value.save().unwrap(), Some(fresh)).unwrap();
    assert_eq!(restored.get("0.1").unwrap().int(), 42);
}

fn removed_key() {
    let old = rules("old-key", r#"
        enum Key { Gone, Keep }
        enum Entry { Empty, Num(int) }
        function f(): Record<Key, Entry> {
            let m: Record<Key, Entry> = {}
            m[Key.Gone] = Entry.Empty
            m[Key.Keep] = Entry.Num(7)
            return m
        }
    "#);
    let new = rules("new-key", r#"
        enum Key { Keep }
        enum Entry { Next(Entry), Num(int) }
        function f(): Record<Key, Entry> {
            let m: Record<Key, Entry> = {}
            m[Key.Keep] = Entry.Num(7)
            return m
        }
    "#);
    let bytes = old.call("f", []).unwrap().save().unwrap();
    let (back, changes) = new.restore_report(&bytes, None).unwrap();
    assert_eq!(back, new.call("f", []).unwrap());
    assert_eq!(changes.len(), 1);
    assert!(changes[0].contains("keys[0].Key.Gone"), "{changes:?}");
    assert_eq!(new.restore(&bytes).unwrap_err(), changes[0]);
}

// Adding a private namesake in another module must not change a saved item.
fn private_names() {
    let dir = std::env::temp_dir().join(format!("private-names-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("main.{NAME}")), r#"
        import { other } from "./other"
        type Item = { id: int }
        type World = { item: Item }
        function start(): World { return { item: { id: 42 } } }
        function tick(ref w: World) { w.item.id += other() }
    "#).unwrap();
    let load = |extra: &str| {
        std::fs::write(dir.join(format!("other.{NAME}")), format!("{extra}\nexport function other(): int {{ return 1 }}")).unwrap();
        Box::leak(Box::new(Script::load(&dir).unwrap()))
    };
    let a = load("");
    let bytes = a.call("tick", [a.call("start", []).unwrap()]).unwrap().save().unwrap();
    let b = load("type Item = { id: int }\nfunction make(): Item { return { id: 9 } }");
    let c = load("");
    std::fs::remove_dir_all(dir).unwrap();
    let id = |value: &Value| value.get("item.id").unwrap().int();
    let same = a.restore(&bytes).unwrap();
    let added = b.restore(&bytes).unwrap();
    let removed = c.restore(&added.save().unwrap()).unwrap();
    assert_eq!([id(&same), id(&added), id(&removed)], [43, 43, 43]);
    assert_eq!(bytes, added.save().unwrap());
}

fn losses() {
    let old = rules("old-arg", r#"
        enum Kind { Empty, Full(string), Unused }
        type W = { values: Kind[] }
        function f(): W { return { values: [Kind.Empty, Kind.Full("saved")] } }
        function g(): W { return { values: [Kind.Empty] } }
        function many(n: int): W {
            let values: Kind[] = []
            for (let i = 0; i < n; i++) values.push(Kind.Full("lost"))
            return { values }
        }
    "#);
    let new = rules("new-arg", "enum Kind { Empty, Full(int) }\ntype W = { values: Kind[] }\nfunction f(w: W) {}");
    let bytes = old.call("f", []).unwrap().save().unwrap();
    let err = new.restore(&bytes).unwrap_err();
    assert!(err.contains("W.values[1].Kind.Full") && err.contains("string") && err.contains("int"), "{err}");
    let (back, messages) = new.restore_report(&bytes, None).unwrap();
    assert_eq!(messages, [err]);
    assert_eq!(back.get("values.1.0").unwrap().int(), 0);
    // No occurrence of a changed or removed case, so there is nothing to lose.
    let empty = old.call("g", []).unwrap().save().unwrap();
    assert!(new.restore_report(&empty, None).unwrap().1.is_empty());
    assert!(new.restore(&empty).is_ok());
    for n in [64i64, 65] {
        let bytes = old.call("many", [n.into()]).unwrap().save().unwrap();
        let (_, report) = new.restore_report(&bytes, None).unwrap();
        assert_eq!(report.len(), 64);
        assert!(report[63].contains("W.values[63].Kind.Full[0]"));
        assert_eq!(report[63].contains("further losses omitted"), n == 65);
    }
}
