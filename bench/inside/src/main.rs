//! A Rust host keeps the simulation and moves one damage rule into Koob.
//! cargo run --release --manifest-path bench/inside/Cargo.toml --features live
use inside::count;
use koob::{Engine, Script, Value};
use std::hint::black_box;
use std::time::Instant;

use inside::model::Source;

fn damage(all: &[Source], x: f64, y: f64) -> f64 {
    all.iter().map(|s| {
        let dx = s.x - x;
        let dy = s.y - y;
        s.power / (s.radius + (dx * dx + dy * dy).sqrt())
    }).sum()
}

fn sources(kib: usize) -> Vec<Source> {
    (0..kib * 1024 / size_of::<Source>()).map(|i| Source {
        x: (i * 7 % 233) as f64, y: (i * 11 % 89) as f64,
        power: (1 + i % 19) as f64, radius: (1 + i % 5) as f64,
    }).collect()
}

struct Meter(Option<std::fs::File>);
impl Meter {
    fn run<T>(&self, label: &str, rounds: usize, f: impl FnMut(usize) -> T) {
        self.rows(label, rounds, 1, f)
    }
    fn rows<T>(&self, label: &str, rounds: usize, rows: usize, mut f: impl FnMut(usize) -> T) {
        let mut times = vec![];
        let mut counts = vec![];
        for _ in 0..7 {
            let start = count::read(&self.0);
            let t = Instant::now();
            for i in 0..rounds {
                black_box(f(black_box(i)));
            }
            let ns = t.elapsed().as_nanos();
            if let Some(end) = count::read(&self.0) {
                counts.push(end - start.unwrap());
            }
            times.push(ns);
        }
        times.sort_unstable();
        counts.sort_unstable();
        print!("{label:26} {:10.1} ns", times[3] as f64 / (rows * rounds) as f64);
        if !counts.is_empty() {
            print!(" {:11.1} instructions", counts[3] as f64 / (rows * rounds) as f64);
        }
        println!();
    }
}

fn compare(m: &Meter, script: &Script, kib: usize) -> Result<(), String> {
    let all = sources(kib);
    let n = all.len();
    let rounds = 2_000_000 / n;
    let mut resident = script.list(&all)?;
    let state = resident.value();
    let power = script.quick::<(&[Source], i64), f64>("power")?;
    let rule = script.quick::<(Value, f64, f64), f64>("damage")?;
    let shared = script.quick::<(&Value, i64), f64>("power")?;
    let borrowed = script.quick::<(&Value, f64, f64), f64>("damage")?;
    let view = state.slice::<Source>("")?;
    assert_eq!(view, all);
    assert_eq!(state.read::<Source>("", "")?, all);
    // A bad index returns an error. The next call and the borrowed view still work.
    assert!(shared.call((state, n as i64)).unwrap_err().contains("there is no item"));
    assert_eq!(view, all);
    for i in 0..32 {
        assert_eq!(power.call((&all, i))?, all[i as usize].power);
        assert_eq!(shared.call((state, i))?, all[i as usize].power);
        let x = i as f64;
        assert_eq!(borrowed.call((state, x, 2.0))?, damage(&all, x, 2.0));
        assert_eq!(rule.call((state.clone(), x, 2.0))?, damage(&all, x, 2.0));
    }
    println!("{kib} KiB, {n} sources");
    m.run("Rust slice + index", 500_000, |i| black_box(&all)[i % n].power);
    m.run("Rust slice into Koob", rounds, |i| power.call((&all, (i % n) as i64)).unwrap());
    m.run("resident + index", 100_000, |i| shared.call((state, (i % n) as i64)).unwrap());
    m.run("look up slice", 10_000, |_| state.slice::<Source>("").unwrap());
    m.run("reuse slice + index", 500_000, |i| black_box(view)[i % n].power);
    m.run("typed list + index", 500_000, |i| black_box(&resident).as_slice()[i % n].power);
    m.run("read back to Vec", rounds, |_| state.read::<Source>("", "").unwrap());
    m.run("Rust damage", rounds, |i| damage(&all, (i % 32) as f64, 2.0));
    m.run("damage with borrow", rounds, |i| borrowed.call((state, (i % 32) as f64, 2.0)).unwrap());
    m.run("damage with clone", rounds, |i| rule.call((state.clone(), (i % 32) as f64, 2.0)).unwrap());
    // Change a different item each tick, then let the rule see the change.
    let mut rust = all.clone();
    m.run("Rust update", 100_000, |i| {
        let item = &mut rust[i % n];
        item.power += 1.0;
        item.power
    });
    m.run("typed list update", 100_000, |i| {
        let item = &mut resident.as_mut_slice().unwrap()[i % n];
        item.power += 1.0;
        item.power
    });
    assert_eq!(resident.as_slice(), rust);
    assert_eq!(borrowed.call((resident.value(), 1., 2.))?, damage(&rust, 1., 2.));
    Ok(())
}

fn bench(m: &Meter, label: &str, s: &Script) -> Result<(), String> {
    println!("{label}");
    let tick = s.quick::<i64, i64>("tick")?;
    assert_eq!(tick.call(7)?, 8);
    assert_eq!(s.call("tick", [7.into()])?.int(), 8);
    m.run("Rust tick", 500_000, |i| i as i64 + 1);
    m.run("quick tick", 500_000, |i| tick.call(i as i64).unwrap());
    m.run("dynamic tick", 100_000, |i| s.call("tick", [(i as i64).into()]).unwrap().int());
    // Compare the same increment on independent rows, including input loads
    // and output stores in all three loops. Print the cost per row.
    let batch = s.batch::<i64, i64>("tick")?;
    let input: Vec<i64> = (0..1024).collect();
    let mut rust = vec![0; input.len()];
    let mut single = rust.clone();
    let mut many = rust.clone();
    m.rows("Rust tick in loop", 2000, input.len(), |_| {
        for (y, x) in rust.iter_mut().zip(black_box(&input)) { *y = x + 1; }
        black_box(&rust);
    });
    m.rows("quick tick in loop", 2000, input.len(), |_| {
        for (y, &x) in single.iter_mut().zip(black_box(&input)) { *y = tick.call(x).unwrap(); }
        black_box(&single);
    });
    m.rows("batch tick in loop", 2000, input.len(), |_| {
        batch.call(black_box(&input), &mut many).unwrap();
        black_box(&many);
    });
    assert_eq!(rust, single);
    assert_eq!(rust, many);
    compare(m, s, 2)?;
    compare(m, s, 200)
}

// Save a changed rule while the old one is running. Reject a bad edit without
// losing either the old rule or the world. No files in the checkout change.
fn edit(m: &Meter, kib: usize) -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("inside-{kib}-{}", std::process::id()));
    std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let file = dir.join(format!("damage.{}", koob::NAME));
    let save = |source: &str| std::fs::write(&file, source).map_err(|e| e.to_string());
    let original = include_str!(concat!(env!("OUT_DIR"), "/damage.koob"));
    let changed = original.replace("SCALE = 1.0", "SCALE = 2.0");
    save(original)?;
    let mut live = Script::load(&dir)?;
    let all = sources(kib);
    let mut state = live.list(&all)?;
    let bind = |s: &Script| s.quick::<(&Value, f64, f64), f64>("damage");
    let expected = damage(&all, 1., 2.);
    let old = bind(&live)?;
    save("function incomplete(")?;
    assert!(live.reload().is_err());
    assert_eq!(bind(&live)?.call((state.value(), 1., 2.))?, expected);
    let mut double = false;
    m.run(&format!("edit to answer, {kib} KiB"), 1, |_| {
        double = !double;
        save(if double { &changed } else { original }).unwrap();
        let (next, result) = live.reload_with(|s| {
            let next = s.adopt(state.value())?.into_list::<Source>()?;
            let result = bind(s)?.call((next.value(), 1., 2.))?;
            Ok((next, result))
        }).unwrap().unwrap();
        state = next;
        assert_eq!(result, if double { expected * 2. } else { expected });
    });
    // A stale handle still belongs to the previous version.
    assert!(old.call((state.value(), 1., 2.)).is_err());
    std::fs::remove_dir_all(dir).map_err(|e| e.to_string())
}

// Use the very same Rust allocation, warm both heaps, then vary only
// call order and the start of the input. "power" reads one number.
fn transfer(m: &Meter, pair: [(&str, &Script); 2]) -> Result<(), String> {
    let [a, b] = pair.map(|(_, s)| s.quick::<(&[Source], i64), f64>("power"));
    let calls = [a?, b?];
    let all = sources(201);
    for n in [12, 64, 6400] {
        for shift in [0, 1] {
            let input = &all[shift..shift + n];
            for call in &calls {
                assert_eq!(call.call((input, 0))?, input[0].power);
            }
            for i in [0, 1, 1, 0] {
                let name = pair[i].0;
                m.run(&format!("{name} {n} rows +{shift}"), 8_000_000 / n, |k| {
                    calls[i].call((input, (k % n) as i64)).unwrap()
                });
            }
        }
    }
    Ok(())
}

fn main() -> Result<(), String> {
    let m = Meter(count::open());
    let built = Script::built(koob::built!("rules"), Engine::default())?;
    // Reverse the order to distinguish a slow first measurement from a
    // difference between backends. Always bind both before either timer.
    if Script::LIVE {
        let live = Script::load(concat!(env!("OUT_DIR"), "/damage.koob"))?;
        let mut pair = [("built", &built), ("live", &live)];
        if std::env::args().any(|a| a == "--live-first") { pair.reverse(); }
        if std::env::args().any(|a| a == "--transfer") { return transfer(&m, pair); }
        for (label, script) in pair { bench(&m, label, script)?; }
        edit(&m, 2)?;
        edit(&m, 200)?;
    } else {
        bench(&m, "built", &built)?;
    }
    Ok(())
}
