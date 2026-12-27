struct Ball {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
}

pub fn run(seed: i64) -> i64 {
    let mut balls = Vec::with_capacity(256);
    let mut rng = seed;
    for _ in 0..256 {
        rng = (rng * 48271) % 2147483647;
        balls.push(Ball {
            x: (rng % 640) as f64,
            y: (64 + (rng >> 10) % 256) as f64,
            vx: ((rng >> 18) % 97) as f64 * 0.125 - 6.0,
            vy: (rng >> 24) as f64 * 0.0625,
        });
    }
    for _ in 0..240 {
        for b in &mut balls {
            b.vy -= 0.25;
            b.x += b.vx;
            b.y += b.vy;
            if b.x < 0.0 || b.x > 640.0 {
                b.x = if b.x < 0.0 { -b.x } else { 1280.0 - b.x };
                b.vx *= -0.875;
            }
            if b.y < 0.0 {
                b.y = -b.y;
                b.vy *= -0.75;
                b.vx *= 0.9375;
            }
        }
    }
    let mut result = 0;
    for b in balls {
        result += (b.x * 1024.0) as i64 + (b.y * 1024.0) as i64 * 1048576;
        result += (b.vx * 1024.0) as i64 * 31 + (b.vy * 1024.0) as i64 * 127;
    }
    result
}
