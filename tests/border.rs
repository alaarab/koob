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
        function show(t: Tree): string { return `${t}` }
    "#);
    let mut s = rules.load();
    s.limit = 1000;
    let small = s.call("tree", [4.into()]).unwrap();
    let large = s.call("tree", [14.into()]).unwrap();
    assert_eq!(small.try_hash(1000), Some(small.hash()));
    assert_eq!(large.try_hash(1000), None);
    assert!(s.call("show", [large.clone()]).err().is_some_and(|e| e.contains("took too long")));
    assert!(s.call("show", [small.clone()]).unwrap().text().starts_with("{ kids: ["));
    assert!(s.call("digest", [large.clone()]).unwrap_err().contains("took too long"));
    assert_eq!(s.call("digest", [small.clone()]).unwrap().int(), small.hash());
    let tree = rules.load().adopt(&s.call("tree", [40.into()]).unwrap()).unwrap();
    assert_eq!(tree.try_hash(1000), None);
    s.limit = 1_000_000;
    assert!(s.call("show", [large]).unwrap().text().len() > 100_000);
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

/// Run the same edits on ordinary Rust values and on a script. Recheck older versions
/// after every step, including after failures and loading another layout.
#[test]
fn snapshot_sequences() {
    const CODE: &str = r#"
        import { initial } from "./other"
        enum Node { End(int), Next(Node) }
        type World = { node: Node, xs: int[], map: Record<string, int> }
        function start(): World {
            return { node: Node.Next(Node.End(initial())), xs: [0], map: { "keys": 1, "values": 2 } }
        }
        function step(events: int[], w: World): World { w.xs.push(events[0]); return w }
        function after(w: World, events: int[]): World { return step(events, w) }
    "#;
    let rules = Rules::new("sequence", CODE);
    std::fs::write(rules.0.join(format!("other.{NAME}")), r#"
        function step(): int { return 0 }
        export function initial(): int { return step() }
    "#).unwrap();
    let mut script = Script::load_restricted(&rules.0).unwrap();
    let mut world = script.call("start", []).unwrap();
    let (mut number, mut xs) = (0i64, vec![0i64]);
    let mut saved = (world.clone(), number, xs.clone());
    let mut seed = 12345u64;
    let mut counts = [0; 10];
    for i in 0..300 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let op = (seed >> 32) as usize % counts.len();
        let n = (seed as i32) as i64;
        counts[op] += 1;
        match op {
            0 => saved = (world.clone(), number, xs.clone()),
            1 => {
                world = script.adopt(&saved.0).unwrap();
                (number, xs) = (saved.1, saved.2.clone());
            }
            2 => {
                world.set("node.0.0", n).unwrap();
                number = n;
            }
            3 => {
                xs = vec![n, number];
                world.write("xs", "", xs.clone()).unwrap();
            }
            4 => {
                world.arrange("xs", &[Some(xs.len() - 1), None, Some(0)]).unwrap();
                xs = vec![*xs.last().unwrap(), 0, xs[0]];
            }
            5 => {
                let step = script.quick::<(&[i64], Value), Value>("step").unwrap();
                world = step.call((&[n], world)).unwrap();
                xs.push(n);
            }
            6 => {
                let after = script.quick::<(Value, &[i64]), Value>("after").unwrap();
                world = after.call((world, &[n])).unwrap();
                xs.push(n);
            }
            7 => assert!(script.call("step", [Value::List(vec![]), world.clone()]).is_err()),
            8 => {
                assert!(world.arrange("node.0", &[]).is_err());
                assert!(world.set("map.values", vec![n]).is_err());
            }
            _ => assert!(world.set("node.0.0", "wrong type").is_err()),
        }
        if i % 75 == 74 {
            rules.write(&CODE.replace("node: Node, xs: int[]", if i % 150 == 74 { "xs: int[], node: Node" } else { "node: Node, xs: int[]" }));
            world = script.reload_with(|next| next.adopt(&world)).unwrap().unwrap();
        }
        for (state, expected, items) in [(&world, number, &xs), (&saved.0, saved.1, &saved.2)] {
            assert_eq!(state.get("node.0.0").unwrap().int(), expected, "step {i}");
            assert_eq!(&state.read::<i64>("xs", "").unwrap(), items, "step {i}");
            assert_eq!(state.read::<i64>("map.values", "").unwrap(), [1, 2], "step {i}");
        }
    }
    assert!(counts.iter().all(|&count| count > 0), "{counts:?}");
}

#[test]
fn migrate_state_and_bind_the_next_tick_together() {
    let code = r#"
        type World = { n: int }
        function start(): World { return { n: 10 } }
        function step(w: World): World { w.n += 1; return w }
    "#;
    let rules = Rules::new("tick", code);
    let mut s = rules.load();
    let world = s.call("start", []).unwrap();
    let bind = |next: &Script| Ok((next.adopt(&world)?, next.quick::<Value, Value>("step")?));

    rules.write(&code.replace("function step(", "function renamed("));
    assert!(s.reload_with(bind).is_err());
    assert_eq!(s.call("step", [world.clone()]).unwrap().get("n").unwrap().int(), 11);
    // The same candidate can still be accepted with a different binding.
    let (state, tick) = s.reload_with(|next| {
        Ok((next.adopt(&world)?, next.quick::<Value, Value>("renamed")?))
    }).unwrap().unwrap();
    assert!(tick.call(world).is_err());
    assert_eq!(tick.call(state).unwrap().get("n").unwrap().int(), 11);
    assert!(s.signature("step").is_none());
}

/// Random rules in two files that call each other. `load_restricted` has to refuse exactly those in which anything uses an effect, used or
/// not, when they are loaded and when they change. The others have to do the same as with `load`.
#[test]
fn restricted_rules_at_random() {
    let number = |name: &str, usual: u64| std::env::var(name).map_or(usual, |s| s.parse().unwrap());
    let (seed, rounds) = (number("SEED", 1), number("ROUNDS", 150));
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut below = |n: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 20) % n
    };
    const EFFECTS: [(&str, &str); 4] =
        [("Console", "console.log(x)"), ("Clock", "sleep(0)"), ("Files", "fileExists(\"x\")"), ("Random", "Math.random()")];
    let rules = Rules::new("random", "function f0(x: int): int { return x }");
    let mut kept = Script::load_restricted(&rules.0).unwrap();
    let want = |s: &mut Script, x: i64| s.call("f0", [x.into()]).map(|v| v.int());
    let mut now = 5;
    let mut refused = 0;
    for round in 0..rounds {
        let (count, calm) = (2 + below(6), below(2) == 0);
        // The later ones are in the other file. Each can call those after it, and has the effects of all that it calls.
        let (split, mut uses, mut files) = (1 + below(count), vec![0u8; count as usize], [String::new(), String::new()]);
        for k in (0..count).rev() {
            let mut code = String::new();
            if !calm && below(5) == 0 {
                let e = below(4) as usize;
                uses[k as usize] |= 1 << e;
                code += &format!("  {}\n", EFFECTS[e].1);
            }
            let mut value = format!("(x * {} + {k}) % 1000", 1 + below(9));
            if k + 1 < count && below(4) > 0 {
                let other = k + 1 + below(count - k - 1);
                uses[k as usize] |= uses[other as usize];
                value = if below(3) == 0 { format!("[x, {k}].map(y => f{other}(y))[0] + {k}") } else { format!("f{other}({value})") };
            }
            let names: Vec<_> = (0..4).filter(|e| uses[k as usize] >> e & 1 == 1).map(|e| EFFECTS[e].0).collect();
            let uses = if names.is_empty() { String::new() } else { format!(" uses {}", names.join(", ")) };
            let more = if k > 0 && below(4) == 0 { ", more: int = 0" } else { "" };
            let head = format!("function f{k}(x: int{more}): int{uses}");
            let export = if k >= split { "export " } else { "" };
            files[(k >= split) as usize] += &format!("{export}{head} {{\n{code}  return {value}\n}}\n");
        }
        // Nothing calls this one.
        let spare = !calm && below(4) == 0;
        if spare {
            files[(split < count && below(2) == 0) as usize] += "function spare<T>(x: T): T uses Files { writeFile(\"x\", \"\"); return x }\n";
        }
        let names: Vec<_> = (split..count).filter(|k| *k == split || files[0].contains(&format!("f{k}("))).map(|k| format!("f{k}")).collect();
        let import = if names.is_empty() { String::new() } else { format!("import {{ {} }} from \"./other\"\n", names.join(", ")) };
        let source = import + &files[0];
        std::fs::write(rules.0.join(format!("other.{NAME}")), &files[1]).unwrap();
        rules.write(&source);
        let effects = spare || uses.iter().any(|&u| u != 0);
        let what = format!("seed {seed}, round {round}:\n{source}\n// other\n{}", files[1]);
        let mut open = Script::load(&rules.0).unwrap_or_else(|e| panic!("{e}\n{what}"));
        let (fresh, again) = (Script::load_restricted(&rules.0), kept.reload());
        assert_eq!(fresh.is_err(), effects, "{what}");
        assert_eq!(again.is_err(), effects, "{what}");
        if effects {
            refused += 1;
            assert!(again.unwrap_err().contains("restricted scripts cannot use"), "{what}");
        } else {
            now = want(&mut open, 5).unwrap();
            assert_eq!(want(&mut fresh.unwrap(), 5), Ok(now), "{what}");
        }
        // After a change that is refused, the rules from before stay.
        assert_eq!(want(&mut kept, 5), Ok(now), "{what}");
    }
    assert!(refused * 5 > rounds && refused * 5 < rounds * 4, "{refused} of {rounds}");
}

#[test]
fn adopt_knows_the_file_of_a_type_and_what_a_case_holds() {
    let rules = Rules::new("homes", "import { other } from \"./a\"\nexport type State = { hp: int }\nfunction start(): State { return { hp: 17 } }\n");
    std::fs::write(rules.0.join(format!("a.{NAME}")), "type State = { coins: int }\nexport function other(): State { return { coins: 3 } }\n").unwrap();
    let mut s = rules.load();
    let olds = [s.call("start", []).unwrap(), s.call("other", []).unwrap()];
    rules.write("import { other } from \"./a\"\nexport type State = { hp: int, more: int }\nfunction start(): State { return { hp: 1, more: 2 } }\n");
    assert!(s.reload().unwrap());
    assert_eq!(s.adopt(&olds[0]).unwrap().get("hp").unwrap().int(), 17);
    assert_eq!(s.adopt(&olds[1]).unwrap().get("coins").unwrap().int(), 3);
}

/// `main` has a list of the `Enemy` in one file, and other files have one that only they see.
#[test]
fn adopt_finds_a_type_whose_file_moved_beside_others_of_its_name() {
    let main = |from: &str, more: &str| format!("import {{ Enemy }} from \"./{from}\"\nimport {{ other }} from \"./{more}\"
        type World = {{ enemies: Enemy[] }}
        function start(): World {{ return {{ enemies: [{{ hp: 7 }}] }} }}
        function hidden(): int {{ return other() }}\n");
    let enemy = "export type Enemy = { hp: int }\n";
    let hidden = "type Enemy = { hp: int, near: int }\nfunction made(): Enemy { return { hp: 3, near: 4 } }\nexport function other(): int { return made().near }\n";
    let rules = Rules::new("moved", &main("enemies", "ai"));
    let path = |name: &str| rules.0.join(format!("{name}.{NAME}"));
    let write = |name: &str, text: &str| std::fs::write(path(name), text).unwrap();
    std::fs::create_dir_all(rules.0.join("parts")).unwrap();
    write("enemies", enemy);
    write("ai", hidden);
    let mut s = rules.load();
    let world = s.call("start", []).unwrap();
    let there = |s: &Script| s.adopt(&world).unwrap().read::<i64>("enemies", "hp").unwrap();

    // One of the two moves.
    std::fs::remove_file(path("enemies")).unwrap();
    write("parts/enemies", enemy);
    rules.write(&main("parts/enemies", "ai"));
    assert!(s.reload().unwrap());
    assert_eq!(there(&s), [7]);
    // It moves while the other one is gone, too.
    let alone = "export function other(): int { return 4 }\n";
    write("ai", alone);
    assert!(s.reload().unwrap());
    assert!(there(&s).is_empty());
    write("ai", hidden);
    assert!(s.reload().unwrap());
    assert_eq!(there(&s), [7]);
    // Both moved, so nothing says which is which.
    std::fs::remove_file(path("ai")).unwrap();
    write("parts/ai", hidden);
    rules.write(&main("parts/enemies", "parts/ai"));
    assert!(s.reload().unwrap());
    assert!(there(&s).is_empty());
    // Files that stay go first: here only the other one moved.
    let world = s.call("start", []).unwrap();
    std::fs::remove_file(path("parts/ai")).unwrap();
    write("ai", hidden);
    rules.write(&main("parts/enemies", "ai"));
    assert!(s.reload().unwrap());
    assert_eq!(s.adopt(&world).unwrap().read::<i64>("enemies", "hp").unwrap(), [7]);
}

#[test]
fn adopt_knows_a_file_from_another_folder() {
    let rules = Rules::new("roots", "type State = { coins: int }\nexport function other(): State { return { coins: 3 } }\nimport { two } from \"./sub/main\"\nfunction both(): int { return two() }\n");
    let sub = rules.0.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join(format!("main.{NAME}")), "import { other } from \"../main\"\nexport type State = { hp: int }\nfunction start(): State { return { hp: 17 } }\nfunction again(): int { return other().coins }\nexport function two(): int { return 2 }\n").unwrap();
    let (whole, part) = (rules.load(), Script::load(sub.join(format!("main.{NAME}"))).unwrap());
    let coins = whole.call("other", []).unwrap();
    assert_eq!(part.adopt(&coins).unwrap().get("coins").unwrap().int(), 3);
}

#[test]
fn a_case_keeps_its_values_when_its_type_starts_or_stops_to_hold_itself() {
    let nested = "type Part = { n: int, next: Expr }
        enum Expr { End, Wrap(Part) }
        function start(): Expr { return Expr.Wrap({ n: 17, next: Expr.Wrap({ n: 18, next: Expr.End }) }) }";
    let flat = "type Part = { n: int, lives: int }
        enum Expr { End, Wrap(Part) }
        function start(): Expr { return Expr.Wrap({ n: 1, lives: 3 }) }";
    let rules = Rules::new("boxes", nested);
    let mut s = rules.load();
    let x = s.call("start", []).unwrap();
    rules.write(flat);
    assert!(s.reload().unwrap());
    let y = s.adopt(&x).unwrap();
    assert_eq!((y.get("0.n").unwrap().int(), y.get("0.lives").unwrap().int()), (17, 0));
    // What is new in the same case comes from the base.
    let y = s.adopt_into(&x, Some(s.call("start", []).unwrap())).unwrap();
    assert_eq!((y.get("0.n").unwrap().int(), y.get("0.lives").unwrap().int()), (17, 3));
    rules.write(&nested.replace("enum Expr { End,", "enum Expr { End, Other(string),"));
    assert!(s.reload().unwrap());
    let z = s.adopt(&y).unwrap();
    assert_eq!(z.get("0.n").unwrap().int(), 17);
    assert_eq!(z.get("0.next").unwrap(), s.adopt(&z.get("0.next").unwrap()).unwrap());
    // The base also reaches what now is in a box, and a box in a box.
    let deep = "type Part = { n: int, lives: int, next: Expr }
        enum Expr { End, Wrap(Part) }
        function start(): Expr { return Expr.Wrap({ n: 1, lives: 3, next: Expr.Wrap({ n: 2, lives: 4, next: Expr.End }) }) }";
    let numbers = |x: &Value| ["0.n", "0.lives"].map(|p| x.get(p).unwrap().int());
    rules.write(&flat.replace(", lives: int", "").replace(", lives: 3", ""));
    assert!(s.reload().unwrap());
    let plain = s.call("start", []).unwrap();
    rules.write(deep);
    assert!(s.reload().unwrap());
    let base = s.call("start", []).unwrap();
    assert_eq!(numbers(&s.adopt_into(&plain, Some(base.clone())).unwrap()), [1, 3]);
    let both = s.adopt_into(&x, Some(base.clone())).unwrap();
    assert_eq!((numbers(&both), numbers(&both.get("0.next").unwrap())), ([17, 3], [18, 4]));
    assert_eq!((numbers(&base), numbers(&base.get("0.next").unwrap())), ([1, 3], [2, 4]));
    let case = |x: &Value| Value::Case("Wrap".into(), vec![x.clone()]);
    // The part alone, as Rust has it, with a base from Rust or from the code.
    let part = plain.get("0").unwrap();
    for base in [case(&base.get("0").unwrap()), base.clone()] {
        let Value::Case(_, all) = s.adopt_into(&case(&part), Some(base)).unwrap() else { panic!() };
        assert_eq!(["n", "lives"].map(|p| all[0].get(p).unwrap().int()), [1, 3]);
    }
    // A part without any fields starts to hold something.
    rules.write("type Part = {}\nenum Expr { Wrap(Part), End }\nfunction start(): Expr { return Expr.Wrap({}) }");
    assert!(s.reload().unwrap());
    let empty = s.call("start", []).unwrap();
    rules.write(deep);
    assert!(s.reload().unwrap());
    assert_eq!(numbers(&s.adopt(&empty).unwrap()), [0, 0]);
    // Also inside of what Rust put together.
    let Value::List(all) = s.adopt(&Value::List(vec![x, y])).unwrap() else { panic!() };
    assert_eq!(all.iter().map(|x| x.get("0.n").unwrap().int()).collect::<Vec<_>>(), [17, 17]);
}

koob::cases! {
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Paint { Solid, None }
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Color { Red, Green, Blue }
}
#[test]
fn an_enum_inside_of_an_enum_is_no_boolean() {
    let rules = Rules::new("inside", "enum Color { Red, Green, Blue }
        enum Paint { Solid(Color), None }
        enum Mixed { One(Color), Two(boolean) }
        function paint(): Paint { return Paint.Solid(Color.Blue) }
        function mixed(): Mixed { return Mixed.One(Color.Blue) }");
    let s = rules.load();
    assert!(s.quick::<(), (Paint, bool)>("paint").is_err());
    assert_eq!(s.quick::<(), (Paint, Color)>("paint").unwrap().call(()).unwrap(), (Paint::Solid, Color::Blue));
    assert!(s.quick::<(), (koob::UncheckedCase, bool)>("mixed").is_err());
    assert_eq!(s.quick::<(), (koob::UncheckedCase, koob::UncheckedCase)>("mixed").unwrap().call(()).unwrap().1.0, 2);
}

/// A conversion can read a value of the same script.
struct NumberFrom(Value);
impl From<NumberFrom> for Value {
    fn from(x: NumberFrom) -> Value {
        x.0.get("n").unwrap()
    }
}
#[test]
fn what_goes_into_set_can_come_from_the_same_script() {
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let rules = Rules::new("into", "type State = { n: int, m: int }\nfunction start(): State { return { n: 7, m: 0 } }");
        let mut w = rules.load().call("start", []).unwrap();
        let from = NumberFrom(w.clone());
        w.set("m", from).unwrap();
        assert_eq!(w.get("m").unwrap().int(), 7);
        done.send(()).unwrap();
    });
    wait.recv_timeout(std::time::Duration::from_secs(60)).expect("it waits for itself");
}

#[test]
fn looking_up_a_type_never_picks_the_first_of_two_files() {
    let rules = Rules::new("two-types", r#"
        import { one } from "./a"
        type A = { x: int }
        enum Color { Blue }
        function f(a: A): int { return a.x + one() }
    "#);
    std::fs::write(rules.0.join(format!("a.{NAME}")), r#"
        type A = { y: int }
        enum Color { Red }
        export function one(): int { return 1 }
    "#).unwrap();
    let s = rules.load();
    let why = s.make("A").unwrap_err();
    assert!(why.contains("a.") && why.contains("main."), "{why}");
    assert!(s.fields("A").is_none());
    assert!(s.cases("Color").is_none());
}

#[test]
fn adopting_a_deep_list_of_children_uses_no_call_stack_per_level() {
    let rules = Rules::new("deep-adopt", r#"
        type Node = { children: Node[] }
        function chain(n: int): Node {
            let t: Node = { children: [] }
            for (let i = 0; i < n; i++) t = { children: [t] }
            return t
        }
        function depth(t: Node): int {
            let n = 0
            while (t.children.length > 0) { t = t.children[0]; n++ }
            return n
        }
    "#);
    let old = rules.load().call("chain", [10000.into()]).unwrap();
    let next = rules.load();
    let new = next.adopt(&old).unwrap();
    assert_eq!(next.call("depth", [new]).unwrap().int(), 10000);
}

#[test]
fn quick_rejects_an_out_of_range_case_before_running_the_match() {
    let rules = Rules::new("bad-case", r#"
        enum Side { Left, Right }
        function side(x: Side): int { return match (x) { Left => 1, Right => 2 } }
    "#);
    let s = rules.load();
    let side = s.quick::<koob::UncheckedCase, i64>("side").unwrap();
    assert!(side.call(koob::UncheckedCase(200)).is_err());
    assert_eq!(side.call(koob::UncheckedCase(1)).unwrap(), 2);
}

#[test]
fn raw_cases_in_lists_and_fields_must_exist() {
    use koob::UncheckedCase as Case;
    let rules = Rules::new("bad-rows", r#"
        enum Side { Left, Right }
        type Row = { side: Side }
        function initial(): Row[] { return [{ side: Side.Left }] }
        function count(xs: Side[]): int { return xs.length }
    "#);
    let s = rules.load();
    let count = s.quick::<&[Case], i64>("count").unwrap();
    assert!(count.call(&[Case(0), Case(2)]).is_err());
    let mut rows = s.call("initial", []).unwrap();
    assert!(rows.write("", "", vec![Case(2)]).is_err());
    assert!(rows.write("", "side", vec![Case(2)]).is_err());
    assert_eq!(rows.read::<Case>("", "side").unwrap(), [Case(0)]);
}

#[test]
fn raw_cases_after_sixty_four_values() {
    use koob::UncheckedCase as Case;
    let rules = Rules::new("wide-cases", r#"
        enum Side { Left, Right }
        type Eight<T> = { a: T, b: T, c: T, d: T, e: T, f: T, g: T, h: T }
        type Row = { grid: Eight<Eight<int>>, side: Side }
        function initial(): Row[] { return [] }
    "#);
    let s = rules.load();
    let mut rows = s.call("initial", []).unwrap();
    let good = vec![([1i64; 64], Case(0)), ([2; 64], Case(1))];
    rows.write("", "", good.clone()).unwrap();
    let before = rows.save().unwrap();
    assert!(rows.write("", "", vec![([3i64; 64], Case(1)), ([4; 64], Case(2))]).is_err());
    assert_eq!(rows.read::<([i64; 64], Case)>("", "").unwrap(), good);
    assert_eq!(rows.save().unwrap(), before);
}

#[test]
fn boolean_sharing_a_slot_with_an_enum_must_be_a_boolean() {
    use koob::UncheckedCase as Case;
    let rules = Rules::new("mixed-argument", r#"
        enum Color { Red, Green, Blue }
        enum E { Flag(boolean), Paint(Color) }
        function echo(e: E): E { return e }
    "#);
    let s = rules.load();
    let echo = s.quick::<(Case, Case), Value>("echo").unwrap();
    echo.call((Case(1), Case(2))).unwrap();
    for n in [0, 1] {
        let flag = echo.call((Case(0), Case(n))).unwrap();
        assert_eq!(s.restore(&flag.save().unwrap()).unwrap(), flag);
    }
    assert!(echo.call((Case(0), Case(2))).is_err());
    if let Ok(flag) = echo.call((Case(0), Case(2))) {
        // Any value the call accepts and returns must survive a round trip.
        assert_eq!(s.restore(&flag.save().unwrap()).unwrap(), flag);
    }
}

#[test]
fn long_operations_respect_work_limits() {
    let rules = Rules::new("work", r#"
        function twice(s: string): string { return s + s }
        function equal(s: string, t: string): boolean { return s == t }
        function search(s: string): boolean { return s.includes("missing") }
        function digest(s: string): int { return hash(s) }
        function ordered(xs: int[]): int[] { return xs.sort() }
        function same(xs: int[], ys: int[]): boolean { return xs == ys }
    "#);
    let mut s = rules.load();
    let text = "a".repeat(256_000);
    let items = || Value::List((0..4096).rev().map(Value::Int).collect());
    s.limit = 1000;
    for name in ["twice", "search", "digest"] {
        assert!(s.call(name, [text.as_str().into()]).err().is_some_and(|e| e.contains("took too long")), "{name}");
        s.call(name, ["abc".into()]).unwrap();
    }
    assert!(s.call("equal", [text.as_str().into(), text.as_str().into()]).unwrap_err().contains("took too long"));
    let ascending = Value::List((0..4096).map(Value::Int).collect());
    assert!(s.call("ordered", [ascending]).err().is_some_and(|e| e.contains("took too long")));
    assert!(s.call("ordered", [items()]).err().is_some_and(|e| e.contains("took too long")));
    assert!(s.call("same", [items(), items()]).unwrap_err().contains("took too long"));
    s.limit = 100_000;
    assert_eq!(s.call("twice", [text.as_str().into()]).unwrap().text(), text.repeat(2));
    assert!(s.call("same", [items(), items()]).unwrap().bool());
}

#[test]
fn saves_distinguish_generic_arguments_from_different_files() {
    let rules = Rules::new("generic-save", r#"
        export type Box<T> = { item: T }
        type Row = { x: int }
        function first(): Box<Row> { return { item: { x: 3 } } }
    "#);
    std::fs::write(rules.0.join(format!("other.{NAME}")), r#"
        import { Box } from "./main"
        type Row = { y: int }
        function second(): Box<Row> { return { item: { y: 7 } } }
    "#).unwrap();
    let s = rules.load();
    for name in ["first", "second"] {
        let value = s.call(name, []).unwrap();
        let saved = value.save().unwrap();
        assert_eq!(s.restore(&saved).unwrap(), value, "{name}");
    }
}
