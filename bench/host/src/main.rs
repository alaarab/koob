//! What a game with Koob rules inside it can run into: several matches at once, rules that fail, an
//! hour of play, and loops over a lot of items.
//!
//!     cargo run --release --manifest-path bench/host/Cargo.toml -- matches|fail|long|cores|call|state|panic
mod state;
use koob::{built, Engine, Script, Value};
use std::collections::VecDeque;
use std::time::Instant;

const UNITS: i64 = 2000;

fn engine() -> Engine {
    let mut e = Engine::default();
    e.give("outside", |n: i64| -> i64 { if n < 0 { panic!("a mistake in Rust") } else { n * 2 } });
    e
}
fn rules() -> Script {
    Script::built(built!("rules"), engine()).unwrap()
}
fn start(r: &Script) -> Value {
    r.call("start", [UNITS.into()]).unwrap()
}
/// Memory in MB, on Linux only.
fn memory() -> Option<f64> {
    let all = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = all.lines().find(|l| l.starts_with("VmRSS"))?;
    Some(line.split_whitespace().nth(1)?.parse::<f64>().ok()? / 1024.0)
}
/// The same as text, after what it was before.
fn megabytes(before: f64) -> String {
    memory().map_or("an unknown number of".into(), |mb| format!("{:.1}", mb - before))
}

/// Each match has its own rules, state and thread.
fn matches() {
    for n in [1, 2, 4] {
        let ticks = 40_000;
        let t = Instant::now();
        std::thread::scope(|s| {
            for _ in 0..n {
                s.spawn(|| {
                    let r = rules();
                    let mut w = start(&r);
                    for _ in 0..ticks {
                        w = r.call("update", [w]).unwrap();
                    }
                });
            }
        });
        println!("{n} matches on {n} threads: {:.0} ticks a second in all", (n * ticks) as f64 / t.elapsed().as_secs_f64());
    }
}

/// Ten seconds of a game in which every tick fails.
fn fail() {
    let r = rules();
    let w = start(&r);
    println!("{}", r.call("broken", [w.clone()]).unwrap_err());
    let (live, mb) = (Script::live(), memory().unwrap_or(0.0));
    for _ in 0..600 {
        r.call("broken", [w.clone()]).unwrap_err();
    }
    println!("600 failed ticks leave {} lists and texts and {} MB behind", Script::live() - live, megabytes(mb));
}

/// An hour of play at 60 ticks a second, with the last 8 states kept, as for rollback.
fn long() {
    let r = rules();
    let mut w = start(&r);
    let (mut kept, mut times) = (VecDeque::new(), vec![]);
    let hour = 216_000;
    for i in 1..=hour {
        let t = Instant::now();
        kept.push_back(w.clone());
        if kept.len() > 8 {
            kept.pop_front();
        }
        w = r.call("update", [w]).unwrap();
        times.push(t.elapsed().as_secs_f64() * 1e6);
        if [600, 3600, hour / 2, hour].contains(&i) {
            println!("after {:>4} s of play: {} MB, {} lists and texts", i / 60, megabytes(0.0), Script::live());
        }
    }
    times.sort_by(f64::total_cmp);
    println!("a tick of {UNITS} units: median {:.0} us, 99.9% {:.0} us, worst {:.0} us", times[hour / 2], times[hour * 999 / 1000], times[hour - 1]);
}

fn best(mut step: impl FnMut()) -> f64 {
    let time = |_| {
        let t = Instant::now();
        step();
        t.elapsed().as_secs_f64() * 1e3
    };
    (0..20).map(time).fold(f64::MAX, f64::min)
}
/// The loop that rules.koob has, in ordinary Rust.
fn gravity(all: &[[f32; 6]]) -> Vec<[f32; 6]> {
    let pulled = |a: &[f32; 6]| {
        let mut pull = [0f32; 3];
        for b in all {
            let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let far = d[0] * d[0] + d[1] * d[1] + d[2] * d[2] + 0.01;
            let f = 1.0 / (far * far.sqrt());
            (0..3).for_each(|k| pull[k] += d[k] * f);
        }
        std::array::from_fn(|k| if k < 3 { a[k] + a[k + 3] * 0.001 } else { a[k] + pull[k - 3] * 0.001 })
    };
    all.iter().map(pulled).collect()
}
/// The rules, in each way that this program can have them.
fn ways() -> Vec<(&'static str, Script)> {
    let mut all = vec![("built in", rules())];
    if Script::LIVE {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/rules");
        all.push(("loaded live", Script::load_with(folder, engine()).unwrap()));
    }
    all
}
fn cores() {
    let mut rust = rules().call("stars", [UNITS.into()]).unwrap().read::<[f32; 6]>("stars", "").unwrap();
    println!("Rust, one core: {:.1} ms a step", best(|| rust = gravity(&rust)));
    for (how, r) in ways() {
        let mut sky = r.call("stars", [UNITS.into()]).unwrap();
        println!("Koob, {how}: {:.1} ms a step", best(|| sky = r.call("gravity", [std::mem::replace(&mut sky, Value::Unit)]).unwrap()));
        assert!(sky.read::<[f32; 6]>("stars", "").unwrap() == rust, "the results differ");
    }
}

fn call() {
    let r = rules();
    let quick = r.quick::<i64, i64>("add").unwrap();
    let (mut n, mut v) = (0, Value::Int(0));
    let t = Instant::now();
    (0..1_000_000).for_each(|_| n = quick.call(n).unwrap());
    println!("a quick call: {:.0} ns", t.elapsed().as_secs_f64() * 1e3);
    let t = Instant::now();
    (0..1_000_000).for_each(|_| v = r.call("add", [std::mem::replace(&mut v, Value::Unit)]).unwrap());
    println!("a call: {:.0} ns", t.elapsed().as_secs_f64() * 1e3);
    assert_eq!((n, v.int()), (1_000_000, 1_000_000));
}

/// A function in Rust that panics while the rules call it.
fn panic() {
    let r = rules();
    println!("{:?}", r.call("ask", [(-1).into()]));
    println!("and the next call gives {:?}", r.call("ask", [4.into()]));
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("matches") => matches(),
        Some("fail") => fail(),
        Some("long") => long(),
        Some("cores") => cores(),
        Some("call") => call(),
        Some("state") => state::race(&ways()),
        Some("count") => state::count(std::env::args().skip(2)),
        Some("panic") => panic(),
        _ => println!("matches, fail, long, cores, call, state, count or panic"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    struct Count;
    thread_local! { static ALLOCS: Cell<usize> = const { Cell::new(0) }; }
    #[global_allocator]
    static HEAP: Count = Count;

    unsafe impl GlobalAlloc for Count {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            ALLOCS.set(ALLOCS.get() + 1);
            System.alloc(layout)
        }
        unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
            System.dealloc(p, layout)
        }
    }

    #[test]
    fn scalar_calls_need_no_allocation_after_setup() {
        for (how, s) in ways() {
            let quick = s.quick::<i64, i64>("add").unwrap();
            assert_eq!(s.call("add", [3.into()]).unwrap().int(), 4);
            let before = ALLOCS.get();
            let n = s.call("add", [4.into()]).unwrap().int();
            assert_eq!(quick.call(n).unwrap(), 6);
            assert_eq!(ALLOCS.get() - before, 0, "{how}");
            assert!(s.call("add", [i64::MAX.into()]).unwrap_err().contains("overflow"));
            assert!(s.call("add", [false.into()]).is_err());
        }
    }
}
