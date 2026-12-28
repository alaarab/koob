struct Walker {
    x: usize,
    y: usize,
    home: bool,
}

const SIDE: usize = 48;

fn around(at: usize) -> [usize; 4] {
    [at + 1, at - 1, at + SIDE, at - SIDE]
}

pub fn run(seed: i64) -> i64 {
    let mut rng = seed;
    let mut steps: Vec<i32> = (0..SIDE * SIDE)
        .map(|i| {
            rng = (rng * 48271) % 2147483647;
            let (x, y) = (i % SIDE, i / SIDE);
            let edge = x == 0 || y == 0 || x == SIDE - 1 || y == SIDE - 1;
            if edge || (rng >> 12) % 4 == 0 { -2 } else { -1 }
        })
        .collect();
    let gate = SIDE + 1;
    steps[gate] = 0;
    let mut queue = vec![gate];
    let mut head = 0;
    while head < queue.len() {
        let at = queue[head];
        for next in around(at) {
            if steps[next] == -1 {
                steps[next] = steps[at] + 1;
                queue.push(next);
            }
        }
        head += 1;
    }
    let mut taken = vec![false; steps.len()];
    let mut crowd: Vec<Walker> = queue[1..]
        .iter()
        .rev()
        .step_by(3)
        .take(300)
        .map(|&at| {
            taken[at] = true;
            Walker { x: at % SIDE, y: at / SIDE, home: false }
        })
        .collect();
    let mut waited = 0;
    let mut result = 0;
    for tick in 1..=200 {
        for w in crowd.iter_mut().filter(|w| !w.home) {
            let at = w.y * SIDE + w.x;
            let mut best = at;
            for next in around(at) {
                if steps[next] >= 0 && steps[next] < steps[best] && !taken[next] {
                    best = next;
                }
            }
            if best == at {
                waited += 1;
                continue;
            }
            taken[at] = false;
            if best == gate {
                w.home = true;
                result = (result * 31 + tick) % 1000000007;
                continue;
            }
            taken[best] = true;
            w.x = best % SIDE;
            w.y = best / SIDE;
        }
    }
    for w in &crowd {
        result = (result * 31 + (w.x * SIDE + w.y) as i64) % 1000000007;
    }
    result * 100000 + waited
}
