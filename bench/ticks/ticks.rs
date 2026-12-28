// Same inputs and transitions as main.koob. Both versions hash the full result
// after the clock stops, in list order, using the runtime's hash of a slot.
use rayon::prelude::*;
use std::time::Instant;

struct Unit {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    life: i64,
}

fn move_one(u: &mut Unit, dt: f64) {
    if u.life > 0 {
        u.x += u.vx * dt;
        u.y += u.vy * dt;
        u.life -= 1;
    } else {
        u.x = 1.0;
        u.y = 1.0;
        u.life = 100;
    }
}

fn fight(seed: i64) -> i64 {
    let (mut r, mut a, mut b, mut turn) = (seed & 0x7fffffff, 100, 100, 0);
    while a > 0 && b > 0 {
        r = (r * 1103515245 + 12345) & 0x7fffffff;
        let hit = 1 + (r >> 16) % 12;
        if turn & 1 == 0 {
            b -= hit;
        } else {
            a -= hit;
        }
        turn += 1;
    }
    turn * 65536 + (a + 12) * 256 + b + 12
}

fn mix(h: u64, value: u64) -> u64 {
    let z = (h ^ value).wrapping_add(0x9e3779b97f4a7c15);
    let z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}

fn timed(steps: usize, mut step: impl FnMut()) -> u128 {
    step();
    let t = Instant::now();
    for _ in 0..steps {
        step();
    }
    t.elapsed().as_millis()
}

fn run(parallel: bool, case: &str, n: i64, steps: usize, fields: bool) -> (u64, u128) {
    let h = mix(0, n as u64);
    match case {
        "units" => {
            let mut units: Vec<_> = (0..n).map(|i| Unit {
                x: (1 + i % 999) as f64,
                y: (1 + i * 7 % 999) as f64,
                vx: 1.0 + (i % 13) as f64 * 0.5,
                vy: 1.0 + (i % 11) as f64 * 0.5,
                life: i % 101,
            }).collect();
            let one = |u: &mut Unit| move_one(u, 0.015625);
            let ms = if parallel {
                timed(steps, || units.par_iter_mut().for_each(one))
            } else {
                timed(steps, || units.iter_mut().for_each(one))
            };
            if fields {
                for u in &units {
                    let [x, y, vx, vy] = [u.x, u.y, u.vx, u.vy].map(|x| mix(0, x.to_bits()) as i64);
                    println!("{x} {y} {vx} {vy} {}", u.life);
                }
            }
            let hash = units.iter().fold(h, |h, u| {
                [u.x.to_bits(), u.y.to_bits(), u.vx.to_bits(), u.vy.to_bits(), u.life as u64]
                    .into_iter().fold(h, mix)
            });
            (hash, ms)
        }
        "matches" => {
            let mut seeds: Vec<_> = (0..n).map(|i| i * 7919).collect();
            let one = |&s: &i64| (s * 31 + fight(s)) & 0x7fffffff;
            let ms = if parallel {
                timed(steps, || seeds = seeds.par_iter().map(one).collect())
            } else {
                timed(steps, || seeds = seeds.iter().map(one).collect())
            };
            if fields {
                for x in &seeds {
                    println!("{x}");
                }
            }
            (seeds.iter().fold(h, |h, &x| mix(h, x as u64)), ms)
        }
        "scale" => {
            let mut a: Vec<_> = (0..n).map(|i| 1.0 + (i % 1000) as f64 * 0.25).collect();
            let one = |x: &mut f64| *x = *x * 0.999 + 0.25;
            let ms = if parallel {
                timed(steps, || a.par_iter_mut().for_each(one))
            } else {
                timed(steps, || a.iter_mut().for_each(one))
            };
            if fields {
                for x in &a {
                    println!("{}", mix(0, x.to_bits()) as i64);
                }
            }
            (a.iter().fold(h, |h, x| mix(h, x.to_bits())), ms)
        }
        _ => panic!("unknown program"),
    }
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let (n, steps) = (args[3].parse().unwrap(), args[4].parse().unwrap());
    let fields = args.len() > 5;
    let (h, ms) = match args[1].as_str() {
        "serial" => run(false, &args[2], n, steps, fields),
        "rayon" => rayon::scope(|_| run(true, &args[2], n, steps, fields)),
        _ => panic!("unknown implementation"),
    };
    if !fields {
        println!("{} {ms}", h as i64);
    }
}
