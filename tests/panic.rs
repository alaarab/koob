//! A panic while Rust reads what a call gives back must not leave the rules locked.
use koob::{Script, UncheckedCase, Value, NAME};
use std::panic::{catch_unwind, AssertUnwindSafe};

koob::cases! {
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Kind { A, B }
}
// A bad UncheckedCase now fails before the call. Also exercise unwinding
// in the result reader itself, with a valid argument and a real result.
struct StopReading;
// Same layout and reads as Kind. Stop just after reading its slot.
unsafe impl koob::Gives for StopReading {
    fn gives(out: &mut koob::Takes) {
        <Kind as koob::Gives>::gives(out);
    }
    fn get(from: &mut koob::Source, bigs: &mut koob::Bigs) -> Self {
        let _ = <Kind as koob::Gives>::get(from, bigs);
        panic!("stopped reading the result")
    }
}

const CODE: &str = "enum Kind { A, B }
function begin(): int[] { return [1] }
function echo(ref k: Kind, xs: int[]): int[] { return xs }
function after(k: Kind, ref xs: int[]): Kind { return k }
";

#[test]
fn panic() {
    let dir = std::env::temp_dir().join(format!("{NAME}-panic-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("rules.{NAME}")), CODE).unwrap();
    let (done, wait) = std::sync::mpsc::channel();
    let folder = dir.clone();
    std::thread::spawn(move || {
        let s = Script::load(&folder).unwrap();
        let echo = s.quick::<(UncheckedCase, Value), (Value, Kind)>("echo").unwrap();
        let call = |case| echo.call((UncheckedCase(case), s.call("begin", []).unwrap())).unwrap();
        // There is no such case, so the call has to let go of its list again.
        assert!(catch_unwind(AssertUnwindSafe(|| call(255))).is_err());
        assert_eq!(call(1).1, Kind::B);
        // The same for a list that Rust has already copied.
        let echo = s.quick::<(UncheckedCase, &[i64]), (Vec<i64>, Kind)>("echo").unwrap();
        let before = Script::live();
        assert!(catch_unwind(AssertUnwindSafe(|| echo.call((UncheckedCase(255), &[1, 2])).unwrap())).is_err());
        assert_eq!(Script::live(), before);
        // And for what comes after that place, which nobody has read yet.
        let after = s.quick::<(UncheckedCase, &[i64]), (Kind, Value)>("after").unwrap();
        assert!(catch_unwind(AssertUnwindSafe(|| after.call((UncheckedCase(255), &[1, 2])).unwrap())).is_err());
        assert_eq!(Script::live(), before);
        assert_eq!(after.call((UncheckedCase(1), &[1, 2])).unwrap().1.object().len(), 2);
        assert_eq!(Script::live(), before);
        let echo = s.quick::<(Kind, Value), (Value, StopReading)>("echo").unwrap();
        let copied = s.quick::<(Kind, &[i64]), (Vec<i64>, StopReading)>("echo").unwrap();
        let after = s.quick::<(Kind, &[i64]), (StopReading, Value)>("after").unwrap();
        assert!(catch_unwind(AssertUnwindSafe(|| echo.call((Kind::A, s.call("begin", []).unwrap())))).is_err());
        assert!(catch_unwind(AssertUnwindSafe(|| copied.call((Kind::B, &[1, 2])))).is_err());
        assert!(catch_unwind(AssertUnwindSafe(|| after.call((Kind::A, &[1, 2])))).is_err());
        assert_eq!(Script::live(), before);
        done.send(()).unwrap();
    });
    wait.recv_timeout(std::time::Duration::from_secs(60)).expect("the rules stay locked");
    std::fs::remove_dir_all(dir).unwrap();
}
