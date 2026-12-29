use super::*;
use enemies::Kind::*;
use towers::Weapon::{self, *};

#[derive(Clone, Copy)]
#[repr(C)]
pub struct Gate {
    pub wall: i32,
    pub trap: i32,
    pub wait: i32,
    pub leaks: i32,
    pub pressure: i32,
}

impl Gate {
    pub fn new() -> Self {
        Self { wall: 10, trap: 1, wait: 0, leaks: 0, pressure: 0 }
    }

    pub fn spring_trap(&mut self, e: &mut Enemy) {
        if self.trap == 0 || self.wait > 0 {
            return;
        }
        e.hp -= 4;
        e.stun = 3;
        self.trap -= 1;
        self.wait = 5;
    }

    pub fn breach(&mut self, hit: i32) -> i32 {
        let blocked = self.wall.min(hit);
        self.wall -= blocked;
        self.leaks += 1;
        hit - blocked
    }

    pub fn fortify(&mut self, gold: &mut i32) {
        if self.wall < 10 && *gold >= 3 {
            *gold -= 3;
            self.wall = (self.wall + 4).min(10);
        }
    }
}

impl Enemy {
    pub fn danger(&self) -> i32 {
        let risk = 1 + self.x / 10 + match self.kind {
            Chief | Ram => 5,
            Runner | Lancer => 2,
            _ => 0,
        };
        if self.stun > 0 { risk / 2 } else { risk }
    }
}

impl Tower {
    pub fn price(&self) -> i32 {
        let premium = if matches!(self.kind, Rail | Mint) { 2 } else { 0 };
        cost() + self.level * 2 + premium
    }

    fn priority(&self, gate: &Gate) -> i32 {
        let mut score = (MAX_LEVEL - self.level) * 5 + gate.pressure;
        if self.kind == Mint {
            score = 3;
        }
        if self.kind == Beacon {
            score -= 4;
        }
        if self.shots >= 10 {
            score += 2;
        }
        score
    }
}

fn choose_weapon(slot: usize) -> Weapon {
    let plan = [
        Dart, Frost, Bomb, Torch, Rail,
        Storm, Venom, Hammer, Beacon, Mint,
        Bomb, Torch, Frost, Dart, Hammer,
        Rail, Storm, Venom, Rail, Bomb,
    ];
    plan[slot]
}

impl Game {
    pub fn maintain(&mut self) {
        for gate in &mut self.gates {
            gate.wait = (gate.wait - 1).max(0);
            if gate.wait == 0 && gate.trap == 0 && self.gold >= 5 {
                self.gold -= 2;
                gate.trap += 1;
            }
            if gate.wall <= 4 {
                gate.fortify(&mut self.gold);
            }
        }
        if self.lives < 50 && self.gold >= 20 {
            self.gold -= 10;
            self.lives += 1;
        }
    }

    fn occupied(&self, slot: usize) -> bool {
        self.towers[..self.built].iter().any(|t| t.slot == slot)
    }

    pub fn build(&mut self, slot: usize, kind: Weapon) -> bool {
        if slot >= SITES || !ready(self.gold) || self.occupied(slot) {
            return false;
        }
        self.gold -= cost();
        self.towers[self.built] = Tower::new(slot, kind);
        self.built += 1;
        true
    }

    pub fn upgrade(&mut self, index: usize) -> bool {
        let Some(t) = self.towers[..self.built].get_mut(index) else { return false };
        let amount = t.price();
        if t.level >= MAX_LEVEL || amount > self.gold {
            return false;
        }
        self.gold -= amount;
        t.spent += amount;
        t.level += 1;
        t.cool = 0;
        true
    }

    pub fn sell(&mut self, index: usize) -> bool {
        if index >= self.built {
            return false;
        }
        self.gold += self.towers[index].spent / 2;
        self.towers.copy_within(index + 1..self.built, index);
        self.built -= 1;
        true
    }

    pub fn survey(&mut self) {
        for a in &mut self.gates {
            a.pressure = 10 - a.wall;
        }
        for e in &self.foes[..self.alive] {
            self.gates[e.lane].pressure += e.danger();
        }
        for t in &self.towers[..self.built] {
            if t.kind != Mint {
                self.gates[t.slot % LANES].pressure -= t.level * 2;
            }
        }
    }

    fn choose_site(&self) -> Option<usize> {
        for row in 0..4 {
            let mut best: Option<usize> = None;
            for (lane, gate) in self.gates.iter().enumerate() {
                if self.occupied(row * LANES + lane) {
                    continue;
                }
                if best.is_none_or(|i| gate.pressure > self.gates[i].pressure) {
                    best = Some(lane);
                }
            }
            if let Some(i) = best {
                return Some(row * LANES + i);
            }
        }
        None
    }

    fn choose_upgrade(&self) -> Option<usize> {
        let mut best = None;
        let mut value = 0;
        for (i, t) in self.towers[..self.built].iter().enumerate() {
            if t.level >= MAX_LEVEL || t.price() > self.gold {
                continue;
            }
            let score = t.priority(&self.gates[t.slot % LANES]);
            if best.is_none() || score > value {
                best = Some(i);
                value = score;
            }
        }
        best
    }

    pub fn emergency(&mut self) -> bool {
        if self.gold < 8 {
            return false;
        }
        for e in &mut self.foes[..self.alive] {
            if e.x < 85 || e.stun > 0 || self.gates[e.lane].wall > 2 {
                continue;
            }
            e.stun = 5;
            e.hp -= 6;
            self.gold -= 8;
            return true;
        }
        false
    }

    pub fn shop(&mut self) {
        self.survey();
        if self.emergency() {
            return;
        }
        if self.built < SITES {
            if let Some(slot) = self.choose_site() {
                self.build(slot, choose_weapon(slot));
            }
        } else if let Some(index) = self.choose_upgrade() {
            self.upgrade(index);
        }
    }
}
