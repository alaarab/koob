use std::collections::BTreeMap;

struct TickEvents<T> {
    tick: i64,
    pending: BTreeMap<i64, Vec<T>>,
}

impl<T> TickEvents<T> {
    fn enqueue_at(&mut self, tick: i64, item: T) -> bool {
        if tick < self.tick {
            return false;
        }
        self.pending.entry(tick).or_default().push(item);
        true
    }

    fn next_events(&mut self) -> Vec<T> {
        let now = self.tick;
        self.tick += 1;
        self.pending.remove(&now).unwrap_or_default()
    }
}

pub fn events(seed: i64) -> i64 {
    let mut q = TickEvents {
        tick: 0,
        pending: BTreeMap::new(),
    };
    let mut total = 0;
    for tick in 0..71 {
        if tick < 64 {
            for actor in 0..8 {
                let hit = (seed & 65535) + tick * 8 + actor;
                q.enqueue_at(tick + ((hit ^ (hit >> 3)) & 7), hit);
            }
        }
        for (i, hit) in q.next_events().into_iter().enumerate() {
            total += (tick + 1) * (i as i64 + 1) * hit;
        }
    }
    total
}
