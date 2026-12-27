//! One independent score per seed. Compare every batch, including the first.
use super::{fill, verify_range, CONTEST};
use anyhow::{ensure, Context, Result};
use koob::{built, Engine, Script};
use rayon::prelude::*;
use std::time::Instant;

#[derive(Debug, Clone, Copy)]
pub struct Case {
    pub offset: u32,
    pub count: usize,
    pub ticks: u32,
    pub units: u32,
    pub bonus: u32,
}

impl Case {
    pub fn parse(args: &mut impl Iterator<Item = String>, offset: u32) -> Result<Self> {
        let mut number = || -> Result<u32> {
            Ok(args
                .next()
                .context("expected --contest MATCHES TICKS UNITS BONUS")?
                .parse()?)
        };
        let case = Self {
            offset,
            count: number()? as usize,
            ticks: number()?,
            units: number()?,
            bonus: number()?,
        };
        ensure!((1..=1_000_000).contains(&case.count), "expected 1 to 1000000 matches");
        ensure!(
            offset.checked_add(case.count as u32).is_some(),
            "seed range exceeds u32"
        );
        ensure!((1..=20_000).contains(&case.ticks), "expected 1 to 20000 ticks");
        ensure!((1..=200).contains(&case.units), "expected 1 to 200 units");
        ensure!(case.bonus <= 192, "bonus must be 0 to 192");
        Ok(case)
    }

    // Independent representation: one boolean per unit, one u32 RNG per match.
    fn play(self, mut seed: u32) -> i64 {
        let mut resting = [false; 200];
        let mut score = 0i64;
        for _ in 0..self.ticks {
            let behind = score.signum();
            for (index, tired) in resting[..self.units as usize].iter_mut().enumerate() {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                let team = if index % 2 == 0 { 1 } else { -1 };
                let threshold = if team == -behind { 64 + self.bonus } else { 64 };
                *tired = !*tired && (seed & 255) < threshold;
                if *tired {
                    score += team;
                }
            }
        }
        score
    }
}

pub fn run(cases: &[Case], gpu: Option<&str>, first_only: bool, slice: Option<usize>) -> Result<()> {
    let workers = rayon::current_num_threads();
    let batches = if first_only { 1 } else { 2 };
    println!("CPU workers {workers}, {batches} batch(es) per case");
    let mut references = Vec::new();
    for case in cases {
        let offset = case.offset as usize;
        let size = case.count.div_ceil(workers);
        let mut expected = vec![0; case.count];
        let mut out = vec![0; case.count];
        println!("{case:?}");
        let rust = |dst: &mut [i64]| {
            dst.par_chunks_mut(size).enumerate().for_each(|(i, part)| {
                fill(part, offset + i * size, |s| case.play(s as u32));
            });
        };
        let start = Instant::now();
        rust(&mut expected);
        let first = start.elapsed();
        println!("Rust first {first:.3?}, sum {}", expected.iter().sum::<i64>());
        if !first_only {
            let start = Instant::now();
            rust(&mut out);
            let repeat = start.elapsed();
            verify_range("Rust", &out, &expected, offset);
            println!("Rust repeat {repeat:.3?} checked");
        }
        for live in [false, true] {
            let label = if live { "Koob live" } else { "Koob built" };
            let start = Instant::now();
            let calls = (0..case.count.div_ceil(size))
                .into_par_iter()
                .map(|_| {
                    let script = if live {
                        Script::load(CONTEST)
                    } else {
                        Script::built(built!("contest"), Engine::default())
                    };
                    script?.quick::<(i64, i64, i64, i64), i64>("runMatch")
                })
                .collect::<Result<Vec<_>, _>>()
                .map_err(anyhow::Error::msg)?;
            for batch in ["first", "repeat"].into_iter().take(batches) {
                let begin = if batch == "first" { start } else { Instant::now() };
                out.par_chunks_mut(size).enumerate().for_each(|(i, part)| {
                    fill(part, offset + i * size, |s| {
                        calls[i]
                            .call((s, case.ticks.into(), case.units.into(), case.bonus.into()))
                            .unwrap()
                    });
                });
                let elapsed = begin.elapsed();
                verify_range(label, &out, &expected, offset);
                println!("{label} {batch} {elapsed:.3?} checked");
            }
        }
        if gpu.is_some() {
            references.push(expected);
        }
    }
    if let Some(card) = gpu {
        super::vulkan::contests(card, cases, &references, batches, slice)?;
    }
    Ok(())
}

#[test]
fn compare_cooldowns_across_word_boundaries() {
    let cases = [1, 20, 63, 64, 65, 127, 128, 129, 191, 192, 193, 200].map(|units| Case {
        offset: 0,
        count: 17,
        ticks: 25,
        units,
        bonus: 11,
    });
    run(&cases, None, false, None).unwrap();
}

#[test]
fn refuse_unbounded_batches() {
    assert!(Case::parse(&mut "2 1 1 1".split_whitespace().map(String::from), u32::MAX - 1).is_err());
    for input in ["1000001 1 1 1", "1 20001 1 1", "1 1 201 1", "1 1 1 193", "0 1 1 1"] {
        assert!(Case::parse(&mut input.split_whitespace().map(String::from), 0).is_err());
    }
}
