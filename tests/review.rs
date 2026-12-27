//! Saves that a review found going wrong: `restore` has to find everything that `adopt` finds in the same changed code.
use koob::{Script, NAME};

fn load(name: &str, files: &[(&str, &str)]) -> Script {
    let dir = std::env::temp_dir().join(format!("{NAME}-review-{name}-{}", std::process::id()));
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
fn same_as_adopt(old: &Script, new: &Script) {
    let v = old.call("start", []).unwrap();
    let adopted = new.adopt(&v).unwrap();
    let restored = new.restore(&v.save().unwrap());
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
    same_as_adopt(&alone(), &beside("added"));
}

#[test]
fn a_type_of_the_same_name_goes_away() {
    same_as_adopt(&beside("removed"), &alone());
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
    same_as_adopt(&old, &new);
}

const FLAT: &str = "type Part = { n: int, lives: int }\nenum Expr { End, Wrap(Part) }\nfunction start(): Expr { return Expr.Wrap({ n: 17, lives: 3 }) }\n";
const DEEP: &str = "type Part = { n: int, next: Expr }\nenum Expr { End, Wrap(Part) }\nfunction start(): Expr { return Expr.Wrap({ n: 17, next: Expr.End }) }\n";

#[test]
fn a_case_starts_to_hold_its_own_enum() {
    same_as_adopt(&load("flat-1", &[("main", FLAT)]), &load("deep-1", &[("main", DEEP)]));
}

#[test]
fn a_case_stops_holding_its_own_enum() {
    same_as_adopt(&load("deep-2", &[("main", DEEP)]), &load("flat-2", &[("main", FLAT)]));
}
