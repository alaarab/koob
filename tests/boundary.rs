//! Generate the same call with the slice, whole value and scalar in different positions.
use koob::{Script, Value, NAME};

const RULES: &str = r#"
type Point = { x: int }
enum Link { End, Next(Link) }
type State = { point: Point, link: Link, data: Record<string, int[]> }
function start(): State {
  return { point: { x: 0 }, link: Link.Next(Link.End), data: { "keys": [1], "values": [2] } }
}
"#;
const CHANGE: &str = r#"{
  const last = xs.at(i)
  const old = state.data["values"] ?? state.data["absent"]
  state.data["values"] = [...old, last]
  return "" + { ...state.point, x: last }
}
"#;

#[test]
fn mixed_arguments() -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("mixed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(format!("rules.{NAME}"));
    let xs = ("xs: int[]", "int[]");
    let state = ("ref state: State", "State");
    let index = ("i: int", "int");
    let input: &[i64] = &[5, 9];
    let orders = [[xs, state, index], [index, xs, state], [state, index, xs]];
    let mut code = RULES.to_string();
    for (k, order) in orders.iter().enumerate() {
        let params = order.iter().map(|p| p.0).collect::<Vec<_>>().join(", ");
        code += &format!("function change{k}({params}): string {CHANGE}");
    }
    std::fs::write(&file, &code).unwrap();
    let mut s = Script::load(&dir)?;
    let mut before = s.call("start", [])?;
    before.set("data.values", vec![7_i64])?;
    before.set("data.keys", vec![3_i64])?;
    std::fs::write(&file, code + "\n// another version\n").unwrap();
    assert!(s.reload()?);
    let current = s.adopt(&before)?;
    let check = |k: usize, call: &dyn Fn(Value) -> Result<(String, Value), String>| -> Result<(), String> {
        let (params, result) = s.signature(&format!("change{k}")).unwrap();
        assert_eq!(params, orders[k].map(|p| p.1));
        assert_eq!(result, "string, State");
        assert!(call(before.clone()).is_err());
        let (label, after) = call(current.clone())?;
        assert_eq!(label, "{ x: 9 }");
        assert_eq!(after.read::<i64>("data.values.0", "")?, [3]);
        assert_eq!(after.read::<i64>("data.values.1", "")?, [7, 9]);
        assert_eq!(current.read::<i64>("data.values.1", "")?, [7]);
        assert_eq!(after.get("link")?, current.get("link")?);
        Ok(())
    };
    let a = s.quick::<(&[i64], Value, i64), (String, Value)>("change0")?;
    check(0, &|v| a.call((input, v, -1)))?;
    let b = s.quick::<(i64, &[i64], Value), (String, Value)>("change1")?;
    check(1, &|v| b.call((-1, input, v)))?;
    let c = s.quick::<(Value, i64, &[i64]), (String, Value)>("change2")?;
    check(2, &|v| c.call((v, -1, input)))?;
    std::fs::remove_dir_all(dir).unwrap();
    Ok(())
}
