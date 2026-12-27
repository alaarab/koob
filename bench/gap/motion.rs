struct Unit {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
}

fn run(seed: i64) -> i64 {
    let mut units: Vec<_> = (0..4096).map(|i| Unit {
        x: i as f64, y: seed as f64,
        vx: ((i + seed) % 7) as f64 / 8.0,
        vy: ((i - seed) % 5) as f64 / 8.0,
    }).collect();
    for tick in 0..96 {
        let wind = (tick % 9 - 4) as f64 / 128.0;
        for u in &mut units {
            u.vx += wind;
            u.vy += 0.015625;
            u.x += u.vx;
            u.y += u.vy;
        }
    }
    units.iter().map(|u| ((u.x - u.y + u.vx + u.vy) * 128.0) as i64).sum()
}
