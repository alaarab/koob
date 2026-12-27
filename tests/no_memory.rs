//! Without memory, what Rust asks of a script inside of a callback has to come back as an error. A jump over
//! the functions in Rust would leave the script locked. Most tests have a refusal first and then the same again.
use koob::{Engine, Script, Value, NAME};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::{atomic::{AtomicBool, Ordering}, Mutex, MutexGuard};

struct Limited;
thread_local! {
    static REFUSE: Cell<bool> = const { Cell::new(false) };
}
#[global_allocator]
static ALLOCATOR: Limited = Limited;

unsafe impl GlobalAlloc for Limited {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // Only what a script's heap asks for, also when it tries again with less.
        if layout.align() == 64 && REFUSE.get() {
            return std::ptr::null_mut();
        }
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        System.dealloc(at, layout)
    }
}
/// Ends also if `f` panics.
fn refused<T>(f: impl FnOnce() -> T) -> T {
    struct Done;
    impl Drop for Done {
        fn drop(&mut self) {
            REFUSE.set(false);
        }
    }
    let _done = Done;
    REFUSE.set(true);
    f()
}

fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// More than what is left of the regions that the small values here need.
const MANY: usize = 1 << 18;

fn load(name: &str, code: &str, engine: Engine) -> Script {
    let dir = std::env::temp_dir().join(format!("{NAME}-memory-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("rules.{NAME}")), code).unwrap();
    let s = Script::load_with(&dir, engine);
    std::fs::remove_dir_all(dir).unwrap();
    s.unwrap()
}
/// Runs `f` in a function that a script calls, with another script to use there. Then both have to run again.
/// `f` isn't repeated, because the memory that it got in the end would be enough the next time.
fn inside(name: &str, code: &str, f: impl Fn(&Script) + Send + Sync + 'static) {
    let inner = load(&format!("{name}-inner"), code, Engine::default());
    let mut engine = Engine::default();
    let done = AtomicBool::new(false);
    engine.give("ask", move |()| {
        if !done.swap(true, Ordering::Relaxed) {
            f(&inner);
        }
        inner.call("alive", []).unwrap().int()
    });
    let outer = load(name, "declare function ask(): int { return 0 }
function outer(): int uses Engine { return ask() }", engine);
    in_time(move || {
        for _ in 0..2 {
            assert_eq!(outer.quick::<(), i64>("outer").unwrap().call(()), Ok(7));
        }
    });
}
/// Also checks that nothing is left in memory. That counts all scripts, so each test holds `alone`.
fn in_time(f: impl Fn() + Send + 'static) {
    let (send, wait) = std::sync::mpsc::channel();
    let run = std::thread::spawn(move || {
        let before = Script::live();
        f();
        assert_eq!(Script::live(), before);
        send.send(()).unwrap();
    });
    match wait.recv_timeout(std::time::Duration::from_secs(15)) {
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => panic!("a script stayed locked"),
        _ => run.join().unwrap(),
    }
}
fn short<T: std::fmt::Debug>(reply: Result<T, String>) {
    let why = reply.unwrap_err();
    assert!(why.contains("ran out of memory"), "{why}");
}

const CODE: &str = "type Row = { name: string, n: int }
type State = { rows: Row[], xs: int[], title: string }
function alive(): int { return 7 }
function size(xs: int[]): int { return xs.length }
function length(s: string): int { return s.length }
function both(xs: int[], s: string): int { return xs.length + s.length }
function words(xs: string[]): int { return xs.length }
function state(n: int): State {
  let xs: int[] = []
  for (let i = 0; i < n; i++) xs.push(i)
  return { rows: [{ name: \"a\", n: 1 }, { name: \"b\", n: 2 }], xs, title: \"old\" }
}";

#[test]
fn arguments_of_quick_calls() {
    let _alone = alone();
    inside("quick", CODE, |s| {
        let xs = vec![1i64; MANY];
        let size = s.quick::<&[i64], i64>("size").unwrap();
        short(refused(|| size.call(&xs)));
        assert_eq!(size.call(&xs), Ok(MANY as i64));
    });
}

#[test]
fn a_text_after_a_list_that_fitted() {
    let _alone = alone();
    inside("quick-text", CODE, |s| {
        let both = s.quick::<(&[i64], String), i64>("both").unwrap();
        assert_eq!(both.call((&[1, 2], "a".into())), Ok(3));
        short(refused(|| both.call((&[1, 2], "a".repeat(8 * MANY)))));
        assert_eq!(both.call((&[1, 2], "a".repeat(8 * MANY))), Ok(8 * MANY as i64 + 2));
    });
}

#[test]
fn a_list_whose_second_text_has_no_room() {
    let _alone = alone();
    inside("words", CODE, |s| {
        let words = s.quick::<&[String], i64>("words").unwrap();
        let xs = ["one".to_string(), "a".repeat(8 * MANY), "three".into()];
        short(refused(|| words.call(&xs)));
        assert_eq!(words.call(&xs), Ok(3));
        let list = || Value::List(xs.iter().map(|x| Value::Text(x.repeat(4))).collect());
        short(refused(|| s.call("words", [list()])));
        assert_eq!(s.call("words", [list()]).unwrap().int(), 3);
    });
}

#[test]
fn arguments_of_calls() {
    let _alone = alone();
    inside("call", CODE, |s| {
        let list = || Value::List(vec![1.into(); MANY]);
        short(refused(|| s.call("size", [list()])));
        assert_eq!(s.call("size", [list()]).unwrap().int(), MANY as i64);
        let text = || Value::Text("a".repeat(16 * MANY));
        short(refused(|| s.call("length", [text()])));
        assert_eq!(s.call("length", [text()]).unwrap().int(), 16 * MANY as i64);
    });
}

#[test]
fn changes_leave_the_value_as_it_was() {
    let _alone = alone();
    inside("change", CODE, |s| {
        let mut state = s.call("state", [(MANY as i64).into()]).unwrap();
        let before = state.clone();
        // What others hold too is copied before it changes.
        short(refused(|| state.set("xs.0", 5)));
        assert!(state == before);
        short(refused(|| s.list(&vec![3i64; 4 * MANY]).map(|_| ())));
        short(refused(|| state.slice_mut::<i64>("xs").map(|_| ())));
        assert!(state == before);
        short(refused(|| state.write("xs", "", vec![3i64; 4 * MANY])));
        assert!(state == before);
        short(refused(|| state.set("title", Value::Text("a".repeat(32 * MANY)))));
        assert!(state == before);
        short(refused(|| state.write("rows", "name", vec!["c".to_string(), "d".repeat(32 * MANY)])));
        assert!(state == before);
        short(refused(|| state.arrange("xs", &vec![Some(1); 4 * MANY])));
        assert!(state == before);
        state.set("xs.0", 5).unwrap();
        assert_eq!(state.get("xs.0").unwrap().int(), 5);
        assert_eq!(before.get("xs.0").unwrap().int(), 0);
        state.write("rows", "name", vec!["c".to_string(), "d".into()]).unwrap();
        assert_eq!(state.read::<String>("rows", "name").unwrap(), ["c", "d"]);
        state.arrange("xs", &vec![Some(1); 4 * MANY]).unwrap();
        assert_eq!(state.len_at("xs").unwrap(), 4 * MANY);
    });
}

#[test]
fn values_from_an_earlier_version() {
    let _alone = alone();
    let old = load("adopt-old", CODE, Engine::default()).call("state", [(MANY as i64).into()]).unwrap();
    let old = Mutex::new(old);
    inside("adopt", CODE, move |s| {
        let old = old.lock().unwrap();
        let saved = old.save().unwrap();
        short(refused(|| s.restore(&saved)));
        short(refused(|| s.adopt(&old)));
        assert_eq!(s.restore(&saved).unwrap().save().unwrap(), saved);
        let new = s.adopt(&old).unwrap();
        assert_eq!(new.len_at("xs").unwrap(), MANY);
        assert_eq!(new.get("title").unwrap(), old.get("title").unwrap());
    });
}

/// Comparing and hashing can't give back an error, so they panic, and the call around them fails.
#[test]
fn comparing_and_hashing() {
    let _alone = alone();
    let code = "type Node = { next: Node[] }
function chain(n: int): Node {
  let t: Node = { next: [] }
  for (let i = 0; i < n; i++) t = { next: [t] }
  return t
}";
    let s = load("deep", code, Engine::default());
    let [a, b] = [(); 2].map(|_| s.call("chain", [1000.into()]).unwrap());
    let used = std::sync::Arc::new([a, b]);
    let mut engine = Engine::default();
    let (x, y) = (used.clone(), used.clone());
    engine.give("same", move |short: bool| if short { refused(|| x[0] == x[1]) } else { x[0] == x[1] });
    engine.give("hashed", move |short: bool| if short { refused(|| y[0].hash()) } else { y[0].hash() });
    let outer = load("compare", "declare function same(short: boolean): boolean { return false }
declare function hashed(short: boolean): int { return 0 }
function compare(short: boolean): boolean uses Engine { return same(short) }
function hashes(short: boolean): int uses Engine { return hashed(short) }", engine);
    in_time(move || {
        assert!(outer.call("compare", [true.into()]).is_err());
        assert!(outer.call("compare", [false.into()]).unwrap() == Value::Bool(true));
        assert!(outer.call("hashes", [true.into()]).is_err());
        assert_eq!(outer.call("hashes", [false.into()]).unwrap().int(), used[1].hash());
        assert_eq!(s.call("chain", [1.into()]).unwrap().len_at("next"), Ok(1));
    });
}

#[test]
fn a_text_that_a_callback_gives_back() {
    let _alone = alone();
    let mut engine = Engine::default();
    engine.give("say", |short: bool| {
        REFUSE.set(short);
        "a".repeat(8 * MANY)
    });
    let s = load("result", "declare function say(short: boolean): string { return \"\" }
function f(short: boolean): int uses Engine { return say(short).length }", engine);
    in_time(move || {
        let reply = s.call("f", [true.into()]);
        REFUSE.set(false);
        short(reply);
        assert_eq!(s.call("f", [false.into()]).unwrap().int(), 8 * MANY as i64);
    });
}

#[test]
fn outside_of_any_call_too() {
    let _alone = alone();
    let s = load("outside", CODE, Engine::default());
    in_time(move || {
        short(refused(|| s.call("size", [Value::List(vec![1.into(); MANY])])));
        assert_eq!(s.call("alive", []).unwrap().int(), 7);
    });
}
