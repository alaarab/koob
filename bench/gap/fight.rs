#[derive(Clone, Copy)]
struct Unit {
    x: i64,
    y: i64,
    hp: i64,
}

pub fn run(seed: i64) -> i64 {
    let mut units = Vec::with_capacity(500);
    let mut rng = seed;
    for _ in 0..500 {
        rng = (rng * 48271) % 2147483647;
        units.push(Unit {
            x: rng % 256,
            y: (rng >> 8) % 256,
            hp: 30,
        });
    }
    for _ in 0..6 {
        for i in 0..units.len() {
            let u = units[i];
            if u.hp <= 0 {
                continue;
            }
            let mut target = None;
            let mut best = 1000000;
            let start = if i < 250 { 250 } else { 0 };
            for (j, v) in units[start..start + 250].iter().enumerate() {
                if v.hp <= 0 {
                    continue;
                }
                let dx = v.x - u.x;
                let dy = v.y - u.y;
                let d = dx * dx + dy * dy;
                if d < best {
                    best = d;
                    target = Some(start + j);
                }
            }
            let Some(j) = target else { continue };
            if best <= 64 {
                units[j].hp -= 10;
            } else {
                units[i].x += (units[j].x - u.x).clamp(-2, 2);
                units[i].y += (units[j].y - u.y).clamp(-2, 2);
            }
        }
    }
    units.iter().enumerate().map(|(i, u)| {
        (i as i64 + 1) * (u.x + 256 * u.y + 65536 * u.hp)
    }).sum()
}
