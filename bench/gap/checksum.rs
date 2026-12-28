struct Piece {
    x: i64,
    y: i64,
    hp: i64,
    target: i64,
}

fn add(h: u64, value: i64) -> u64 {
    value.to_le_bytes().iter().fold(h, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3))
}

pub fn run(seed: i64) -> i64 {
    let mut rng = seed;
    let mut pieces: Vec<Piece> = (0..400)
        .map(|i| {
            rng = (rng * 48271) % 2147483647;
            let target = if rng % 7 == 0 { -1 } else { i };
            Piece { x: rng % 9000 - 4500, y: (rng >> 9) % 9000, hp: rng >> 18, target }
        })
        .collect();
    let mut h = 0xcbf29ce484222325;
    for _ in 0..8 {
        for p in &mut pieces {
            p.x += p.hp & 7;
            h = [p.x, p.y, p.hp, p.target].into_iter().fold(h, add);
        }
    }
    h as i64
}
