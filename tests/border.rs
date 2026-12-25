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
