fn shortest_path(w: usize, walls: &[bool], from: usize, to: usize) -> Vec<usize> {
    let n = walls.len();
    if w == 0 || n % w != 0 || from >= n || to >= n || walls[from] || walls[to] {
        return vec![];
    }
    if from == to {
        return vec![from];
    }
    const UNSEEN: usize = usize::MAX;
    let mut parent: Vec<_> = walls
        .iter()
        .map(|&wall| if wall { UNSEEN - 1 } else { UNSEEN })
        .collect();
    parent[from] = from;
    let mut queue = Vec::with_capacity(n);
    queue.push(from);
    let mut head = 0;
    while head < queue.len() && parent[to] == UNSEEN {
        let i = queue[head];
        let x = i % w;
        if x + 1 < w && parent[i + 1] == UNSEEN {
            parent[i + 1] = i;
            queue.push(i + 1);
        }
        if i + w < n && parent[i + w] == UNSEEN {
            parent[i + w] = i;
            queue.push(i + w);
        }
        if x > 0 && parent[i - 1] == UNSEEN {
            parent[i - 1] = i;
            queue.push(i - 1);
        }
        if i >= w && parent[i - w] == UNSEEN {
            parent[i - w] = i;
            queue.push(i - w);
        }
        head += 1;
    }
    if parent[to] == UNSEEN {
        return vec![];
    }
    let mut route = vec![to];
    let mut at = to;
    while at != from {
        at = parent[at];
        route.push(at);
    }
    route.reverse();
    route
}

pub fn path(seed: i64) -> i64 {
    let mut state = seed as u32;
    let mut walls = Vec::new();
    for i in 0..768 {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        walls.push(i % 32 != 0 && i < 736 && state < 0x40000000);
    }
    let mut result = 0u32;
    for tile in shortest_path(32, &walls, 0, 767) {
        result = result.wrapping_mul(31).wrapping_add(tile as u32);
    }
    i64::from(result)
}
