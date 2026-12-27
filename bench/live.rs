//! Time real saves, including rebinding an already running Rust host.
//! Build with bench/live.sh. Pass workload names to run just those pairs.
use koob::{Script, NAME};
use std::hint::black_box;
use std::time::{Duration, Instant};
use std::{env, fs, path::Path};

#[path = "gap/projectiles.rs"] mod projectiles;
#[path = "gap/shop.rs"] mod shop;
#[path = "gap/particles.rs"] mod particles;
#[path = "gap/fight.rs"] mod fight;
#[path = "gap/path.rs"] mod path;

#[cfg(lobby)]
mod seats {
    include!(concat!(env!("PARTS_ROOT"), "/bench/parts/lobby.rs"));
}

const SEEDS: usize = 48;

// A save takes wall time, including scheduler delays. For throughput on
// Linux, time the foreground thread like the single-thread work in gap.py.
#[cfg(target_os = "linux")]
fn cpu_clock(id: i32) -> Duration {
    use std::ffi::c_long;
    extern "C" {
        fn clock_gettime(clock: i32, out: *mut [c_long; 2]) -> i32;
    }
    let mut stamp = [0; 2];
    assert_eq!(unsafe { clock_gettime(id, &mut stamp) }, 0);
    Duration::new(stamp[0] as u64, stamp[1] as u32)
}

#[cfg(target_os = "linux")]
fn clock() -> Duration {
    cpu_clock(3) // CLOCK_THREAD_CPUTIME_ID
}

#[cfg(not(target_os = "linux"))]
fn clock() -> Duration {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed()
}

fn batch(run: &impl Fn(i64) -> i64, answers: &[i64]) -> f64 {
    let mut got = [0; SEEDS];
    let start = clock();
    for (k, value) in got.iter_mut().enumerate() {
        *value = run(black_box(k as i64 + 1));
    }
    let elapsed = clock() - start;
    assert_eq!(got, answers);
    elapsed.as_secs_f64() * 1e6 / SEEDS as f64
}

fn median(run: &impl Fn(i64) -> i64, answers: &[i64]) -> f64 {
    let mut samples: [_; 5] = std::array::from_fn(|_| batch(run, answers));
    samples.sort_by(f64::total_cmp);
    samples[2]
}

// Stress the time to the first answer separately. Call each version just
// once, so no version starts the background compiler during these saves.
#[cfg(target_os = "linux")]
fn saves(file: &Path, name: &str, rust: fn(i64) -> i64, source: &str, entry: &str, n: usize) {
    assert!(n > 0);
    fs::write(file, source).unwrap();
    let mut script = Script::load(file).unwrap();
    let expected = rust(1);
    let mut samples = Vec::new();
    for i in 1..=n {
        let changed = source.replacen("  return ", &format!("  return {i} + "), 1);
        let start = Instant::now();
        let cpu = cpu_clock(2); // CLOCK_PROCESS_CPUTIME_ID includes the JIT threads.
        fs::write(file, changed).unwrap();
        assert!(script.reload().unwrap());
        let quick = script.quick::<i64, i64>(entry).unwrap();
        assert_eq!(quick.call(1).unwrap(), expected + i as i64);
        samples.push((start.elapsed(), cpu_clock(2) - cpu));
    }
    samples.sort_unstable();
    let slow = samples.iter().filter(|t| t.0 >= Duration::from_millis(100)).count();
    let ms = |t: Duration| t.as_secs_f64() * 1e3;
    let (max, cpu) = samples[n - 1];
    println!("{name:<12} {:8.2} {:8.2} {:8.2} {:8.2} {slow:>7}/{n}",
        ms(samples[(n - 1) / 2].0), ms(samples[(95 * n).div_ceil(100) - 1].0), ms(max), ms(cpu));
}

fn measure(file: &Path, name: &str, rust: fn(i64) -> i64, source: String, entry: &str) {
    let changed = source.replacen("  return ", "  return 1 + ", 1);
    assert_ne!(changed, source);
    let answers: Vec<_> = (1..=SEEDS as i64).map(rust).collect();
    fs::write(file, source).unwrap();
    let mut script = Script::load(file).unwrap();
    let old = script.quick::<i64, i64>(entry).unwrap();
    assert_eq!(old.call(1).unwrap(), answers[0]);
    let expected: Vec<_> = answers.iter().map(|v| v + 1).collect();

    let save = Instant::now();
    fs::write(file, &changed).unwrap();
    assert!(script.reload().unwrap());
    let quick = script.quick::<i64, i64>(entry).unwrap();
    let run = |seed| quick.call(seed).unwrap();
    assert_eq!(run(1), expected[0]);
    let first = save.elapsed().as_secs_f64() * 1e3;
    let times = [100, 1000, 5000].map(|ms| {
        if save.elapsed() >= Duration::from_millis(ms) {
            eprintln!("{name} missed the {ms} ms checkpoint. Next batch starts at {:.2} ms.", save.elapsed().as_secs_f64() * 1e3);
        }
        let mut i = 0;
        while save.elapsed() < Duration::from_millis(ms) {
            assert_eq!(run(i as i64 + 1), expected[i]);
            i = (i + 1) % SEEDS;
        }
        (median(&run, &expected), median(&rust, &answers))
    });

    let unrelated = format!("function revision(n: int): int {{ return n + 1 }}\n{changed}");
    let save = Instant::now();
    fs::write(file, unrelated).unwrap();
    assert!(script.reload().unwrap());
    let next = script.quick::<i64, i64>(entry).unwrap();
    assert_eq!(next.call(1).unwrap(), expected[0]);
    let second = save.elapsed().as_secs_f64() * 1e3;
    let reused = batch(&|seed| next.call(seed).unwrap(), &expected);
    assert_eq!(old.call(1).unwrap(), answers[0]);
    print!("{name:<12} {first:8.2}");
    for (live, reference) in times {
        print!("  {live:8.2} {reference:8.2} {:5.2}x", live / reference);
    }
    println!("  {second:8.2} {reused:9.2}");
}

fn main() {
    let workloads: &[(&str, fn(i64) -> i64)] = &[
        ("projectiles", projectiles::run), ("shop", shop::run), ("particles", particles::run),
        ("fight", fight::run), ("path", path::run),
        #[cfg(lobby)]
        ("lobby", seats::lobby),
    ];
    let names: Vec<_> = env::args().skip(1).collect();
    assert!(names.iter().all(|n| workloads.iter().any(|(name, _)| n == name)));
    #[cfg(lobby)]
    let parent = Path::new(env!("PARTS_ROOT")).join("bench");
    #[cfg(not(lobby))]
    let parent = env::temp_dir();
    let dir = parent.join(format!("{NAME}-live-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let file = dir.join(format!("main.{NAME}"));
    #[cfg(target_os = "linux")]
    let repeat = env::var("SAVES").ok().map(|s| s.parse::<usize>().unwrap());
    #[cfg(not(target_os = "linux"))]
    let repeat: Option<usize> = None;
    if repeat.is_some() {
        println!("Wall ms to the first answer. Process CPU ms for the slowest save.");
        println!("workload       median      p95      max  CPU@max   ≥100ms");
    } else {
        println!("Save and edit in wall ms. Calls in {} µs per seed.", if cfg!(target_os = "linux") { "thread CPU" } else { "wall" });
        println!("workload      save ms   0.1s µs  Rust µs  ratio     1s µs  Rust µs  ratio     5s µs  Rust µs  ratio   edit ms  reuse µs");
    }
    for &(name, rust) in workloads {
        if names.is_empty() || names.iter().any(|n| n == name) {
            let (folder, entry) = if name == "lobby" {
                (dir.parent().unwrap().join("parts"), "lobby")
            } else {
                ("bench/gap".into(), "run")
            };
            let source = fs::read_to_string(folder.join(format!("{name}.{NAME}"))).unwrap();
            #[cfg(target_os = "linux")]
            if let Some(n) = repeat {
                saves(&file, name, rust, &source, entry, n);
                continue;
            }
            measure(&file, name, rust, source, entry);
        }
    }
    fs::remove_file(file).unwrap();
    fs::remove_dir(dir).unwrap();
}
