pub fn run(seed: i64) -> i64 {
    use std::collections::{BTreeMap, BTreeSet};

    let mut counts = BTreeMap::<i64, i64>::new();
    let mut rare = BTreeSet::new();
    let mut draw = seed;
    for _ in 0..4096 {
        draw = draw * 48271 % 2147483647;
        let id = draw % 1024;
        *counts.entry(id).or_default() += 1;
        if draw & 4096 != 0 && id & 3 == 0 {
            rare.insert(id);
        }
    }
    let mut result = 0;
    for (id, count) in counts {
        result = (result * 31 + id * 100 + count) & 0xffffffff;
    }
    for id in rare {
        result = (result * 31 + id) & 0xffffffff;
    }
    result
}
