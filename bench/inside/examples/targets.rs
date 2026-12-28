//! cargo run --release --manifest-path bench/inside/Cargo.toml --features live --example targets
use koob::{Engine, Script};
use inside::{count, model::{Candidate, Unit}, replay};
use std::hint::black_box;
use std::time::Instant;

const N: usize = 200;
const K: usize = 12;
type Near = [[i64; K]; N];
type Targets = [i64; N];

struct Wave {
    units: Vec<Unit>,
    order: [usize; N],
    near: Near,
}

fn start(mut seed: u64) -> Wave {
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 32) as f64 / 4294967296.
    };
    let units = (0..N).map(|i| Unit {
        id: i as i64, team: i as i64 % 3, x: 500. * next(), y: 15. * next(),
        health: 100., velocity: next() - 0.5,
    }).collect();
    Wave { units, order: std::array::from_fn(|i| i), near: [[0; K]; N] }
}

type Rule<'a> = dyn Fn(&[Unit], &Near, &mut Targets) -> Result<(), String> + 'a;

impl Wave {
    // Units in a lane see six on either side, extending the window at the ends.
    fn tick(&mut self, rule: &Rule) -> Result<Targets, String> {
        for u in &mut self.units {
            u.x += u.velocity;
            if u.x < 0. || u.x > 500. { u.velocity = -u.velocity; }
        }
        self.order.sort_unstable_by(|&a, &b| self.units[a].x.total_cmp(&self.units[b].x));
        for (rank, &i) in self.order.iter().enumerate() {
            let first = rank.saturating_sub(K / 2).min(N - K - 1);
            self.near[i] = std::array::from_fn(|j| {
                let pos = first + j;
                self.order[pos + usize::from(pos >= rank)] as i64
            });
        }
        let mut targets = [-1; N];
        rule(&self.units, &self.near, &mut targets)?;
        for &id in &targets {
            if let Some(u) = self.units.get_mut(id as usize) {
                u.health -= 1.;
                if u.health <= 0. {
                    u.health = 100.;
                    u.team = (u.team + 1) % 3;
                }
            }
        }
        Ok(targets)
    }
}

fn rust(units: &[Unit], near: &Near, out: &mut Targets) -> Result<(), String> {
    for ((u, ids), target) in units.iter().zip(near).zip(out) {
        let mut score = 1e30;
        let mut best = -1;
        for &id in ids {
            let other = &units[id as usize];
            if u.team == other.team { continue }
            let dx = u.x - other.x;
            let dy = u.y - other.y;
            let cost = dx * dx + dy * dy + other.health;
            if cost < score {
                score = cost;
                best = other.id;
            }
        }
        *target = best;
    }
    Ok(())
}

fn packed(script: &Script) -> Result<Box<Rule<'static>>, String> {
    let call = script.quick::<(f64, f64, i64, &[Candidate]), i64>("packed")?;
    Ok(Box::new(move |units, near, out| {
        for ((u, ids), target) in units.iter().zip(near).zip(out) {
            let rows = ids.map(|id| {
                let v = &units[id as usize];
                Candidate { x: v.x, y: v.y, team: v.team, health: v.health, id: v.id }
            });
            *target = call.call((u.x, u.y, u.team, &rows))?;
        }
        Ok(())
    }))
}

fn bench(rules: &[(&str, &Rule)]) -> Result<(), String> {
    const TICKS: usize = 1000;
    let mut reference = start(1);
    let expected: Vec<_> = (0..TICKS).map(|_| reference.tick(&rust).unwrap()).collect();
    let perf = count::open();
    let mut results = vec![vec![]; rules.len()];
    for round in 0..7 {
        for j in 0..rules.len() {
            let i = (round + j) % rules.len();
            let (label, rule) = rules[i];
            let mut wave = start(1);
            if round == 0 {
                for (tick, want) in expected.iter().enumerate() {
                    assert_eq!(&wave.tick(rule)?, want, "{label} tick {tick}");
                }
                wave = start(1);
            }
            let cpu = count::cpu_ns();
            let before = count::read(&perf);
            let clock = Instant::now();
            for _ in 0..TICKS { black_box(wave.tick(rule)?); }
            let ns = clock.elapsed().as_nanos() as f64 / TICKS as f64;
            let ins = count::read(&perf).zip(before).map(|(a, b)| (a - b) / TICKS as u64);
            let cpu = count::cpu_ns().zip(cpu).map(|(a, b)| (a - b) as f64 / TICKS as f64);
            results[i].push((ns, ins, cpu));
        }
    }
    let (mut base, mut cpu_base) = (0., None);
    for ((label, _), times) in rules.iter().zip(&mut results) {
        times.sort_by(|a, b| a.0.total_cmp(&b.0));
        let ns = times[3].0;
        times.sort_by_key(|t| t.1);
        let ins = times[3].1;
        times.sort_by(|a, b| a.2.partial_cmp(&b.2).unwrap());
        let cpu = times[3].2;
        if base == 0. { base = ns; cpu_base = cpu; }
        print!("{label:14} {ns:8.0} ns/tick  {:.3}x", ns / base);
        if let (Some(ns), Some(base)) = (cpu, cpu_base) {
            print!("  {ns:8.0} CPU ns/tick  {:.3}x", ns / base);
        }
        println!("  {} instructions/tick", ins.map_or_else(|| "n/a".into(), |n| n.to_string()));
    }
    Ok(())
}

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1).peekable();
    if args.peek().is_some() {
        let mut path = std::path::PathBuf::from(PICK);
        let mut built = !Script::LIVE;
        let mut options = vec![];
        for flag in args {
            match flag.as_str() {
                "--built" => built = true,
                "--check" => {}
                "--help" => {
                    println!("Without arguments, benchmark. Use --check, --built or --rule=FILE to replay.");
                    options.push(flag);
                }
                _ if flag.starts_with("--rule=") => path = flag[7..].into(),
                _ => options.push(flag),
            }
        }
        if built && (options.iter().any(|s| s == "--watch") || path != std::path::Path::new(PICK)) {
            return Err("watching or replacing a rule requires --features live and no --built".into());
        }
        return replay::run(&path, &options, start, |s| s.tick(&rust).unwrap(),
            |path| if built { koob::built_rows!("pick", Unit) } else { koob::RowRule::load_for::<K>(path, "pick") },
            |rule, state| state.tick(&|units, near, out| rule.call(units, near, out)));
    }
    let built = packed(&Script::built(koob::built!("rules"), Engine::default())?)?;
    let live = Script::LIVE.then(|| packed(&Script::load(concat!(env!("OUT_DIR"), "/damage.koob"))?)).transpose()?;
    let mut rules: Vec<(&str, &Rule)> = vec![("Rust", &rust), ("built packed", &*built)];
    if let Some(live) = &live { rules.push(("live packed", &**live)); }
    let compiled = koob::built_rows!("pick", Unit)?;
    let batch = |units: &[Unit], near: &Near, out: &mut Targets| compiled.call(units, near, out);
    rules.push(("built rows", &batch));
    let loaded = Script::LIVE.then(|| koob::RowRule::<Unit>::load_for::<K>(PICK, "pick")).transpose()?;
    let live_batch = |units: &[Unit], near: &Near, out: &mut Targets| loaded.as_ref().unwrap().call(units, near, out);
    if loaded.is_some() { rules.push(("live rows", &live_batch)); }
    bench(&rules)
}

#[test]
fn offsets_and_declarations_come_from_the_host() {
    use koob::Row;
    #[derive(rows::Row)]
    struct Padded {
        flag: bool,
        #[row(skip)]
        _private: String,
        width: f32,
        r#move: i64,
    }
    let mut types = koob::Declarations::default();
    types.row::<Padded>().unwrap();
    types.row::<Padded>().unwrap();
    assert_eq!(types.source(), "type Padded = { flag: boolean, width: number, move: int }\n");
    assert_eq!(Padded::FIELDS[2].offset, std::mem::offset_of!(Padded, r#move));
    assert_eq!(Padded::FIELDS[1].kind, koob::Cell::Single);
}

const PICK: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/rules/pick.koob");

#[test]
fn bounds_and_recovery() {
    let mut rules = vec![koob::built_rows!("pick", Unit).unwrap()];
    if Script::LIVE { rules.push(koob::RowRule::load_for::<K>(PICK, "pick").unwrap()); }
    for mut rule in rules {
        let mut wave = start(1);
        for bad in [i64::MIN, -1, N as i64, i64::MAX] {
            assert!(rule.one(&wave.units, &[bad], 0).unwrap_err().contains("there is no item"));
            assert!(rule.one(&wave.units, &[], bad).is_err());
        }
        assert!(rule.one(&[], &[], 0).is_err());
        assert_eq!(rule.one(&wave.units, &[], 0).unwrap(), -1);
        rule.call::<0>(&[], &[], &mut []).unwrap();
        assert!(rule.call(&wave.units, &[[1]], &mut []).is_err());
        let mut out = [77; 3];
        let error = rule.call(&wave.units, &[[1], [-1], [0]], &mut out).unwrap_err();
        assert!(error.contains("item 1") && error.contains("pick.koob:"), "{error}");
        assert_eq!((out[0], out[2]), (1, 77));
        rule.limit = 0;
        assert!(rule.one(&wave.units, &[1], 0).is_err());
        // The hint is only an optimization. Check the two loops and
        // the straight-line path, including which error happens first.
        for width in 1..=2 * K {
            let mut ids = vec![1; width];
            rule.limit = width as i64 + 1;
            assert!(rule.one(&wave.units, &ids, 0).is_err());
            ids[0] = -1;
            assert!(rule.one(&wave.units, &ids, 0).unwrap_err().contains("there is no item"));
            rule.limit += 1;
            ids[0] = 1;
            assert_eq!(rule.one(&wave.units, &ids, 0).unwrap(), 1);
            for k in 0..width {
                ids[k] = i64::MAX;
                assert!(rule.one(&wave.units, &ids, 0).unwrap_err().contains("there is no item"));
                ids[k] = 1;
            }
        }
        rule.limit = 100;
        wave.units[1].id = 42;
        assert_eq!(rule.one(&wave.units, &[1], 0).unwrap(), 42);
        drop(wave);
        let next = start(4);
        assert_eq!(rule.one(&next.units, &[1], 0).unwrap(), 1);
    }
}

#[cfg(feature = "live")]
#[test]
fn rejected_while_compiling_the_rule() {
    let path = std::env::temp_dir().join(format!("reject-{}.{}", std::process::id(), koob::NAME));
    let run = |body: &str| {
        let source = format!("function count(a: Unit[]): int {{ return a.length }}\nfunction pick(a: Unit[], b: int[], i: int): int {{ {body} }}");
        std::fs::write(&path, source).unwrap();
        koob::RowRule::<Unit>::load(&path, "pick")
    };
    run("return a.length + b.length").unwrap();
    for body in [
        "a[i].id = 4; return i",
        "b.push(i); return i",
        "return count(a)",
        "return pick(a, b, i)",
        "const pair = { rows: a }; return pair.rows.length",
        "return a[i].velocity",
        "return a",
    ] {
        assert!(run(body).is_err(), "{body}");
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn both_slices_and_mixed_fields() {
    use inside::model::Sample;
    let mut rules = vec![koob::built_rows!("read", Sample).unwrap()];
    if Script::LIVE {
        rules.push(koob::RowRule::load(concat!(env!("CARGO_MANIFEST_DIR"), "/rules/read.koob"), "read").unwrap());
    }
    for rule in rules {
        let sample = |active, weight, id| Sample { active, label: format!("label {id}"), weight, id };
        for n in 1..64 {
            let rows = [
                sample(false, 9.5, 1),
                sample(true, 1.25, 2),
                sample(true, 1.5, n),
            ];
            let ids = [2, 0, 1];
            let mut out = [-9; 3];
            rule.call(&rows, &[ids; 3], &mut out).unwrap();
            assert_eq!(out, [n, -1, -1]);
            for bad in [i64::MIN, -1, 3, i64::MAX] {
                assert!(rule.one(&rows, &ids, bad).unwrap_err().contains("read.koob:2"));
                assert!(rule.one(&rows, &[bad], 0).unwrap_err().contains("read.koob:2"));
            }
            assert!(rule.one(&rows, &[], 0).is_err());
            assert_eq!(rule.one(&rows, &ids, 0).unwrap(), n);
            assert_eq!(rows[2].label, format!("label {n}"));
        }
    }
}

#[test]
fn concurrent_batches_have_independent_inputs_and_errors() {
    let mut rules = vec![koob::built_rows!("pick", Unit).unwrap()];
    if Script::LIVE { rules.push(koob::RowRule::load_for::<K>(PICK, "pick").unwrap()); }
    for rule in &rules {
        std::thread::scope(|scope| {
            for seed in 1..=4 {
                scope.spawn(move || {
                    let mut expected = start(seed);
                    let mut actual = start(seed);
                    for tick in 0..50 {
                        assert!(rule.one(&actual.units, &[-1], 0).is_err());
                        let want = expected.tick(&rust).unwrap();
                        let got = actual.tick(&|units, near, out| rule.call(units, near, out)).unwrap();
                        assert_eq!(got, want, "seed {seed}, tick {tick}");
                    }
                });
            }
        });
    }
}

// The live compiler emits native loads that AddressSanitizer cannot see.
// Put each end of each slice against an inaccessible page. A trap from
// the guard page is a failure here, even if the host catches the signal.
#[cfg(target_os = "linux")]
#[test]
fn guard_pages() {
    use inside::model::Sample;
    use libc::{mmap, mprotect, munmap, MAP_ANONYMOUS, MAP_FAILED, MAP_PRIVATE, PROT_NONE, PROT_READ, PROT_WRITE};

    struct Edge<T> {
        base: *mut libc::c_void,
        size: usize,
        item: *mut T,
    }
    impl<T> Edge<T> {
        fn new(value: T, right: bool) -> Self {
            let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
            assert!(page > 0 && size_of::<T>() <= page as usize);
            let page = page as usize;
            assert_eq!(page % align_of::<T>(), 0);
            // Only the middle page is writable. Place one whole aligned T
            // at its left or right edge, then lend only a shared slice.
            unsafe {
                let base = mmap(std::ptr::null_mut(), page * 3, PROT_NONE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
                assert_ne!(base, MAP_FAILED);
                let start = base.cast::<u8>().add(page);
                assert_eq!(mprotect(start.cast(), page, PROT_READ | PROT_WRITE), 0);
                let item = start.add(if right { page - size_of::<T>() } else { 0 }).cast::<T>();
                item.write(value);
                Self { base, size: page * 3, item }
            }
        }
        fn slice(&self) -> &[T] {
            unsafe { std::slice::from_raw_parts(self.item, 1) }
        }
    }
    impl<T> Drop for Edge<T> {
        fn drop(&mut self) {
            unsafe {
                self.item.drop_in_place();
                assert_eq!(munmap(self.base, self.size), 0);
            }
        }
    }

    let mut rules = vec![koob::built_rows!("read", Sample).unwrap()];
    if Script::LIVE {
        rules.push(koob::RowRule::load(concat!(env!("CARGO_MANIFEST_DIR"), "/rules/read.koob"), "read").unwrap());
    }
    for rule in rules {
        for bad in [-1, 1] {
            let rows = Edge::new(Sample { active: true, weight: 4., id: 75, label: "private".into() }, bad == 1);
            let ids = Edge::new(0, bad == 1);
            assert_eq!(rule.one(rows.slice(), ids.slice(), 0).unwrap(), 75);
            assert!(rule.one(rows.slice(), ids.slice(), bad).unwrap_err().contains("there is no item"));
            assert!(rule.one(rows.slice(), &[bad], 0).unwrap_err().contains("there is no item"));
        }
    }
}
