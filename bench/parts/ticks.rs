#[derive(Default)]
struct Timer {
    at: i64,
}

impl Timer {
    fn try_use(&mut self, tick: i64, delay: i64) -> bool {
        if delay <= 0 || tick < self.at {
            return false;
        }
        self.at = tick + delay;
        true
    }

    fn take_due(&mut self, tick: i64, period: i64) -> i64 {
        if period <= 0 || tick < self.at {
            return 0;
        }
        if tick == self.at {
            self.at += period;
            return 1;
        }
        let count = 1 + (tick - self.at) / period;
        self.at += count * period;
        count
    }
}

pub fn ticks(seed: i64) -> i64 {
    let mut score = 0;
    for unit in 0..128 {
        let phase = (unit + (seed & 15)) & 15;
        let mut attack = Timer::default();
        let mut poison = Timer { at: phase };
        for tick in 0..600 {
            if attack.try_use(tick, 15 + phase) {
                score += tick + unit;
            }
            let hits = poison.take_due(tick, 20);
            if hits > 0 {
                score -= hits * (tick + 1);
            }
        }
    }
    score
}
