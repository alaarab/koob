struct Body {
    x: i64,
    y: i64,
}

pub fn run(seed: i64) -> i64 {
    let mut cells: Vec<Vec<usize>> = vec![Vec::new(); 34 * 34];
    let mut bodies: Vec<Body> = Vec::with_capacity(4096);
    let mut rng = seed;
    let mut contacts = 0;
    for i in 0..4096 {
        rng = (rng * 48271) % 2147483647;
        let x = rng & 1023;
        let y = (rng >> 10) & 1023;
        let cell = (35 + (y >> 5) * 34 + (x >> 5)) as usize;
        for row in [cell - 34, cell, cell + 34] {
            for bucket in &cells[row - 1..=row + 1] {
                for &j in bucket {
                    let b = &bodies[j];
                    if (x - b.x).abs() < 16 && (y - b.y).abs() < 16 {
                        contacts += (i * 4096 + j) as i64;
                    }
                }
            }
        }
        bodies.push(Body { x, y });
        cells[cell].push(i);
    }
    contacts
}
