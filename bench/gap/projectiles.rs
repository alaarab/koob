struct Shot {
    x: i64,
    y: i64,
    vx: i64,
    vy: i64,
    life: i64,
}

pub fn run(seed: i64) -> i64 {
    let mut shots = Vec::new();
    let mut rng = seed;
    let mut impacts = 0;
    for tick in 0..120 {
        for _ in 0..24 {
            rng = (rng * 48271) % 2147483647;
            shots.push(Shot {
                x: 512 + tick,
                y: 64,
                vx: rng % 33 - 16,
                vy: 8 + (rng >> 8) % 32,
                life: 30 + (rng >> 16) % 60,
            });
        }
        let mut i = 0;
        while i < shots.len() {
            let p = &mut shots[i];
            p.x += p.vx;
            p.y += p.vy;
            p.vy -= 1;
            p.life -= 1;
            if p.y <= 0 || p.life == 0 || p.x < 0 || p.x >= 1024 {
                if p.y <= 0 {
                    impacts += (tick + 1) * p.x;
                }
                shots.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }
    for p in shots {
        impacts += p.x + 1024 * p.y + 1048576 * p.life;
    }
    impacts
}
