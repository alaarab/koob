use std::hint::black_box;
use std::time::Instant;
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
fn tick(l: &mut Level, seconds: f64) {
    let speed = 2.0;
    for (i, e) in l.enemies.iter_mut().enumerate() {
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
fn main() {
    let a = Instant::now();
    println!("{}", fib(black_box(40)));
    println!("{}", a.elapsed().as_millis());
    let b = Instant::now();
    println!("{}", collatz(black_box(3_000_000)));
    println!("{}", b.elapsed().as_millis());
    let c = Instant::now();
    let mut l = level(black_box(1000));
    for _ in 0..20000 { tick(&mut l, 1.0 / 60.0); }
    println!("{}", total(&l));
    println!("{}", c.elapsed().as_millis());
    let d = Instant::now();
    let mut past = vec![level(black_box(1000))];
    for t in 0..1000 {
        let mut l = if past.len() == 9 { past[1].clone() } else { past[0].clone() };
        past.clear();
        past.push(l.clone());
        while past.len() < (t + 2).min(9) { tick(&mut l, 1.0 / 60.0); past.push(l.clone()); }
    }
    println!("{}", total(past.last().unwrap()));
    println!("{}", d.elapsed().as_millis());
}
