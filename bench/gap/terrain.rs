pub fn run(seed: i64) -> i64 {
    const SIDE: usize = 128;
    let mut cells = Vec::with_capacity(SIDE * SIDE);
    let mut next = vec![1_i64; SIDE * SIDE];
    let mut draw = seed;
    for y in 0..SIDE {
        for x in 0..SIDE {
            draw = draw * 48271 % 2147483647;
            let border = x == 0 || y == 0 || x == SIDE - 1 || y == SIDE - 1;
            cells.push(i64::from(border || draw % 100 < 46));
        }
    }
    for _ in 0..6 {
        for y in 1..SIDE - 1 {
            for x in 1..SIDE - 1 {
                let i = y * SIDE + x;
                let above = cells[i - SIDE - 1] + cells[i - SIDE] + cells[i - SIDE + 1];
                let row = cells[i - 1] + cells[i] + cells[i + 1];
                let below = cells[i + SIDE - 1] + cells[i + SIDE] + cells[i + SIDE + 1];
                next[i] = i64::from(above + row + below >= 5);
            }
        }
        std::mem::swap(&mut cells, &mut next);
    }
    cells.iter().enumerate().map(|(i, wall)| (i as i64 + 1) * wall).sum()
}
