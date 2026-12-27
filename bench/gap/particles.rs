struct Puff {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    life: i64,
}

pub fn run(seed: i64) -> i64 {
    let mut smoke = Vec::new();
    let mut emitted = seed;
    let mut visible = 0;
    for frame in 0..96 {
        for _ in 0..32 {
            emitted = emitted * 48271 % 2147483647;
            smoke.push(Puff {
                x: frame as f64 * 0.5,
                y: 0.0,
                vx: (emitted % 17 - 8) as f64 / 8.0,
                vy: (emitted % 13 + 1) as f64 / 8.0,
                life: 12 + emitted % 32,
            });
        }
        let wind = (frame % 16 - 8) as f64 / 256.0;
        for p in &mut smoke {
            p.vx += wind;
            p.vy += 0.015625;
            p.x += p.vx;
            p.y += p.vy;
            p.life -= 1;
        }
        smoke.retain(|p| p.life > 0);
        visible += smoke.len() as i64;
    }
    for p in smoke {
        visible += ((p.x + p.y) * p.life as f64 * 256.0) as i64;
    }
    visible
}
