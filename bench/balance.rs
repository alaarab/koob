// Rust reference for both balance examples. Run the whole grid in one batch.
use std::{env, thread};

fn roll(state: &mut i64, sides: i64) -> i64 {
    *state = *state * 48_271 % 2_147_483_647;
    *state % sides
}

fn volley(mut seed: i64, opponent: i64, changed: bool) -> i64 {
    let power = if changed { 5 } else { 4 };
    let (mut player, mut foe) = (180, 180);
    while player > 0 && foe > 0 {
        let hits = (6 - roll(&mut seed, 4) - opponent).clamp(0, 6);
        foe -= hits * power;
        if foe > 0 {
            player -= 11 + roll(&mut seed, 13) - opponent;
        }
    }
    player - foe
}

fn race(mut seed: i64, opponent: i64, changed: bool) -> i64 {
    let (cost, boost) = if changed { (3, 6) } else { (2, 4) };
    let (mut energy, mut distance, mut rival) = (0, 0, 0);
    for _ in 0..24 {
        energy += roll(&mut seed, 3);
        let wind = roll(&mut seed, 2);
        distance += 3 + roll(&mut seed, 5);
        rival += 5 + opponent + roll(&mut seed, 4);
        if energy >= cost {
            energy -= cost;
            distance += boost * (1 + wind);
        }
    }
    distance - rival
}

struct Pair {
    seed: i64,
    opponent: i64,
    old: i64,
    new: i64,
}

fn measure(play: impl Fn(i64, i64, bool) -> i64 + Sync) {
    let seeds = 250;
    let mut pairs: Vec<_> = (1..=seeds)
        .flat_map(|seed| (0..4).map(move |opponent| Pair { seed, opponent, old: 0, new: 0 }))
        .collect();
    let cores = env::var("MAX_CORES")
        .map(|n| n.parse::<usize>().unwrap())
        .unwrap_or_else(|_| thread::available_parallelism().unwrap().get())
        .clamp(1, 64);
    let run = |chunk: &mut [Pair]| {
        for p in chunk {
            p.old = play(p.seed, p.opponent, false);
            p.new = play(p.seed, p.opponent, true);
        }
    };
    thread::scope(|scope| {
        let mut rest = pairs.as_mut_slice();
        for remaining in (2..=cores).rev() {
            let (part, tail) = rest.split_at_mut(rest.len() / remaining);
            scope.spawn(move || run(part));
            rest = tail;
        }
        run(rest);
    });

    let n = pairs.len();
    let (mut old, mut new, mut gained, mut lost) = (0, 0, 0, 0);
    let mut flips = Vec::new();
    for p in &pairs {
        let (before, after) = (p.old > 0, p.new > 0);
        old += i32::from(before);
        new += i32::from(after);
        if before != after {
            gained += i32::from(after);
            lost += i32::from(before);
            flips.push(p);
        }
    }
    let changed = flips.len();
    println!("wins over {n} of {n} pairs, old {old}, new {new}, gained {gained}, lost {lost}, changed {changed}");
    let change = 100.0 * f64::from(new - old) / n as f64;
    println!("change {change:.2} pp, grid [{change:.2}, {change:.2}] pp");
    // If seeds are independent, each row of four opponents counts as one observation.
    let radius = 100.0 * (2.0 * 40_f64.ln() / seeds as f64).sqrt();
    let low = (change - radius).max(-100.0);
    let high = (change + radius).min(100.0);
    println!("95% for independent seeds [{low:.2}, {high:.2}] pp");

    // A stable sort keeps seed and opponent order when swings tie.
    flips.sort_by_key(|p| std::cmp::Reverse(p.new.abs_diff(p.old)));
    for p in flips.iter().take(3) {
        println!("seed {} opponent {}    {} -> {}", p.seed, p.opponent, p.old, p.new);
    }
}

fn main() {
    match env::args().nth(1).as_deref() {
        Some("volley") => measure(volley),
        Some("race") => measure(race),
        Some("margins") => {
            for seed in 1..=500 {
                for opponent in 0..4 {
                    for play in [volley, race] {
                        let old = play(seed, opponent, false);
                        let new = play(seed, opponent, true);
                        println!("{seed} {opponent} {old} {new}");
                    }
                }
            }
        }
        _ => panic!("expected volley, race or margins"),
    }
}
