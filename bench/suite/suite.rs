// The programs of lang/main.koob in ordinary, safe Rust.
use std::collections::{HashMap, VecDeque};
use std::hint::black_box;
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
        let mut row = vec![];
        for x in 0..n {
            let mut s = 0.0;
            for k in 0..n { s += a[y][k] * b[k][x]; }
            row.push(s);
        }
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
    let w = black_box(512i64);
    let mut now: Vec<bool> = (0..w * w).map(|i| i * 31 % 7 < 3).collect();
    for _ in 0..50 {
        let mut next = vec![];
        for y in 0..w {
            for x in 0..w {
                let mut n = 0;
                for dy in -1..2 {
                    for dx in -1..2 {
                        if (dx != 0 || dy != 0) && now[((y + dy + w) % w * w + (x + dx + w) % w) as usize] { n += 1; }
                    }
                }
                next.push(n == 3 || n == 2 && now[(y * w + x) as usize]);
            }
        }
        now = next;
    }
    now.iter().filter(|c| **c).count() as i64
}
fn run_words() -> i64 {
    let mut text = String::new();
    for i in 0..black_box(300_000i64) { text += &("w".to_string() + &(i * 7919 % 5000).to_string() + " "); }
    let mut counts: HashMap<&str, i64> = HashMap::new();
    for w in text.split_whitespace() { *counts.entry(w).or_insert(0) += 1; }
    counts.values().max().unwrap() * 100_000 + counts.len() as i64
}
fn run_sort() -> i64 {
    let mut seed = black_box(42i64);
    let mut xs: Vec<i64> = (0..1_000_000).map(|_| { seed = (seed * 1_103_515_245 + 12_345) % 2_147_483_648; seed }).collect();
    xs.sort();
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
fn show<T: std::fmt::Display>(name: &str, f: impl Fn() -> T) {
    let t = Instant::now();
    println!("{name} {}", f());
    println!("{}", t.elapsed().as_millis());
}
fn main() {
    show("gravity", run_bodies);
    show("matrix", run_matrix);
    show("primes", run_primes);
    show("sparks", run_sparks);
    show("fractal", run_fractal);
    show("maze", || (0..40).map(|s| walk_maze(black_box(400), 400, s)).sum::<i64>());
    show("life", run_life);
    show("words", run_words);
    show("sort", run_sort);
    show("shapes", run_shapes);
    show("fib", || fib(black_box(38)));
}
