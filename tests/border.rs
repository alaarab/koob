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
