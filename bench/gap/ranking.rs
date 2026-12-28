struct Entry {
    id: i64,
    score: i64,
}

pub fn run(seed: i64) -> i64 {
    let mut draw = seed;
    let mut entries: Vec<_> = (0..4096)
        .map(|id| {
            draw = draw * 48271 % 2147483647;
            Entry {
                id,
                score: draw % 1000,
            }
        })
        .collect();
    entries.sort_by_key(|p| -p.score);
    entries.iter().fold(0, |result, p| {
        (result * 31 + p.id * 1000 + p.score) & 0xffffffff
    })
}
