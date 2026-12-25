// The game in ../../examples/swarm, as ordinary Rust. Only the parts that change the state.
use std::time::Instant;
const W: f64 = 900.0;
const H: f64 = 560.0;
const MOST: usize = 20_000;
const CELL: f64 = 12.0;
const COLUMNS: usize = 77;
const ROWS: usize = 49;

#[derive(Clone, Copy)]
struct Bug { x: f64, y: f64, vx: f64, vy: f64, health: f64, hit: f64, kind: i64 }
#[derive(Clone, Copy)]
struct Shot { x: f64, y: f64, vx: f64, vy: f64, left: f64, power: i64 }
#[derive(Clone, Copy)]
struct Spark { x: f64, y: f64, vx: f64, vy: f64, left: f64, #[allow(dead_code)] color: i64 }
struct Grid { first: Vec<usize>, order: Vec<usize> }
struct World { x: f64, y: f64, health: f64, bugs: Vec<Bug>, shots: Vec<Shot>, sparks: Vec<Spark>, time: f64, reload: f64, killed: i64, made: i64 }

fn noise(n: i64) -> f64 {
    let mut z = (n as u64).wrapping_add(0x9e3779b97f4a7c15);
    z = (z ^ z >> 30).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ z >> 27).wrapping_mul(0x94d049bb133111eb);
    ((z ^ z >> 31) >> 11) as f64 / (1u64 << 53) as f64
}
fn cell_of(x: f64, y: f64) -> usize {
    let cx = (x / CELL + 1.0).max(0.0).min((COLUMNS - 1) as f64) as usize;
    let cy = (y / CELL + 1.0).max(0.0).min((ROWS - 1) as f64) as usize;
    cy * COLUMNS + cx
}
fn sort_into_cells(bugs: &[Bug]) -> Grid {
    let cells: Vec<usize> = bugs.iter().map(|b| cell_of(b.x, b.y)).collect();
    let mut first = vec![0; COLUMNS * ROWS + 1];
    for &c in &cells { first[c + 1] += 1; }
    for c in 0..COLUMNS * ROWS { first[c + 1] += first[c]; }
    let mut next = first.clone();
    let mut order = vec![0; cells.len()];
    for (i, &c) in cells.iter().enumerate() {
        order[next[c]] = i;
        next[c] += 1;
    }
    Grid { first, order }
}
fn move_bug(b: &Bug, i: usize, bugs: &[Bug], grid: &Grid, x: f64, y: f64, seconds: f64) -> Bug {
    let (mut px, mut py) = (0.0, 0.0);
    let cx = ((b.x / CELL).floor() as i64).min(COLUMNS as i64 - 3).max(0) as usize;
    let cy = ((b.y / CELL).floor() as i64).min(ROWS as i64 - 3).max(0) as usize;
    for row in cy..cy + 3 {
        let from = grid.first[row * COLUMNS + cx];
        let to = grid.first[row * COLUMNS + cx + 3].min(from + 12);
        for k in from..to {
            let j = grid.order[k];
            if j != i {
                let dx = b.x - bugs[j].x;
                let dy = b.y - bugs[j].y;
                let d = dx * dx + dy * dy;
                if d < 64.0 {
                    let push = (64.0 - d) / (d + 1.0);
                    px += dx * push;
                    py += dy * push;
                }
            }
        }
    }
    let (tx, ty) = (x - b.x, y - b.y);
    let far = (tx * tx + ty * ty).sqrt() + 0.001;
    let speed = 26.0 + b.kind as f64 * 9.0;
    let vx = b.vx * 0.9 + (tx / far * speed + px.clamp(-60.0, 60.0)) * 0.1;
    let vy = b.vy * 0.9 + (ty / far * speed + py.clamp(-60.0, 60.0)) * 0.1;
    Bug { x: b.x + vx * seconds, y: b.y + vy * seconds, vx, vy, health: b.health, hit: (b.hit - seconds).max(0.0), kind: b.kind }
}
fn nearest(w: &World, grid: &Grid, x: f64, y: f64, reach: i64) -> Option<usize> {
    let (mut best, mut least) = (None, 1.0e12);
    let (cx, cy) = ((x / CELL + 1.0).floor() as i64, (y / CELL + 1.0).floor() as i64);
    for row in (cy - reach).max(0) as usize..=(cy + reach).min(ROWS as i64 - 1) as usize {
        let left = (cx - reach).max(0) as usize;
        let right = (cx + reach).min(COLUMNS as i64 - 1) as usize;
        for k in grid.first[row * COLUMNS + left]..grid.first[row * COLUMNS + right + 1] {
            let b = &w.bugs[grid.order[k]];
            let (dx, dy) = (b.x - x, b.y - y);
            let d = dx * dx + dy * dy;
            if d < least && b.health > 0.0 { least = d; best = Some(grid.order[k]); }
        }
    }
    best
}
fn new_bug(n: i64) -> Bug {
    let side = (noise(n * 4) * 4.0) as i64;
    let along = noise(n * 4 + 1);
    let out = 10.0 + noise(n * 4 + 2) * 60.0;
    let x = if side == 0 { -out } else if side == 1 { W + out } else { along * W };
    let y = if side == 2 { -out } else if side == 3 { H + out } else { along * H };
    let kind = (noise(n * 4 + 3) * 3.0) as i64;
    Bug { x, y, vx: 0.0, vy: 0.0, health: 1.0 + kind as f64, hit: 0.0, kind }
}
fn burst(w: &mut World, x: f64, y: f64, count: i64) {
    for i in 0..count {
        if w.sparks.len() >= 6000 { break }
        let n = w.killed * 16 + i + w.shots.len() as i64;
        let turn = noise(n) * 6.283;
        let speed = 30.0 + noise(n + 7919) * 130.0;
        w.sparks.push(Spark { x, y, vx: turn.cos() * speed, vy: turn.sin() * speed, left: 0.25 + noise(n + 104729) * 0.3, color: 0 });
    }
}
fn update(w: &mut World, seconds: f64) {
    w.time += seconds;
    let wanted = MOST;
    for _ in 0..100 {
        if w.bugs.len() >= wanted { break }
        w.bugs.push(new_bug(w.made));
        w.made += 1;
    }
    let grid = sort_into_cells(&w.bugs);
    let (x, y) = (w.x, w.y);
    let moved: Vec<Bug> = w.bugs.iter().enumerate().map(|(i, b)| move_bug(b, i, &w.bugs, &grid, x, y, seconds)).collect();
    let old = std::mem::replace(&mut w.bugs, moved);
    w.reload -= seconds;
    if w.reload <= 0.0 {
        w.reload = 0.09;
        let turn = nearest(w, &grid, x, y, 14).map_or(w.time * 3.0, |at| (old[at].y - y).atan2(old[at].x - x));
        let count = 3 + ((w.time / 2.0) as i64).min(57);
        for i in 0..count {
            let a = turn + (i as f64 - (count - 1) as f64 / 2.0) * (6.283 / count as f64).min(0.12);
            w.shots.push(Shot { x, y, vx: a.cos() * 420.0, vy: a.sin() * 420.0, left: 1.2, power: 3 });
        }
    }
    for s in &mut w.shots { s.x += s.vx * seconds; s.y += s.vy * seconds; s.left -= seconds; }
    for i in 0..w.shots.len() {
        let s = w.shots[i];
        let c = cell_of(s.x, s.y);
        for k in grid.first[c]..grid.first[c + 1] {
            let j = grid.order[k];
            let b = w.bugs[j];
            if b.health > 0.0 && (b.x - s.x).abs() < 7.0 && (b.y - s.y).abs() < 7.0 {
                w.bugs[j].health -= 1.0;
                w.bugs[j].hit = 0.08;
                w.bugs[j].vx += s.vx * 0.15;
                w.bugs[j].vy += s.vy * 0.15;
                w.shots[i].power -= 1;
                if s.power <= 1 { w.shots[i].left = 0.0; }
                if b.health <= 1.0 { w.killed += 1; burst(w, b.x, b.y, 6); }
                break;
            }
        }
    }
    w.shots.retain(|s| s.left > 0.0 && s.x > -20.0 && s.x < W + 20.0 && s.y > -20.0 && s.y < H + 20.0);
    w.bugs.retain(|b| b.health > 0.0);
    for s in &mut w.sparks { s.x += s.vx * seconds; s.y += s.vy * seconds; s.left -= seconds; }
    w.sparks.retain(|s| s.left > 0.0);
    let close = w.bugs.iter().filter(|b| (b.x - x).hypot(b.y - y) < 13.0).count();
    if close > 1_000_000 { w.health = 0.0; }
}
fn main() {
    let mut w = World { x: W / 2.0, y: H / 2.0, health: 1e6, bugs: vec![], shots: vec![], sparks: vec![], time: 70.0, reload: 0.0, killed: 0, made: 0 };
    for _ in 0..600 { update(&mut w, 1.0 / 60.0); }
    let t = Instant::now();
    for _ in 0..600 { update(&mut w, 1.0 / 60.0); }
    println!("{:.2} ms, {} bugs, {} killed, health {}", t.elapsed().as_secs_f64() / 0.6, w.bugs.len(), w.killed, w.health);
}
