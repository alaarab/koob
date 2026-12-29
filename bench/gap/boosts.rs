const TRAITS: usize = 8;

struct Boost {
    of: usize,
    percent: bool,
    amount: i64,
    until: i64,
}

struct Hero {
    base: [i64; TRAITS],
    boosts: Vec<Boost>,
}

fn traits(h: &Hero) -> [i64; TRAITS] {
    let mut flat = h.base;
    let mut percent = [100; TRAITS];
    for b in &h.boosts {
        if b.percent {
            percent[b.of] += b.amount;
        } else {
            flat[b.of] += b.amount;
        }
    }
    std::array::from_fn(|i| (flat[i] * percent[i] / 100).max(0))
}

pub fn run(seed: i64) -> i64 {
    let mut rng = seed;
    let mut heroes: [Hero; 40] = std::array::from_fn(|i| Hero {
        base: [500 + i as i64, 30, 12, 7, 90, 45, 3, 20],
        boosts: Vec::new(),
    });
    let mut result = 0;
    for tick in 0..300 {
        for h in &mut heroes {
            rng = (rng * 48271) % 2147483647;
            let before = h.boosts.len();
            h.boosts.retain(|b| b.until > tick);
            let mut changed = h.boosts.len() != before;
            if rng % 5 == 0 {
                h.boosts.push(Boost {
                    of: (rng >> 8) as usize % TRAITS,
                    percent: (rng >> 14) % 2 == 0,
                    amount: (rng >> 16) % 60 - 20,
                    until: tick + 5 + (rng >> 22) % 40,
                });
                changed = true;
            }
            if changed {
                for v in traits(h) {
                    result = (result * 31 + v) % 1000000007;
                }
            }
        }
    }
    result
}
