// Each measurement produces all margins, in seed order.
mod contest;
#[cfg(target_os = "linux")]
mod count;
mod spirv;
mod vulkan;
use koob::{built, Engine, Script};
use rayon::prelude::*;
use std::time::Instant;

const MATCHES: usize = 10_000;
const CONTEST: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/contest.koob");
const RULES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/rules.koob");

fn roll(mut x: i64) -> i64 {
    x = (x ^ (x << 13)) & 0xffffffff;
    x ^= x >> 17;
    (x ^ (x << 5)) & 0xffffffff
}

fn rust(seed: i64) -> i64 {
    let scores = [0, 0, 4, 7];
    let (mut seed, mut margin, mut streak) = (roll(seed), 0, 0);
    for _ in 0..64 {
        let points = scores[(seed & 3) as usize];
        if points > 0 {
            streak += 1;
            if streak >= 3 {
                margin += 1;
            }
        } else {
            streak = 0;
        }
        margin += points - 3;
        seed = roll(seed);
    }
    margin
}

fn fill(out: &mut [i64], first: usize, play: impl Fn(i64) -> i64) {
    for (i, value) in out.iter_mut().enumerate() {
        *value = play((first + i + 1) as i64);
    }
}

fn verify(label: &str, got: &[i64], expected: &[i64]) {
    verify_range(label, got, expected, 0)
}

fn verify_range(label: &str, got: &[i64], expected: &[i64], offset: usize) {
    assert_eq!(got.len(), expected.len());
    for (i, (a, b)) in got.iter().zip(expected).enumerate() {
        assert_eq!(a, b, "{label} seed {}", offset + i + 1);
    }
}

fn measure(label: &str, expected: &[i64], time: bool, mut run: impl FnMut(&mut [i64])) {
    let mut out = vec![i64::MIN; MATCHES];
    run(&mut out);
    verify(label, &out, expected);
    if time {
        let mut samples = Vec::new();
        for _ in 0..51 {
            out.fill(i64::MIN);
            let start = Instant::now();
            run(&mut out);
            samples.push(start.elapsed());
            verify(label, &out, expected);
        }
        samples.sort();
        println!("{label} median {:.1} us", samples[25].as_secs_f64() * 1e6);
    } else {
        println!("{label} checked");
    }
}

fn cpu<T: Sync>(name: &str, expected: &[i64], time: bool, make: impl Fn() -> T, play: impl Fn(&T, i64) -> i64 + Sync) {
    let n = rayon::current_num_threads().min(MATCHES);
    let size = MATCHES.div_ceil(n);
    // An edit needs just one script to answer a question. Do not charge it
    // for compiling a separate live script for every parallel chunk.
    let initial = time.then(Instant::now);
    let first = make();
    if let Some(start) = initial {
        let mut out = vec![i64::MIN; MATCHES];
        fill(&mut out, 0, |s| play(&first, s));
        let elapsed = start.elapsed();
        verify(name, &out, expected);
        println!(
            "{name} load and first serial batch {:.2} ms",
            elapsed.as_secs_f64() * 1e3
        );
    }
    let workers: Vec<_> = std::iter::once(first).chain((1..n).map(|_| make())).collect();
    let one = |out: &mut [i64]| fill(out, 0, |s| play(&workers[0], s));
    let chunk = |i: usize, out: &mut [i64]| fill(out, i * size, |s| play(&workers[i], s));
    measure(&format!("{name} 1"), expected, time, one);
    measure(&format!("{name} {n}"), expected, time, |out| {
        out.par_chunks_mut(size)
            .enumerate()
            .for_each(|(i, part)| chunk(i, part));
    });
    #[cfg(target_os = "linux")]
    if std::env::args().any(|a| a == "--count") {
        let mut out = vec![i64::MIN; MATCHES];
        let count = count::instructions(|| one(&mut out)).expect("Linux user instructions counter");
        verify(name, &out, expected);
        println!("{name} {count} instructions for one serial batch");
        out.fill(i64::MIN);
        let total: u64 = out
            .par_chunks_mut(size)
            .enumerate()
            .map(|(i, part)| count::instructions(|| chunk(i, part)).expect("Linux worker instructions counter"))
            .sum();
        verify(name, &out, expected);
        println!("{name} {total} instructions summed across {n} chunks");
    }
}

fn report(expected: &[i64]) {
    let wins = expected.iter().filter(|&&x| x > 0).count();
    let draws = expected.iter().filter(|&&x| x == 0).count();
    println!(
        "{MATCHES} matches, streak wins {wins}, draws {draws}, steady wins {}",
        MATCHES - wins - draws
    );
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let mut gpu = None;
    let mut rules = None;
    let mut cases = Vec::new();
    let mut first_only = false;
    let mut offset = None;
    let mut slice = None;
    let mut time = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--edits" => {
                anyhow::ensure!(rules.is_none() && cases.is_empty() && offset.is_none() && slice.is_none() && !time && !first_only,
                    "use --gpu CARD --edits PATH ...");
                let card = gpu.as_deref().ok_or_else(|| anyhow::anyhow!("use --gpu CARD --edits PATH ..."))?;
                return vulkan::edits(card, args);
            }
            "--slice" => {
                let n = args.next().ok_or_else(|| anyhow::anyhow!("expected matches per submission"))?.parse()?;
                anyhow::ensure!((1..=MATCHES).contains(&n), "expected 1 to {MATCHES} matches per submission");
                slice = Some(n);
            }
            "--offset" => {
                anyhow::ensure!(cases.is_empty() && offset.is_none(), "put one --offset before --contest");
                offset = Some(args.next().ok_or_else(|| anyhow::anyhow!("expected seed offset"))?.parse()?);
            }
            "--first-only" => first_only = true,
            "--contest" => cases.push(contest::Case::parse(&mut args, offset.unwrap_or(0))?),
            "--emit-contest" => {
                print!("{}", koob::compute::tournament(CONTEST).map_err(anyhow::Error::msg)?);
                return Ok(());
            }
            "--emit" => {
                let path = args.next().unwrap_or_else(|| RULES.to_string());
                print!(
                    "{}",
                    koob::compute::shader(&path).map_err(anyhow::Error::msg)?
                );
                return Ok(());
            }
            "--gpu" => {
                gpu = Some(
                    args.next()
                        .ok_or_else(|| anyhow::anyhow!("expected cardN or cpu"))?,
                )
            }
            "--rules" => {
                rules = Some(
                    args.next()
                        .ok_or_else(|| anyhow::anyhow!("expected a Koob path"))?,
                )
            }
            "--time" => time = true,
            #[cfg(target_os = "linux")]
            "--count" => (),
            _ => anyhow::bail!(
                "use [--offset N] [--first-only] --contest MATCHES TICKS UNITS BONUS [--gpu CARD [--slice N]], --emit-contest, --emit [PATH], [--gpu CARD] [--count] [--time], --gpu CARD --rules PATH or --gpu CARD --edits PATH ..."
            ),
        }
    }
    anyhow::ensure!(
        slice.is_none() || (gpu.is_some() && !cases.is_empty()),
        "--slice needs --gpu and --contest"
    );
    if !cases.is_empty() {
        anyhow::ensure!(
            rules.is_none() && !time && !std::env::args().any(|a| a == "--count"),
            "use --contest MATCHES TICKS UNITS BONUS [--gpu CARD [--slice N]]"
        );
        return contest::run(&cases, gpu.as_deref(), first_only, slice);
    }
    anyhow::ensure!(
        !first_only && offset.is_none(),
        "--first-only and --offset require --contest"
    );
    if let Some(path) = rules {
        let name = gpu
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("--rules needs --gpu CARD"))?;
        anyhow::ensure!(!time, "timing is only available for the Rust comparison");
        return vulkan::run(&path, name, false, None);
    }
    let mut expected = vec![0; MATCHES];
    fill(&mut expected, 0, rust);
    report(&expected);
    cpu("Rust", &expected, time, || (), |_, s| rust(s));
    for live in [false, true] {
        let name = if live { "Koob live" } else { "Koob built" };
        cpu(
            name,
            &expected,
            time,
            || {
                let script = if live {
                    Script::load(RULES)
                } else {
                    Script::built(built!("rules"), Engine::default())
                };
                script.unwrap().quick::<i64, i64>("runMatch").unwrap()
            },
            |f, s| f.call(s).unwrap(),
        );
    }
    if let Some(name) = gpu {
        vulkan::run(RULES, &name, time, Some(&expected))?;
    }
    Ok(())
}

#[test]
fn fixed_thousandths_match_wide_integer_reference() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixed.koob");
    for script in [
        Script::load(path).unwrap(),
        Script::built(built!("fixed"), Engine::default()).unwrap(),
    ] {
        let play = script.quick::<i64, i64>("runMatch").unwrap();
        for seed in 1..=10_000 {
            let expected = (i128::from(seed) - 5000) * 1125 / 1000 - 100;
            assert_eq!(i128::from(play.call(seed).unwrap()), expected, "seed {seed}");
        }
    }
}
