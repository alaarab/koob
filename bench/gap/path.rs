pub fn run(seed: i64) -> i64 {
    let start = 129;
    let goal = 126 * 128 + 126;
    let mut prev = Vec::with_capacity(128 * 128);
    let mut rng = seed;
    for y in 0..128 {
        for x in 0..128 {
            rng = (rng * 48271) % 2147483647;
            let edge = x == 0 || x == 127 || y == 0 || y == 127;
            let open = (x == 1 && y <= 64) || y == 64 || (x == 126 && y >= 64);
            prev.push(if edge || (!open && rng % 5 == 0) { -2 } else { -1 });
        }
    }
    let mut queue = vec![start];
    prev[start as usize] = start;
    let mut head = 0;
    while head < queue.len() {
        let here = queue[head];
        head += 1;
        if here == goal {
            break;
        }
        for step in [-128, -1, 1, 128] {
            let next = here + step;
            if prev[next as usize] == -1 {
                prev[next as usize] = here;
                queue.push(next);
            }
        }
    }
    let mut at = goal;
    let mut result = 0;
    let mut distance = 0;
    while at != start {
        distance += 1;
        result += at * distance;
        at = prev[at as usize];
    }
    result
}
