//! Scripts on many threads at once: random calls, some of which fail, reloads, functions in Rust
//! that call another script or panic, and values that live longer than their script. Each thread
//! has to get the same as when all of it runs on one thread, and nothing may be left in memory.
//!
//!     cargo run --release --features live --manifest-path tests/built/Cargo.toml --bin threads [SEED] [JOBS]
use koob::{built, Engine, Script, UncheckedCase, Value};
use std::fmt::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Barrier, Mutex};

struct Random(u64);
impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

fn plain() -> Engine {
    let mut e = Engine::default();
    e.give("raycast", |(from, _, length): ([f32; 3], [f32; 3], f64)| length - from[0] as f64 / 3.0);
    e.give("say", |(what, loud): (String, bool)| if loud { what.to_uppercase() } else { what });
    e
}
fn parts(mut e: Engine) -> Script {
    e.give("facing", |s: UncheckedCase| s);
    Script::built(built!("parts"), e).unwrap()
}
thread_local! {
    static INNER: Script = parts(plain());
}
/// Now and then, this uses another script, whose call fails or not, and sometimes it panics.
fn nested() -> Engine {
    let mut e = plain();
    e.give("raycast", |(from, _, length): ([f32; 3], [f32; 3], f64)| {
        let odd = from[0].to_bits() % 64;
        if odd < 6 {
            INNER.with(|s| {
                let w = s.call("start", []).unwrap();
                assert!(s.call("share", [1.into(), 0.into()]).unwrap_err().contains("division by zero"));
                assert!(s.call("key", [w.clone()]).is_err());
                if odd == 5 {
                    let _held = s.call("update", [w, 0.5.into()]).unwrap();
                    panic!("a mistake in Rust");
                }
                length + s.call("share", [7.into(), 2.into()]).unwrap().int() as f64
            })
        } else {
            length - from[0] as f64 / 3.0
        }
    });
    e
}

const OLD: &str = "type Unit = { id: int, at: number, tags: string[] }
type World = { tick: int, units: Unit[], by: Record<string, int> }
function start(): World { return { tick: 0, units: [], by: {} } }
function update(w: World): World {
  w.tick++
  w.units.push({ id: w.tick, at: 0.5, tags: [`t${w.tick}`] })
  for (const u of w.units) { u.at += u.id * 0.25; if (u.at > 9) u.tags.push(`${u.at}`) }
  if (w.units.length > 9) w.units.shift()
  w.by[`k${w.tick % 5}`] = w.units.length
  return w
}
function broken(w: World): int { const next = update(w); return next.units[next.units.length].id }
";

/// What one thread does. All it says depends on the seed alone.
fn job(seed: u64) -> (String, Vec<Value>) {
    let (mut r, mut out) = (Random(seed), String::new());
    let mut s = parts(if seed % 2 == 0 { nested() } else { plain() });
    let other = parts(plain());
    let mut states = vec![s.call("start", []).unwrap()];
    let folder = std::env::temp_dir().join(format!("threads-{}-{seed}-{:?}", std::process::id(), std::thread::current().id()));
    let file = folder.join("rules.koob");
    let mut live = Script::LIVE.then(|| {
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(&file, OLD).unwrap();
        let s = Script::load(&folder).unwrap();
        let w = s.call("start", []).unwrap();
        (s, w, 0)
    });
    for _ in 0..300 {
        let i = r.below(states.len() as u64) as usize;
        match r.below(10) {
            0..=3 => {
                let w = if r.below(2) == 0 { states[i].clone() } else { states.swap_remove(i) };
                let failing = r.below(3) == 0;
                s.limit = if failing { r.below(2000) as i64 } else { 100_000_000 };
                match s.call("update", [w, 0.05.into()]) {
                    Ok(w) => {
                        write!(out, "{:x} ", w.hash()).unwrap();
                        states.push(w);
                    }
                    Err(e) => write!(out, "{e} ").unwrap(),
                }
                s.limit = 100_000_000;
            }
            4 => {
                states[i].set("rats.3.name", format!("rat {}", r.below(1000)).as_str()).unwrap();
                write!(out, "{:?} ", states[i].get("rats.3").unwrap()).unwrap();
            }
            5 => write!(out, "{:?} ", s.call("wrong", [5.into()])).unwrap(),
            6 => {
                // The thread sanitizer crashes itself when more than 65,536 functions call each other.
                // Each of these calls takes 64 bytes of a stack of 2 MB. This many leave room, but not if a call takes 16 bytes more.
                let checked = std::env::var_os("CHECKED").is_some();
                s.limit = if checked { 25_000 } else { s.limit };
                let e = s.call("deep", [0.into()]).unwrap_err();
                assert!(e.contains(if checked { "took too long" } else { "ran out of stack" }), "{e}");
                s.limit = 100_000_000;
            }
            // A value of another script is a mistake here, and `adopt` brings it over.
            7 => {
                assert!(other.call("key", [states[i].clone()]).unwrap_err().contains("adopt"));
                let w = other.adopt(&states[i]).unwrap();
                assert_eq!(w.hash(), states[i].hash());
                states.push(s.adopt(&other.call("update", [w, 0.05.into()]).unwrap()).unwrap());
            }
            // A new script, while values of the old one go on.
            8 => {
                let new = parts(if r.below(2) == 0 { nested() } else { plain() });
                states.iter_mut().filter(|_| r.below(3) > 0).for_each(|w| *w = new.adopt(w).unwrap());
                states.iter_mut().for_each(|w| if new.call("key", [w.clone()]).unwrap_err().contains("adopt") { *w = new.adopt(w).unwrap() });
                s = new;
            }
            _ => {
                if let Some((s, w, version)) = &mut live {
                    for _ in 0..r.below(20) {
                        *w = s.call("update", [w.clone()]).unwrap();
                        assert!(s.call("broken", [w.clone()]).unwrap_err().contains("there is no item"));
                    }
                    let kept = w.clone();
                    *version += 1;
                    // The new code has another length each time, so the change is seen at once.
                    let more = format!("{OLD}{}", "// more\n".repeat(*version));
                    std::fs::write(&file, more.replace("{ id: int,", if *version % 2 == 1 { "{ hp: int, id: int," } else { "{ id: int," }).replace("push({ id", if *version % 2 == 1 { "push({ hp: 1, id" } else { "push({ id" })).unwrap();
                    assert!(s.reload().unwrap());
                    *w = s.adopt(w).unwrap();
                    assert_eq!(kept.get("tick").unwrap().int(), w.get("tick").unwrap().int());
                }
            }
        }
        if states.is_empty() || states.len() > 6 {
            states.truncate(5);
            states.push(s.call("start", []).unwrap());
        }
    }
    if let Some((_, w, _)) = &live {
        // This differs between programs with and without the compiler, but not between threads.
        write!(out, "{w:?}").unwrap();
        states.push(w.clone());
        std::fs::remove_dir_all(&folder).unwrap();
    }
    // These live longer than all scripts here.
    (out, states)
}

/// All threads use the same two scripts, and the same values.
fn shared(seed: u64) {
    let both = [parts(plain()), parts(plain())];
    let states = both.each_ref().map(|s| s.call("start", []).unwrap());
    let hashes = states.each_ref().map(|w| w.hash());
    let lists = both.each_ref().map(|s| s.list(&[2i64, 3, 5, 7]).unwrap());
    let pick = both.each_ref().map(|s| s.quick::<(&Value, i64), i64>("pick").unwrap());
    let share = both.each_ref().map(|s| s.batch::<[i64; 2], i64>("share").unwrap());
    let want = both[0].call("update", [states[0].clone(), 0.1.into()]).unwrap().hash();
    std::thread::scope(|scope| {
        for t in 0..8 {
            let (both, states) = (&both, &states);
            let (lists, pick, share) = (&lists, &pick, &share);
            scope.spawn(move || {
                let mut r = Random(seed + t);
                for _ in 0..400 {
                    let a = r.below(2) as usize;
                    // Rust holds an unlocked slice while another thread can fail,
                    // sweep the heap or change a snapshot of the very same list.
                    let view = lists[a].as_slice();
                    let mut own = lists[a].value().clone().into_list::<i64>().unwrap();
                    own.as_mut_slice().unwrap()[2] = 100 + t as i64;
                    assert_eq!(pick[a].call((own.value(), 2)).unwrap(), 100 + t as i64);
                    assert_eq!(pick[a].call((lists[a].value(), 2)).unwrap(), 5);
                    let mut out = [0; 2];
                    assert!(share[a].call(&[[7, 2], [1, 0]], &mut out).is_err());
                    assert_eq!(out[0], 3);
                    assert_eq!(view, [2, 3, 5, 7]);
                    match r.below(5) {
                        // In both directions at once.
                        0 | 1 => assert_eq!(both[a].adopt(&states[1 - a]).unwrap().hash(), hashes[a]),
                        2 => assert!(both[a].call("key", [states[1 - a].clone()]).unwrap_err().contains("adopt")),
                        3 => assert_eq!(both[a].call("update", [states[a].clone(), 0.1.into()]).unwrap().hash(), want),
                        _ => assert!(both[a].call("key", [states[a].clone()]).is_err() && states[a].clone() == states[a]),
                    }
                }
            });
        }
    });
    assert_eq!(states.each_ref().map(|w| w.hash()), hashes);
}

fn main() {
    let number = |i: usize, or: u64| std::env::args().nth(i).map_or(or, |a| a.parse().unwrap());
    let (seed, jobs) = (number(1, 1), number(2, 40));
    std::panic::set_hook(Box::new(|p| {
        // The functions in Rust that panic on purpose don't need to say so.
        if !p.to_string().contains("a mistake in Rust") {
            eprintln!("{p}");
        }
    }));
    let alone: Vec<String> = (seed..seed + jobs).map(|k| job(k).0).collect();
    let threads = 8;
    let (next, kept, ready) = (AtomicU64::new(seed), Mutex::new(vec![]), Barrier::new(threads));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                ready.wait();
                loop {
                    let k = next.fetch_add(1, Ordering::Relaxed);
                    if k >= seed + jobs {
                        return;
                    }
                    let (out, states) = job(k);
                    assert!(out == alone[(k - seed) as usize], "job {k} isn't the same on several threads");
                    // Another thread drops these, or this one drops those of another.
                    kept.lock().unwrap().push(states);
                    if k % 3 == 0 {
                        let old = kept.lock().unwrap().swap_remove(0);
                        drop(old);
                    }
                }
            });
        }
    });
    drop(kept);
    shared(seed);
    INNER.with(|s| assert!(s.call("share", [7.into(), 2.into()]).is_ok()));
    assert_eq!(Script::live(), 0);
    let failed: usize = alone.iter().map(|s| s.matches("took too long").count()).sum();
    let panics: usize = alone.iter().map(|s| s.matches("around this one failed").count()).sum();
    assert!(failed > 0 && panics > 0, "{failed} {panics}");
    println!("{jobs} jobs did the same on {threads} threads as on one. {failed} calls had to stop, and {panics} functions in Rust panicked");
}
