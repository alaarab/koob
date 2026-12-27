use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Clone)]
struct Unit {
    _x: i64,
    _y: i64,
    hp: i64,
    gear: Rc<Vec<i64>>,
}

fn units(n: i64) -> Vec<Unit> {
    (0..n)
        .map(|i| Unit { _x: i, _y: i * 3, hp: i & 255, gear: Rc::new(vec![i, i + 1]) })
        .collect()
}

fn predict(n: i64, ticks: i64) -> i64 {
    let all = Rc::new(units(n));
    let mut score = 0;
    for t in 0..ticks {
        let mut next = Rc::clone(&all);
        let i = (t * 7919 % n) as usize;
        if t & 63 == 0 {
            Rc::make_mut(&mut Rc::make_mut(&mut next)[i].gear)[0] += t;
        }
        score += next[i].gear[0] + all[i].gear[0];
    }
    score
}

fn visible(n: i64, ticks: i64) -> i64 {
    let mut score = 0;
    for t in 0..ticks {
        let mut queue = Vec::new();
        for i in 0..n {
            let x = (i * 7919 + t) & 65535;
            if x < 44000 {
                queue.push((x, i ^ t));
            }
        }
        for (x, y) in queue {
            score += x ^ y;
        }
    }
    score
}

fn direct(n: i64, ticks: i64) -> i64 {
    let mut score = 0;
    for t in 0..ticks {
        for i in 0..n {
            let x = (i * 7919 + t) & 65535;
            if x < 44000 {
                score += x ^ (i ^ t);
            }
        }
    }
    score
}

fn damage(n: i64, ticks: i64, stride: i64) -> i64 {
    let mut hp = BTreeMap::new();
    for i in 0..n {
        hp.insert(i * stride + 100, i & 255);
    }
    let mut score = 0;
    for t in 0..ticks {
        score += hp[&((t * 7919 % n) * stride + 100)];
    }
    score
}

// An alternative to the ordered map with the same layout as the runtime.
fn sorted(n: i64, ticks: i64, stride: i64) -> i64 {
    let keys: Vec<_> = (0..n).map(|i| i * stride + 100).collect();
    let hp: Vec<_> = (0..n).map(|i| i & 255).collect();
    let mut score = 0;
    for t in 0..ticks {
        let key = (t * 7919 % n) * stride + 100;
        score += hp[keys.binary_search(&key).unwrap()];
    }
    score
}

fn scan(n: i64, ticks: i64, wide: bool) -> i64 {
    let all = units(n);
    let hp: Vec<_> = all.iter().map(|u| u.hp).collect();
    let mut score = 0;
    if wide {
        for t in 0..ticks {
            score += all[(t * 7919 % n) as usize].hp;
        }
    } else {
        for t in 0..ticks {
            score += hp[(t * 7919 % n) as usize];
        }
    }
    score
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let n = args[2].parse().unwrap();
    let ticks = args[3].parse().unwrap();
    let score = match args[1].as_str() {
        "visible" => visible(n, ticks),
        "direct" => direct(n, ticks),
        "dense" | "sparse" => {
            let stride = if args[1] == "dense" { 1 } else { 97 };
            if args.len() > 4 { sorted(n, ticks, stride) } else { damage(n, ticks, stride) }
        }
        "wide" | "compact" => scan(n, ticks, args[1] == "wide"),
        "slice" | "assign" => predict(n, ticks),
        _ => panic!("unknown workload"),
    };
    println!("{score}");
}
