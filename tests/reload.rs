//! Checks that a reload sees every change, also one that a file's time and size don't show.
use koob::{Script, NAME};
use std::fs::File;

#[test]
fn saved_twice_at_once() {
    let dir = std::env::temp_dir().join(format!("reload-{}", std::process::id()));
    let inside = dir.join("rules");
    std::fs::create_dir_all(&inside).unwrap();
    let (main, other) = (inside.join(format!("main.{NAME}")), dir.join(format!("other.{NAME}")));
    let code = |n: &str| format!("import {{ more }} from \"../other\"\nexport function f(): int {{ return {n} + more() }}\n");
    let more = |n: i64| format!("export function more(): int {{ return {n} }}\n");
    std::fs::write(&other, more(10)).unwrap();
    std::fs::write(&main, code("1")).unwrap();
    // A clock with coarse steps gives two saves the same time. One in the future never counts as
    // old, so it doesn't matter how long this takes.
    let time = std::time::SystemTime::now() + std::time::Duration::from_secs(3600);
    let save = |file, text: String| {
        std::fs::write(file, text).unwrap();
        File::options().write(true).open(file).unwrap().set_modified(time).unwrap();
    };
    save(&other, more(10));
    save(&main, code("1"));
    let mut s = Script::load(&inside).unwrap();
    let f = |s: &Script| s.call("f", []).unwrap().int();
    assert_eq!(f(&s), 11);
    assert!(!s.reload().unwrap());

    save(&main, code("2"));
    assert!(s.reload().unwrap());
    assert_eq!(f(&s), 12);
    // After a mistake the old code stays, and what mends it has the same size.
    save(&main, code("}"));
    assert!(s.reload().is_err());
    assert_eq!(f(&s), 12);
    save(&main, code("3"));
    assert!(s.reload().unwrap());
    assert_eq!(f(&s), 13);
    // The same for a file that is only imported.
    save(&other, more(20));
    assert!(s.reload().unwrap());
    assert_eq!(f(&s), 23);
    assert!(!s.reload().unwrap());
    std::fs::remove_dir_all(dir).unwrap();
}

/// A folder that is a link counts as one from outside, and a change in it is seen too.
#[test]
#[cfg(unix)]
fn through_a_link() {
    let dir = std::env::temp_dir().join(format!("link-{}", std::process::id()));
    let (app, lib) = (dir.join("app"), dir.join("lib"));
    std::fs::create_dir_all(&app).unwrap();
    std::fs::create_dir_all(&lib).unwrap();
    std::os::unix::fs::symlink(&lib, app.join("shared")).unwrap();
    std::fs::write(app.join(format!("main.{NAME}")), "import { x } from \"./shared/x\"\nfunction f(): int { return x }\n").unwrap();
    std::fs::write(lib.join(format!("x.{NAME}")), "export const x = 1\n").unwrap();
    let mut s = Script::load(&app).unwrap();
    assert!(!s.reload().unwrap());
    std::fs::write(lib.join(format!("x.{NAME}")), "export const x = 25\n").unwrap();
    assert!(s.reload().unwrap());
    assert_eq!(s.call("f", []).unwrap().int(), 25);
    assert!(!s.reload().unwrap());
    std::fs::remove_dir_all(dir).unwrap();
}

/// Copying a file can keep the time it had, so its time and size can stay the same.
#[test]
#[cfg(unix)]
fn saved_with_an_old_time() {
    let dir = std::env::temp_dir().join(format!("old-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(format!("main.{NAME}"));
    let time = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    let save = |n: i64| {
        std::fs::write(&file, format!("function f(): int {{ return {n} }}\n")).unwrap();
        File::options().write(true).open(&file).unwrap().set_modified(time).unwrap();
    };
    save(1);
    let mut s = Script::load(&dir).unwrap();
    assert!(!s.reload().unwrap());
    save(2);
    assert!(s.reload().unwrap());
    assert_eq!(s.call("f", []).unwrap().int(), 2);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn same_name_different_kind() {
    let dir = std::env::temp_dir().join(format!("kind-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(format!("main.{NAME}"));
    let code = |mode: &str, value: &str| format!(
        "{mode}\ntype World = {{ mode: Mode }}\nfunction start(): World {{ return {{ mode: {value} }} }}\n"
    );
    std::fs::write(&file, code("enum Mode { Calm, Angry }", "Mode.Angry")).unwrap();
    let mut s = Script::load(&dir).unwrap();
    let old = s.call("start", []).unwrap();
    std::fs::write(&file, code("type Mode = { cooldown: int }", "{ cooldown: 50 }")).unwrap();
    assert!(s.reload().unwrap());
    let fresh = s.call("start", []).unwrap();
    assert_eq!(s.adopt(&old).unwrap().get("mode.cooldown").unwrap().int(), 0);
    assert_eq!(s.adopt_into(&old, Some(fresh)).unwrap().get("mode.cooldown").unwrap().int(), 50);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn edited_tables_leave_state_alone() {
    let dir = std::env::temp_dir().join(format!("table-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let main = dir.join(format!("main.{NAME}"));
    let save = |value: &str| std::fs::write(&main, format!(
        "const ROWS = [[{value}]]\nfunction rows(): int[][] {{ return ROWS }}\n"
    )).unwrap();
    save("7");
    let mut s = Script::load(&dir).unwrap();
    let old = s.call("rows", []).unwrap();
    save("8");
    assert!(s.reload().unwrap());
    let mut copy = s.adopt(&old).unwrap();
    assert_eq!(copy.get("0.0").unwrap().int(), 7);
    copy.set("0.0", 9_i64).unwrap();
    assert_eq!(old.get("0.0").unwrap().int(), 7);
    save("[1][2]");
    assert!(s.reload().unwrap_err().contains("while computing `ROWS`"));
    assert_eq!(s.call("rows", []).unwrap().get("0.0").unwrap().int(), 8);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn array_cases_follow_their_names() {
    let dir = std::env::temp_dir().join(format!("directions-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let main = dir.join(format!("main.{NAME}"));
    let save = |cases: &str| std::fs::write(&main, format!(
        "enum Direction {{ {cases} }}\nfunction values(): int[Direction] {{ return {{ Up: 1, Down: 2 }} }}\n"
    )).unwrap();
    save("Up, Down");
    let mut s = Script::load(&dir).unwrap();
    let old = s.call("values", []).unwrap();
    save("Down, Up");
    assert!(s.reload().unwrap());
    let adopted = s.adopt(&old).unwrap();
    assert_eq!(adopted.get("0").unwrap().int(), 2);
    assert_eq!(adopted.get("Up").unwrap().int(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}
