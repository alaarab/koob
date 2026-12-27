//! Independent matches can run on separate cores, even when a tick must be sequential.
use rayon::prelude::*;

pub fn matches(n: i64, all: bool, play: impl Fn(i64) -> i64 + Sync + Send) -> i64 {
    if all { (0..n).into_par_iter().map(play).sum() } else { (0..n).map(play).sum() }
}

#[derive(Clone, Copy)]
struct Fighter { hp: i64, target: usize, stun: i64, burn: i64 }
pub fn fight(seed: i64) -> i64 {
    let mut team: [Fighter; 200] = std::array::from_fn(|i| Fighter { hp: 100, target: (i + 101) % 200, stun: 0, burn: 0 });
    let mut score = 0;
    for tick in 0..500 {
        for i in 0..team.len() {
            let mut u = team[i];
            if u.burn > 0 { u.hp -= 2; u.burn -= 1; }
            if u.hp <= 0 {
                u.hp = 100;
                u.stun = 5;
                u.burn = 0;
                score += i as i64 + tick;
            }
            if u.stun > 0 { u.stun -= 1; }
            else {
                if team[u.target].hp <= 0 || tick % 17 == 0 {
                    u.target = (i + 1 + 2 * ((seed as usize + tick as usize + i) % 100)) % 200;
                }
                let hit = (seed + i as i64 * 7 + tick) % 23;
                let other = &mut team[u.target];
                other.hp -= 1 + hit % 5;
                if hit == 0 { other.stun = 3; }
                if hit == 1 { other.burn = 6; }
            }
            team[i] = u;
        }
    }
    score + team.iter().map(|u| u.hp + u.target as i64 + u.stun + u.burn).sum::<i64>()
}

struct Disc { x: i64, y: i64, r: i64, vx: i64, vy: i64 }
pub fn contacts(seed: i64) -> i64 {
    let mut discs: Vec<_> = (0..384).map(|i| Disc {
        x: (i * 31 + seed) % 512, y: i * 191 % 512, r: 3 + i % 6, vx: 1 + i % 5, vy: 1 + i % 7,
    }).collect();
    let mut hits = 0;
    for _ in 0..16 {
        for d in &mut discs {
            d.x = (d.x + d.vx) % 512;
            d.y = (d.y + d.vy) % 512;
        }
        for (i, a) in discs.iter().enumerate() {
            for b in &discs[i+1..] {
                let (dx, dy, r) = (a.x - b.x, a.y - b.y, a.r + b.r);
                hits += i64::from(dx * dx + dy * dy <= r * r);
            }
        }
    }
    hits
}

pub fn path(seed: i64) -> i64 {
    const GOAL: usize = 64 * 66 + 64;
    let mut parent = [usize::MAX; 66 * 66];
    for (i, p) in parent.iter_mut().enumerate() {
        let edge = !(66..65 * 66).contains(&i) || i % 66 == 0 || i % 66 == 65;
        if edge || (i * 7919 + seed as usize * 97) % 101 < 17 { *p = 0; }
    }
    parent[67] = 67;
    parent[GOAL] = usize::MAX;
    let mut queue = std::collections::VecDeque::from([67usize]);
    while parent[GOAL] == usize::MAX {
        let Some(here) = queue.pop_front() else { return 0 };
        for to in [here + 1, here + 66, here - 1, here - 66] {
            if parent[to] == usize::MAX {
                parent[to] = here;
                queue.push_back(to);
            }
        }
    }
    let (mut sum, mut at) = (0, GOAL);
    while at != 67 {
        sum += at as i64;
        at = parent[at];
    }
    sum
}

pub fn rules(seed: i64) -> i64 {
    let table: [_; 256] = std::array::from_fn(|i| {
        let i = i as i64;
        (5 + i % 19, i % 11, 1 + i % 8)
    });
    let (mut total, mut next) = (0, seed);
    for i in 0..100_000 {
        let (damage, shield, delay) = table[((next + i * 31) % 256) as usize];
        total += (damage - shield).max(0);
        next += delay;
    }
    total + next
}

fn advance(hp: &mut [i64], input: i64) -> i64 {
    let mut sum = 0;
    for (i, v) in hp.iter_mut().enumerate() {
        *v = (*v + input + i as i64) % 101;
        sum += *v;
    }
    sum
}
pub fn replay(seed: i64) -> i64 {
    let mut hp = [100; 200];
    let mut total = 0;
    for tick in 0..1000 {
        let saved = hp;
        total += advance(&mut hp, tick + seed);
        hp = saved;
        total += advance(&mut hp, tick + seed + 1);
    }
    total
}
