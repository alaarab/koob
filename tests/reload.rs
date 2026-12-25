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
