//! What tests/fuzz_save.py runs. In each folder of the given one, `old` makes a value and saves it, and `new` reads it. `want` has
//! three lines: the value as it was, what it becomes in the new code, and the same in the place of a value of the new code.
use koob::{Script, NAME};

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap());
    let mut count = 0;
    for n in 0.. {
        let at = dir.join(n.to_string());
        let Ok(want) = std::fs::read_to_string(at.join("want")) else { break };
        let want: Vec<&str> = want.lines().collect();
        let load = |name: &str| Script::load(at.join(name).join(format!("rules.{NAME}"))).unwrap_or_else(|e| panic!("{e}"));
        let (old, new) = (load("old"), load("new"));
        {
            let same = |got: koob::Value, want: &str, what: &str| {
                let got = format!("{got:?}");
                if got != want {
                    println!("{}: {what}\n{got}\nand not\n{want}", at.display());
                    std::process::exit(1);
                }
            };
            let w = old.call("make", []).unwrap();
            same(w.clone(), want[0], "the value before it is saved is");
            let bytes = w.save().unwrap();
            let back = old.restore(&bytes).unwrap();
            assert!(back.hash() == w.hash() && back == w && back.save().unwrap() == bytes, "{}: the same code reads something else", at.display());
            // Only with a report does the new code accept that something is lost.
            let accepted = |base: Option<koob::Value>| {
                let (value, lost) = new.restore_report(&bytes, base.clone()).unwrap();
                match new.restore_into(&bytes, base) {
                    Ok(all) => assert!(lost.is_empty() && all == value, "{}: {lost:?} went without an error", at.display()),
                    Err(e) => assert!(!lost.is_empty() && e == lost.join("\n"), "{}: {e}\nand not\n{lost:?}", at.display()),
                }
                value
            };
            let now = accepted(None);
            same(now.clone(), want[1], "the new code reads");
            let again = new.restore(&now.save().unwrap()).unwrap();
            assert!(again == now && again.hash() == now.hash(), "{}: what the new code read is something else after another time", at.display());
            let place = new.call("make", []).unwrap();
            let had = format!("{place:?}");
            same(accepted(Some(place.clone())), want[2], "in the place of another value, the new code reads");
            same(place, &had, "the other value is");
        }
        assert_eq!(Script::live(), 0, "{}: something is left in memory", at.display());
        count += 1;
    }
    println!("{count}");
}
