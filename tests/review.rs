//! Saves that a review found going wrong: `restore` has to find everything that `adopt` finds in the same changed code.
use koob::{Script, NAME};

fn load(name: &str, files: &[(&str, &str)]) -> Script {
    let dir = std::env::temp_dir().join(format!("{NAME}-review-{name}-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (file, text) in files {
        let path = dir.join(format!("{file}.{NAME}"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let s = Script::load(&dir).unwrap_or_else(|e| panic!("{e}"));
    std::fs::remove_dir_all(&dir).unwrap();
    s
}

/// What `start` gives in the old code, taken over by the new code in both ways.
fn same_as_adopt(old: &Script, new: &Script, lost: Option<&str>) {
    let v = old.call("start", []).unwrap();
    let adopted = new.adopt(&v).unwrap();
    let bytes = v.save().unwrap();
    let restored = if let Some(field) = lost {
        let (back, report) = new.restore_report(&bytes, None).unwrap();
        assert_eq!(report.len(), 1);
        assert!(report[0].contains(field), "{report:?}");
        assert_eq!(new.restore(&bytes).unwrap_err(), report[0]);
        Ok(back)
    } else {
        new.restore(&bytes)
    };
    assert_eq!(format!("{restored:?}"), format!("Ok({adopted:?})"), "saved: {v:?}");
}

const ONE: &str = "type State = { hp: int }\nfunction start(): State { return { hp: 5 } }\n";
const OTHER: &str = "type State = { near: string }\nexport function other(): int { const s: State = { near: \"a\" }; return s.near.length }\n";

fn alone() -> Script {
    load("alone", &[("main", ONE)])
}
fn beside(name: &str) -> Script {
    let main = format!("import {{ other }} from \"./ai\"\n{ONE}function size(): int {{ return other() }}\n");
    load(name, &[("main", &main), ("ai", OTHER)])
}

#[test]
fn a_new_file_with_a_type_of_the_same_name() {
    same_as_adopt(&alone(), &beside("added"), None);
}

#[test]
fn a_type_of_the_same_name_goes_away() {
    same_as_adopt(&beside("removed"), &alone(), None);
}

/// Here nothing fails: the list just comes back empty.
#[test]
fn a_nested_type_gets_a_namesake() {
    let main = "import { E } from \"./en\"\ntype W = { es: E[], hp: int }\nfunction start(): W { return { es: [{ hp: 7 }], hp: 3 } }\n";
    let enemy = ("en", "export type E = { hp: int }\n");
    let old = load("nested-old", &[("main", main), enemy]);
    let more = format!("import {{ other }} from \"./ai\"\n{main}function size(): int {{ return other() }}\n");
    let ai = ("ai", "type E = { near: int }\nexport function other(): int { const e: E = { near: 2 }; return e.near }\n");
    let new = load("nested-new", &[("main", &more), enemy, ai]);
    same_as_adopt(&old, &new, None);
}

const FLAT: &str = "type Part = { n: int, lives: int }\nenum Expr { End, Wrap(Part) }\nfunction start(): Expr { return Expr.Wrap({ n: 17, lives: 3 }) }\n";
const DEEP: &str = "type Part = { n: int, next: Expr }\nenum Expr { End, Wrap(Part) }\nfunction start(): Expr { return Expr.Wrap({ n: 17, next: Expr.End }) }\n";

#[test]
fn a_case_starts_to_hold_its_own_enum() {
    same_as_adopt(&load("flat-1", &[("main", FLAT)]), &load("deep-1", &[("main", DEEP)]), Some("Expr.Wrap[0].lives"));
}

#[test]
fn a_case_stops_holding_its_own_enum() {
    same_as_adopt(&load("deep-2", &[("main", DEEP)]), &load("flat-2", &[("main", FLAT)]), Some("Expr.Wrap[0].next"));
}

#[test]
fn generic_arguments_identify_their_own_modules() {
    // No field mentions T, so even the saved layouts coincide.
    let tag = ("tag", "export type Tag<T> = { n: int }");
    let main = ("main", r#"
        import { first } from "./a"
        import { second } from "./b"
        function total(): int { return first().n + second().n }
    "#);
    let a = ("a", r#"
        import { Tag } from "./tag"
        type Item = { id: int }
        export function first(): Tag<Item> { return { n: 43 } }
    "#);
    let b = ("b", r#"
        import { Tag } from "./tag"
        type Item = { id: int }
        export function second(): Tag<Item> { return { n: 43 } }
    "#);
    let both = load("both", &[main, tag, a, b]);
    let first = both.call("first", []).unwrap().save().unwrap();
    let second = both.call("second", []).unwrap().save().unwrap();
    assert_ne!(first, second);
    for bytes in [&first, &second] {
        assert_eq!(both.restore(bytes).unwrap().save().unwrap(), *bytes);
    }
    let one = load("one", &[("main", r#"import { second } from "./b"
        function total(): int { return second().n }"#), tag, b]);
    assert_eq!(second, one.call("second", []).unwrap().save().unwrap());
    let old = format!("./tag.{NAME}::Tag<./a.{NAME}::Item>");
    let new = format!("./tag.{NAME}::Tag<./b.{NAME}::Item>");
    let error = one.restore_into(&first, Some(one.call("second", []).unwrap())).unwrap_err();
    assert!(error.contains(&old) && error.contains(&new), "{error}");
    let (back, changes) = one.restore_mapped(&first, None, &[(&old, &new)]).unwrap();
    assert!(changes.is_empty());
    assert_eq!(back.save().unwrap(), second);
    assert!(both.restore_mapped(&first, None, &[(&old, &new)]).is_err());

    let changed = load("changed", &[("tag", "export type Tag<T> = { n: string }"),
        ("main", r#"import { read } from "./a"
            function start(): int { return read() }"#),
        ("a", r#"import { Tag } from "./tag"
            type Item = { id: int }
            export function read(): int { const t: Tag<Item> = { n: "0" }; return t.n.length }"#),
    ]);
    let error = changed.restore(&first).unwrap_err();
    assert_eq!(error, format!("`Tag<./a.{NAME}::Item>.n` changed type (old int, new string)"));
}

#[test]
fn moving_a_recursive_generic_enum_needs_one_matching_name() {
    let old = load("before", &[("main", r#"
        import { Tree } from "./old"
        type World = { trees: Tree<int>[] }
        function start(): World { return { trees: [Tree.Next(Tree.Leaf(43))] } }
    "#), ("old", "export enum Tree<T> { Leaf(T), Next(Tree<T>) }")]);
    let bytes = old.call("start", []).unwrap().save().unwrap();
    let after = |part: &str| load("after", &[("main", r#"
        import { Branch } from "./parts/new"
        type World = { trees: Branch<int>[] }
        enum Other<T> { Leaf(T), Next(Other<T>) }
        function spare(t: Other<int>) {}
        function read(w: World) {}
    "#), ("parts/new", part)]);
    let new = after("export enum Branch<T> { Next(Branch<T>), Leaf(T) }");
    let a = format!("./old.{NAME}::Tree<int>");
    let b = format!("./parts/new.{NAME}::Branch<int>");
    let c = format!("./main.{NAME}::Other<int>");
    let err = new.restore(&bytes).unwrap_err();
    assert!(err.contains("World.trees") && err.contains(&a) && err.contains(&b), "{err}");
    let (back, changes) = new.restore_mapped(&bytes, None, &[(&a, &b)]).unwrap();
    assert!(changes.is_empty());
    assert_eq!(back.get("trees.0.0.0").unwrap().int(), 43);
    assert_eq!(new.restore(&back.save().unwrap()).unwrap(), back);
    assert!(new.restore_mapped(&bytes, None, &[(&a, &b), (&a, &c)]).unwrap_err().contains("ambiguous"));
    for incompatible in [
        "export enum Branch<T> { Next(Branch<T>), Leaf(string) }",
        "export enum Branch<T> { Next(Branch<T>), Leaf(T), New }",
        "export enum Branch<T> { Next(Branch<T>), Tip(T) }",
    ] {
        let err = after(incompatible).restore_mapped(&bytes, None, &[(&a, &b)]).unwrap_err();
        assert!(err.contains("cannot move"), "{err}");
    }
}

#[test]
fn named_moves_are_one_to_one_and_check_nested_fields() {
    let old = load("several", &[("main", r#"
        type A = { id: int }
        type B = { id: int }
        type W = { left: A, right: B }
        function start(): W { return { left: { id: 43 }, right: { id: 47 } } }
    "#)]);
    let bytes = old.call("start", []).unwrap().save().unwrap();
    let new = load("moved", &[("main", r#"
        type C = { id: int }
        type D = { id: int }
        type World = { right: D, left: C }
        function read(w: World) {}
    "#)]);
    let name = |n| format!("./main.{NAME}::{n}");
    let (w, world, a, b, c, d) = (name("W"), name("World"), name("A"), name("B"), name("C"), name("D"));
    let root = (w.as_str(), world.as_str());
    assert!(new.restore_mapped(&bytes, None, &[root]).is_err());
    assert!(new.restore_mapped(&bytes, None, &[root, (&a, &c), (&b, &c)]).unwrap_err().contains("ambiguous"));
    let (back, changes) = new.restore_mapped(&bytes, None, &[root, (&a, &c), (&b, &d)]).unwrap();
    assert!(changes.is_empty());
    assert_eq!(back.get("left.id").unwrap().int(), 43);
    assert_eq!(back.get("right.id").unwrap().int(), 47);

    let shared = load("shared", &[("main", r#"
        type B = { id: int }
        type W = { left: B, right: B }
        function read(w: W) {}
    "#)]);
    assert!(shared.restore_mapped(&bytes, None, &[(&a, &b)]).unwrap_err().contains("ambiguous"));
}
