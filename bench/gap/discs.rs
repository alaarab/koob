#[derive(Clone, Copy)]
struct Point {
    x: f64,
    y: f64,
}

struct Disc {
    at: Point,
    radius: f64,
    hp: i32,
}

fn touch(from: Point, step: Point, disc: &Disc) -> Option<f64> {
    let (x, y) = (from.x - disc.at.x, from.y - disc.at.y);
    let c = x * x + y * y - disc.radius * disc.radius;
    if c <= 0.0 {
        return Some(0.0);
    }
    let a = step.x * step.x + step.y * step.y;
    let b = x * step.x + y * step.y;
    let inside = b * b - a * c;
    if b >= 0.0 || inside < 0.0 {
        return None;
    }
    let t = (-b - inside.sqrt()) / a;
    (t <= 1.0).then_some(t)
}

pub fn run(seed: i64) -> i64 {
    let mut rng = seed;
    let mut next = || {
        rng = (rng * 48271) % 2147483647;
        rng
    };
    let mut discs: Vec<Disc> = (0..64)
        .map(|_| {
            let r = next();
            let at = Point { x: (r % 1024) as f64, y: ((r >> 10) % 1024) as f64 };
            Disc { at, radius: 4.0 + ((r >> 20) % 16) as f64, hp: 20 }
        })
        .collect();
    let mut result = 0;
    for _ in 0..24 {
        for _ in 0..64 {
            let r = next();
            let step = Point {
                x: ((r >> 4) % 257 - 128) as f64 * 0.5,
                y: ((r >> 14) % 257 - 128) as f64 * 0.5 + 0.25,
            };
            let mut at = Point { x: (r % 1024) as f64, y: ((r >> 9) % 1024) as f64 };
            for _ in 0..8 {
                let mut first: Option<(usize, f64)> = None;
                for (i, disc) in discs.iter().enumerate().filter(|(_, d)| d.hp > 0) {
                    if let Some(t) = touch(at, step, disc) {
                        if first.map_or(true, |(_, best)| t < best) {
                            first = Some((i, t));
                        }
                    }
                }
                if let Some((hit, t)) = first {
                    discs[hit].hp -= 1;
                    result = (result * 31 + hit as i64 * 4096 + (t * 4096.0) as i64) % 1000000007;
                    break;
                }
                at = Point { x: at.x + step.x, y: at.y + step.y };
            }
        }
        for d in &mut discs {
            d.at.x = if d.at.x < 1000.0 { d.at.x + 7.5 } else { 0.0 };
        }
    }
    result
}
