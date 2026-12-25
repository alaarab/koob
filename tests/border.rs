//! Regression tests for values crossing between Rust and live code.
use koob::{Script, Value, NAME};
use std::path::PathBuf;

struct Rules(PathBuf);
impl Rules {
    fn new(name: &str, source: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("rules-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let rules = Self(dir);
        rules.write(source);
        rules
    }
    fn write(&self, source: &str) {
        std::fs::write(self.0.join(format!("main.{NAME}")), source).unwrap();
    }
    fn load(&self) -> Script {
        Script::load(&self.0).unwrap()
    }
}
impl Drop for Rules {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn map_views_are_read_only_even_when_their_names_are_keys() {
    let rules = Rules::new("views", r#"
        function numbers(): Record<string, int> { return { "keys": 6, "values": 7 } }
        function lists(): Record<string, int[]> { return { "values": [1, 2] } }
    "#);
    let s = rules.load();
    let mut m = s.call("numbers", []).unwrap();
    assert!(m.set("values", vec![1i64]).is_err());
    assert!(m.set("keys", vec!["x"]).is_err());
    assert_eq!(m.read::<i64>("values", "").unwrap(), [6, 7]);
    let mut lists = s.call("lists", []).unwrap();
    assert!(lists.arrange("values", &[]).is_err());
    assert!(lists.write("values", "", vec![3i64]).is_err());
    assert!(lists.set("values.0", Value::List(vec![])).is_err());
    assert_eq!(lists.read::<i64>("values.0", "").unwrap(), [1, 2]);
}

#[test]
fn recursive_children_are_values_and_ordinary_lists_stay_lists() {
    let source = r#"
        enum Expr { Neg(Expr), Num(int), Sum(Expr[]) }
        type Root = { expr: Expr }
        function neg(): Expr { return Expr.Neg(Expr.Num(7)) }
        function terms(): Expr { return Expr.Sum([neg()]) }
        function roots(): Root[] { return [] }
        function eval(e: Expr): int {
            return match (e) { Neg(x) => -eval(x), Num(n) => n, Sum(xs) => xs.sum(x => eval(x)) }
        }
    "#;
    let rules = Rules::new("children", source);
    let mut s = rules.load();
    let mut expr = s.call("neg", []).unwrap();
    let snapshot = expr.clone();
    assert!(expr.arrange("0", &[]).is_err());
    assert!(expr.set("0", Value::List(vec![])).is_err());
    assert!(expr.write("0", "", vec![1i64]).is_err());
    expr.set("0.0", 8).unwrap();
    assert_eq!(s.call("eval", [snapshot]).unwrap().int(), -7);
    assert_eq!(s.call("eval", [expr.clone()]).unwrap().int(), -8);
    let neg = |x| Value::Case("Neg".into(), vec![x]);
    assert_eq!(s.call("eval", [neg(expr.clone())]).unwrap().int(), 8);
    assert!(s.call("eval", [neg(Value::List(vec![]))]).is_err());
    let mut sum = s.call("terms", []).unwrap();
    sum.arrange("0", &[]).unwrap();
    assert_eq!(s.call("eval", [sum]).unwrap().int(), 0);
    assert!(s.make("Root").is_err());
    assert!(s.call("roots", []).unwrap().arrange("", &[None]).is_err());

    rules.write("enum Expr { Neg(Expr, Expr), Num(int) }");
    assert!(s.reload().unwrap());
    assert!(s.adopt(&expr).is_err());
}

#[test]
fn changing_an_enum_to_a_struct_preserves_the_new_defaults() {
    let rules = Rules::new("kinds", r#"
        enum Item { First, Second }
        type World = { item: Item, more: Item[] }
        function start(): World { return { item: Item.Second, more: [Item.First] } }
    "#);
    let mut s = rules.load();
    let old = s.call("start", []).unwrap();
    rules.write(r#"
        type Item = { score: int, label: string }
        type World = { item: Item, more: Item[] }
        function start(): World { return { item: { score: 42, label: "new" }, more: [] } }
    "#);
    assert!(s.reload().unwrap());
    assert_eq!(s.adopt(&old).unwrap().get("item.score").unwrap().int(), 0);
    let base = s.call("start", []).unwrap();
    assert_eq!(s.adopt_into(&old, Some(base.clone())).unwrap(), base);
    assert!(s.adopt(&old.get("more").unwrap()).is_err());
}

#[test]
fn restricted_load_checks_all_rules_on_every_reload() {
    let rules = Rules::new("effects", "function f(): int { return 1 }");
    let mut s = Script::load_restricted(&rules.0).unwrap();
    assert!(s.signature("Math.random").is_none());
    for (effect, code) in [
        ("Files", "function unused<T>(x: T): T uses Files { return x }"),
        ("Clock", "function wait() uses Clock { sleep(1) }"),
        ("Console", "function input(): string uses Console { return readInput() }"),
    ] {
        rules.write(code);
        assert!(Script::load_restricted(&rules.0).err().unwrap().contains(effect));
        assert!(s.reload().unwrap_err().contains(effect));
        assert_eq!(s.call("f", []).unwrap().int(), 1);
    }
    rules.write("import { n } from \"./other\"\nfunction f(): int { return n() }");
    std::fs::write(rules.0.join(format!("other.{NAME}")), r#"
        export function n(): int { return 2 }
        function unused() uses Files { writeFile("x", "") }
    "#).unwrap();
    assert!(s.reload().unwrap_err().contains("Files"));
    assert_eq!(rules.load().call("f", []).unwrap().int(), 2);
}

#[test]
fn read_shared_slots_while_a_copy_changes() {
    let rules = Rules::new("reads", "function rows(): int[][] { return [[1, 2]] }");
    let mut rows = rules.load().call("rows", []).unwrap();
    let snapshot = rows.clone();
    let read = |shared: &Value| {
        assert_eq!(shared.get("0.0").unwrap().int(), 1);
        assert_eq!(shared.len_at("0").unwrap(), 2);
        assert_eq!(shared.read::<i64>("0", "").unwrap(), [1, 2]);
    };
    std::thread::scope(|scope| {
        scope.spawn(|| read(&snapshot));
        rows.write("0", "", vec![3i64]).unwrap();
        read(&snapshot);
    });
    assert_eq!(rows.read::<i64>("0", "").unwrap(), [3]);
}

#[test]
fn hashing_a_shared_tree_respects_work_limits() {
    let rules = Rules::new("hash", r#"
        type Tree = { kids: Tree[] }
        function tree(depth: int): Tree {
            let t: Tree = { kids: [] }
            for (let i = 0; i < depth; i++) t = { kids: [t, t] }
            return t
        }
        function digest(t: Tree): int { return hash(t) }
    "#);
    let mut s = rules.load();
    s.limit = 1000;
    let small = s.call("tree", [4.into()]).unwrap();
    let large = s.call("tree", [14.into()]).unwrap();
    assert_eq!(small.try_hash(1000), Some(small.hash()));
    assert_eq!(large.try_hash(1000), None);
    assert!(s.call("digest", [large]).unwrap_err().contains("took too long"));
    assert_eq!(s.call("digest", [small.clone()]).unwrap().int(), small.hash());
    let tree = rules.load().adopt(&s.call("tree", [40.into()]).unwrap()).unwrap();
    assert_eq!(tree.try_hash(1000), None);
}

#[test]
fn only_the_linkers_entry_point_is_callable() {
    let rules = Rules::new("entries", r#"
        import { other } from "./z"
        import { more } from "./y"
        function update(): int { return other() + more() }
    "#);
    std::fs::write(rules.0.join(format!("z.{NAME}")), r#"
        function update(): int { return 3 }
        function privateHelper(): int { return 1 }
        export function other(): int { return update() + privateHelper() }
    "#).unwrap();
    std::fs::write(rules.0.join(format!("y.{NAME}")), r#"
        function privateHelper(): int { return 2 }
        export function more(): int { return privateHelper() }
    "#).unwrap();
    let s = rules.load();
    assert_eq!(s.call("update", []).unwrap().int(), 6);
    assert_eq!(s.quick::<(), i64>("update").unwrap().call(()).unwrap(), 6);
    assert!(s.signature("privateHelper").is_none());
    assert!(s.call("privateHelper", []).is_err());
}

#[test]
fn quick_checks_each_state_after_a_slice() {
    let rules = Rules::new("slices", r#"
        type World = { n: int }
        function start(): World { return { n: 7 } }
        function add(xs: int[], w: World, ys: int[], v: World): World {
            return { n: xs[0] + w.n + ys[0] + v.n }
        }
    "#);
    let s = rules.load();
    let add = s.quick::<(&[i64], Value, &[i64], Value), Value>("add").unwrap();
    let world = s.call("start", []).unwrap();
    let other = rules.load().call("start", []).unwrap();
    assert!(add.call((&[1], world.clone(), &[2], other)).is_err());
    let total = add.call((&[1], world.clone(), &[2], world)).unwrap();
    assert_eq!(total.get("n").unwrap().int(), 17);
}

#[test]
fn retry_after_missing_import_or_rejected_candidate() {
    let rules = Rules::new("retry", "function f(): int { return 1 }");
    let mut s = Script::load(rules.0.join(format!("main.{NAME}"))).unwrap();
    s.limit = 1000;
    rules.write("import { n } from \"./missing\"\nfunction f(): int { return n() }");
    assert!(s.reload().is_err());
    std::fs::write(rules.0.join(format!("missing.{NAME}")), "export function n(): int { return 2 }").unwrap();
    assert!(s.reload().unwrap());
    assert_eq!(s.call("f", []).unwrap().int(), 2);

    rules.write("function f(): int { return 3 }");
    let rejected = s.reload_with(|next| {
        assert_eq!(next.limit, 1000);
        assert_eq!(next.call("f", []).unwrap().int(), 3);
        Err::<(), _>("rejected".into())
    });
    assert_eq!(rejected.unwrap_err(), "rejected");
    assert_eq!(s.call("f", []).unwrap().int(), 2);
    assert!(s.reload().unwrap());
    assert_eq!(s.call("f", []).unwrap().int(), 3);
    assert!(!s.reload().unwrap());
}

#[test]
fn quick_and_ordinary_calls_round_the_same_arguments() {
    let rules = Rules::new("precision", r#"
        const FLOAT_BITS = 32
        function identity(n: number): number { return n }
        function last(i: int, n: number): number { return n }
    "#);
    let s = rules.load();
    let n = 16_777_217.0;
    let expected = s.call("identity", [n.into()]).unwrap().float();
    assert_eq!(expected, 16_777_216.0);
    assert_eq!(s.quick::<f64, f64>("identity").unwrap().call(n).unwrap(), expected);
    assert_eq!(s.quick::<(i64, f64), f64>("last").unwrap().call((1, n)).unwrap(), expected);
}
