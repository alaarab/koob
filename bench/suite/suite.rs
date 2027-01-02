// The programs of lang/main.koob in ordinary, safe Rust. With the argument `cores` they use all cores, with rayon, written for
// that by hand. Two can't get faster that way: a round of `gravity` is ten pairs, 33 ns in all, and needs the round before, and `shapes` adds fractions, where
// another order gives another sum.
mod game;
use rayon::prelude::*;
use std::collections::{HashMap, VecDeque};
use std::fmt::Write;
use std::hint::black_box;
use std::sync::LazyLock;
use std::time::Instant;
#[derive(Clone, Copy)]
struct Body { x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64, mass: f64 }
fn gravity(b: &mut Vec<Body>, dt: f64) {
    for i in 0..b.len() {
        for j in i + 1..b.len() {
            let dx = b[i].x - b[j].x;
            let dy = b[i].y - b[j].y;
            let dz = b[i].z - b[j].z;
            let d = dx * dx + dy * dy + dz * dz + 0.01;
            let m = dt / (d * d.sqrt());
            let (mi, mj) = (b[i].mass, b[j].mass);
            b[i].vx -= dx * mj * m;
            b[i].vy -= dy * mj * m;
            b[i].vz -= dz * mj * m;
            b[j].vx += dx * mi * m;
            b[j].vy += dy * mi * m;
            b[j].vz += dz * mi * m;
        }
    }
    for b in b.iter_mut() {
        b.x += dt * b.vx;
        b.y += dt * b.vy;
        b.z += dt * b.vz;
    }
}
fn run_bodies() -> f64 {
    let mut b: Vec<Body> = (0..black_box(5)).map(|i| {
        let a = i as f64;
        Body { x: a * 1.5, y: a * a * 0.25, z: 3.0 - a, vx: 0.1 * a, vy: 0.2, vz: 0.0 - 0.05 * a, mass: 1.0 + a }
    }).collect();
    for _ in 0..1_000_000 { gravity(&mut b, 0.001) }
    b[0].x
}
fn grid(n: usize, k: usize) -> Vec<Vec<f64>> {
    (0..n).map(|y| (0..n).map(|x| ((x * k + y) % 10) as f64).collect()).collect()
}
fn multiply(a: &[Vec<f64>], b: &[Vec<f64>], n: usize) -> Vec<Vec<f64>> {
    let mut out = vec![];
    for y in 0..n {
        let mut row = vec![0.0; n];
        for (a, b) in a[y].iter().zip(b) { for (r, b) in row.iter_mut().zip(b) { *r += a * b; } }
        out.push(row);
    }
    out
}
fn run_matrix() -> f64 {
    let n = black_box(400);
    let m = multiply(&grid(n, 3), &grid(n, 7), n);
    m[17][33] + m[399][399]
}
fn run_primes() -> i64 {
    let n = black_box(5_000_000usize);
    let mut prime: Vec<bool> = (0..=n).map(|i| i >= 2).collect();
    let mut i = 2;
    while i * i <= n {
        if prime[i] {
            let mut k = i * i;
            while k <= n { prime[k] = false; k += i; }
        }
        i += 1;
    }
    prime.iter().filter(|p| **p).count() as i64
}
#[derive(Clone, Copy)]
struct Spark { x: f64, y: f64, vx: f64, vy: f64, life: f64 }
fn move_spark(s: &Spark, dt: f64) -> Spark {
    let vy = s.vy + 9.8 * dt;
    let y = s.y + vy * dt;
    if y > 100.0 { Spark { x: s.x + s.vx * dt, y: 100.0, vx: s.vx * 0.9, vy: 0.0 - vy * 0.5, life: s.life - dt } }
    else { Spark { x: s.x + s.vx * dt, y, vx: s.vx, vy, life: s.life - dt } }
}
fn run_sparks() -> f64 {
    let mut all: Vec<Spark> = (0..black_box(50_000)).map(|i| {
        let a = (i % 100) as f64;
        Spark { x: a, y: a * 0.5, vx: a * 0.1, vy: 0.0 - a * 0.2, life: 10.0 + a }
    }).collect();
    for _ in 0..400 { all = all.iter().map(|s| move_spark(s, 0.01)).collect(); }
    black_box(&all).iter().map(|s| s.x + s.y).sum()
}
fn escape(cx: f64, cy: f64, limit: i64) -> i64 {
    let (mut x, mut y, mut i) = (0.0, 0.0, 0);
    while i < limit && x * x + y * y < 4.0 {
        let next = x * x - y * y + cx;
        y = 2.0 * x * y + cy;
        x = next;
        i += 1;
    }
    i
}
fn run_fractal() -> i64 {
    let mut total = 0;
    let n = black_box(600);
    for py in 0..n { for px in 0..n { total += escape(px as f64 / 300.0 - 1.5, py as f64 / 300.0 - 1.0, 200); } }
    total
}
fn walk_maze(w: i64, h: i64, salt: i64) -> i64 {
    let mut seen: Vec<i64> = (0..w * h).map(|i| if (i * 7919 + salt) % 11 < 3 { -2 } else { -1 }).collect();
    seen[0] = 0;
    let mut queue = VecDeque::from([(0, 0)]);
    let (mut far, mut at) = (0, 0);
    while let Some((cx, cy)) = queue.pop_front() {
        at += 1;
        let d = seen[(cy * w + cx) as usize];
        far = far.max(d);
        for (sx, sy) in [(1, 0), (0, 1), (-1, 0), (0, -1)] {
            let (x, y) = (cx + sx, cy + sy);
            if x >= 0 && y >= 0 && x < w && y < h && seen[(y * w + x) as usize] == -1 {
                seen[(y * w + x) as usize] = d + 1;
                queue.push_back((x, y));
            }
        }
    }
    far + at
}
fn run_life() -> i64 {
    const W: i64 = 512;
    let mut now: Vec<bool> = (0..black_box(W * W)).map(|i| i * 31 % 7 < 3).collect();
    for _ in 0..50 {
        let mut next = vec![];
        for y in 0..W {
            for x in 0..W {
                let mut n = 0;
                for dy in -1..2 {
                    for dx in -1..2 {
                        if (dx != 0 || dy != 0) && now[((y + dy + W) % W * W + (x + dx + W) % W) as usize] { n += 1; }
                    }
                }
                next.push(n == 3 || n == 2 && now[(y * W + x) as usize]);
            }
        }
        now = next;
    }
    now.iter().filter(|c| **c).count() as i64
}
fn run_words() -> i64 {
    let mut text = String::new();
    for i in 0..black_box(300_000i64) { write!(text, "w{} ", i * 7919 % 5000).unwrap(); }
    let mut counts: HashMap<&str, i64> = HashMap::new();
    for w in text.split_whitespace() { *counts.entry(w).or_insert(0) += 1; }
    counts.values().max().unwrap() * 100_000 + counts.len() as i64
}
fn run_sort() -> i64 {
    let mut seed = black_box(42i64);
    let mut xs: Vec<i64> = (0..1_000_000).map(|_| { seed = (seed * 1_103_515_245 + 12_345) % 2_147_483_648; seed }).collect();
    xs.sort_unstable();
    xs[0] + xs[500_000]
}
enum Shape { Circle(f64), Box(f64, f64), Line(#[allow(dead_code)] f64) }
fn area(s: &Shape) -> f64 {
    match s { Shape::Circle(r) => 3.14159 * r * r, Shape::Box(w, h) => w * h, Shape::Line(_) => 0.0 }
}
fn run_shapes() -> f64 {
    let all: Vec<Shape> = (0..black_box(100_000)).map(|i| {
        let a = (i % 50) as f64;
        if i % 3 == 0 { Shape::Circle(a) } else if i % 3 == 1 { Shape::Box(a, 2.0) } else { Shape::Line(a) }
    }).collect();
    let mut total = 0.0;
    for _ in 0..300 { for s in &all { total += area(s); } }
    total
}
fn fib(n: i64) -> i64 { if n < 2 { n } else { fib(n - 1) + fib(n - 2) } }
fn collatz(limit: i64) -> i64 {
    let (mut best, mut i) = (0, 1);
    while i < limit {
        let (mut n, mut steps) = (i, 0);
        while n != 1 {
            n = if n % 2 == 0 { n / 2 } else { 3 * n + 1 };
            steps += 1;
        }
        if steps > best { best = steps }
        i += 1;
    }
    best
}
#[derive(Clone, Copy, PartialEq)]
enum Mode { Patrol, Chase, Attack }
#[derive(Clone, Copy)]
// Nothing reads `y`, but copying a level has to copy it, as the other language does.
#[allow(dead_code)]
struct Enemy { x: f64, y: f64, mode: Mode, wait: i64, hits: i64 }
#[derive(Clone)]
struct Level { tick: i64, enemies: Vec<Enemy>, players: Vec<(f64, f64)> }
fn level(count: i64) -> Level {
    Level {
        tick: 0,
        enemies: (0..count).map(|i| Enemy { x: (i * 7919 % 1000) as f64 * 0.1, y: 0.0, mode: Mode::Patrol, wait: 0, hits: 0 }).collect(),
        players: (0..4).map(|i| (i as f64 * 25.0 + 10.0, 0.0)).collect(),
    }
}
fn tick(l: &mut Level, seconds: f64) { tick_from(0, l, seconds) }
// For a level that has only some of the enemies, from the one with this number on.
#[inline(always)]
fn tick_from(first: usize, l: &mut Level, seconds: f64) {
    let speed = 2.0;
    for (i, e) in l.enemies.iter_mut().enumerate() {
        let i = first + i;
        e.mode = Mode::Patrol;
        let mut dx = if (l.tick + i as i64) % 120 < 60 { speed } else { -speed };
        for p in &l.players {
            let gap = p.0 - e.x;
            if gap.abs() < 1.0 {
                e.mode = Mode::Attack;
                dx = 0.0;
                if e.wait == 0 { e.hits += 1; e.wait = 30; }
                break;
            }
            if gap.abs() < 6.0 {
                e.mode = Mode::Chase;
                dx = if gap < 0.0 { -speed } else { speed };
            }
        }
        if e.wait > 0 { e.wait -= 1; }
        e.x += dx * seconds;
    }
    l.tick += 1;
}
fn total(l: &Level) -> i64 { black_box(l).enemies.iter().map(|e| e.hits).sum() }
fn enemies() -> i64 {
    let mut l = level(black_box(1000));
    for _ in 0..20000 { tick(&mut l, 1.0 / 60.0); }
    total(&l)
}
fn rollback() -> i64 { rollback_from(0, level(black_box(1000))) }
#[inline(always)]
fn rollback_from(first: usize, start: Level) -> i64 {
    let mut past = vec![start];
    for t in 0..1000 {
        let mut l = if past.len() == 9 { past[1].clone() } else { past[0].clone() };
        past.clear();
        past.push(l.clone());
        while past.len() < (t + 2).min(9) { tick_from(first, &mut l, 1.0 / 60.0); past.push(l.clone()); }
    }
    total(past.last().unwrap())
}

mod cores {
    use super::*;
    fn multiply(a: &[Vec<f64>], b: &[Vec<f64>], n: usize) -> Vec<Vec<f64>> {
        a.par_iter().map(|a| {
            let mut row = vec![0.0; n];
            for (a, b) in a.iter().zip(b) { for (r, b) in row.iter_mut().zip(b) { *r += a * b; } }
            row
        }).collect()
    }
    pub fn run_matrix() -> f64 {
        let n = black_box(400);
        let m = multiply(&grid(n, 3), &grid(n, 7), n);
        m[17][33] + m[399][399]
    }
    // Each thread crosses out in a part of its own that fits in its cache.
    pub fn run_primes() -> i64 {
        const PART: usize = 1 << 15;
        let n = black_box(5_000_000usize);
        let (mut small, mut i) = (vec![true; n.isqrt() + 1], 2);
        while i * i < small.len() {
            if small[i] { for k in (i * i..small.len()).step_by(i) { small[k] = false; } }
            i += 1;
        }
        let small: Vec<usize> = (2..small.len()).filter(|&i| small[i]).collect();
        (0..n / PART + 1).into_par_iter().map_init(|| vec![true; PART], |all, part| {
            let first = part * PART;
            let prime = &mut all[..PART.min(n + 1 - first)];
            prime.fill(true);
            if first == 0 { prime[..2].fill(false); }
            for &i in &small {
                let mut k = (i * i).max(first.div_ceil(i) * i) - first;
                while k < prime.len() { prime[k] = false; k += i; }
            }
            prime.iter().filter(|p| **p).count() as i64
        }).sum()
    }
    // The enemies don't change each other or the players, so each thread can take some of them through the whole game.
    fn shared(play: impl Fn(usize, Level) -> i64 + Sync) -> i64 {
        let l = level(black_box(1000));
        let part = l.enemies.len().div_ceil(rayon::current_num_threads());
        l.enemies.par_chunks(part).enumerate().map(|(i, some)| {
            play(i * part, Level { tick: l.tick, enemies: some.to_vec(), players: l.players.clone() })
        }).sum()
    }
    pub fn enemies() -> i64 {
        shared(|first, mut l| {
            for _ in 0..20000 { tick_from(first, &mut l, 1.0 / 60.0); }
            total(&l)
        })
    }
    pub fn rollback() -> i64 { shared(rollback_from) }
    pub fn run_sparks() -> f64 {
        let mut all: Vec<Spark> = (0..black_box(50_000)).map(|i| {
            let a = (i % 100) as f64;
            Spark { x: a, y: a * 0.5, vx: a * 0.1, vy: 0.0 - a * 0.2, life: 10.0 + a }
        }).collect();
        // No spark needs another one, so each thread takes some through all steps.
        all.par_chunks_mut(1000).for_each(|some| for _ in 0..400 { for s in some.iter_mut() { *s = move_spark(s, 0.01); } });
        black_box(&all).iter().map(|s| s.x + s.y).sum()
    }
    pub fn run_fractal() -> i64 {
        let n = black_box(600);
        (0..n).into_par_iter().map(|py| (0..n).map(|px| escape(px as f64 / 300.0 - 1.5, py as f64 / 300.0 - 1.0, 200)).sum::<i64>()).sum()
    }
    pub fn run_life() -> i64 {
        const W: i64 = 512;
        let mut now: Vec<bool> = (0..black_box(W * W)).map(|i| i * 31 % 7 < 3).collect();
        let mut next = now.clone();
        for _ in 0..50 {
            let old = &now;
            next.par_chunks_mut(W as usize).enumerate().for_each(|(y, row)| for (x, cell) in row.iter_mut().enumerate() {
                let (x, y, mut n) = (x as i64, y as i64, 0);
                for dy in -1..2 {
                    for dx in -1..2 {
                        if (dx != 0 || dy != 0) && old[((y + dy + W) % W * W + (x + dx + W) % W) as usize] { n += 1; }
                    }
                }
                *cell = n == 3 || n == 2 && old[(y * W + x) as usize];
            });
            std::mem::swap(&mut now, &mut next);
        }
        now.iter().filter(|c| **c).count() as i64
    }
    pub fn run_words() -> i64 {
        // The text in parts that end between two words. Nothing needs it in one piece.
        let (n, parts) = (black_box(300_000i64), rayon::current_num_threads() as i64);
        let texts: Vec<String> = (0..parts).into_par_iter().map(|p| {
            let mut text = String::new();
            for i in n * p / parts..n * (p + 1) / parts { write!(text, "w{} ", i * 7919 % 5000).unwrap(); }
            text
        }).collect();
        let counts = texts.par_iter().map(|text| {
            let mut counts: HashMap<&str, i64> = HashMap::new();
            for w in text.split_whitespace() { *counts.entry(w).or_insert(0) += 1; }
            counts
        }).reduce(HashMap::new, |mut a, b| { if a.is_empty() { return b; } for (w, n) in b { *a.entry(w).or_insert(0) += n; } a });
        counts.values().max().unwrap() * 100_000 + counts.len() as i64
    }
    pub fn run_sort() -> i64 {
        let mut seed = black_box(42i64);
        let mut xs: Vec<i64> = (0..1_000_000).map(|_| { seed = (seed * 1_103_515_245 + 12_345) % 2_147_483_648; seed }).collect();
        xs.par_sort_unstable();
        xs[0] + xs[500_000]
    }
    pub fn fib(n: i64) -> i64 {
        if n < 25 { return super::fib(n); }
        let (a, b) = rayon::join(|| fib(n - 1), || fib(n - 2));
        a + b
    }
    pub fn collatz(limit: i64) -> i64 {
        (1..limit).into_par_iter().map(|i| {
            let (mut n, mut steps) = (i, 0);
            while n != 1 {
                n = if n % 2 == 0 { n / 2 } else { 3 * n + 1 };
                steps += 1;
            }
            steps
        }).max().unwrap()
    }
}

// Counted in whole milliseconds, as Date.now() does, so that both are rounded the same way.
fn now() -> u128 { static START: LazyLock<Instant> = LazyLock::new(Instant::now); START.elapsed().as_millis() }
fn show<T: std::fmt::Display>(name: &str, f: impl Fn() -> T) {
    let mut only = std::env::args().skip(1).filter(|a| a != "cores").peekable();
    if only.peek().is_some() && !only.any(|a| a == name) { return; }
    let t = now();
    println!("{name} {}", f());
    println!("{}", now() - t);
}
fn main() {
    let all = std::env::args().any(|a| a == "cores");
    // Its threads start before the first program.
    if all { rayon::broadcast(|_| ()); }
    show("gravity", run_bodies);
    show("matrix", if all { cores::run_matrix } else { run_matrix });
    show("primes", if all { cores::run_primes } else { run_primes });
    show("sparks", if all { cores::run_sparks } else { run_sparks });
    show("fractal", if all { cores::run_fractal } else { run_fractal });
    show("maze", || if all { (0..40).into_par_iter().map(|s| walk_maze(black_box(400), 400, s)).sum::<i64>() } else { (0..40).map(|s| walk_maze(black_box(400), 400, s)).sum() });
    show("life", if all { cores::run_life } else { run_life });
    show("words", if all { cores::run_words } else { run_words });
    show("sort", if all { cores::run_sort } else { run_sort });
    show("shapes", run_shapes);
    show("fib", || if all { cores::fib(black_box(38)) } else { fib(black_box(38)) });
    show("collatz", || if all { cores::collatz(black_box(3_000_000)) } else { collatz(black_box(3_000_000)) });
    show("enemies", if all { cores::enemies } else { enemies });
    show("rollback", if all { cores::rollback } else { rollback });
    show("fight", || game::matches(black_box(96), all, game::fight));
    show("contacts", || game::matches(black_box(48), all, game::contacts));
    show("path", || game::matches(black_box(1500), all, game::path));
    show("rules", || game::matches(black_box(128), all, game::rules));
    show("replay", || game::matches(black_box(160), all, game::replay));
}
