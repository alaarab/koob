use super::*;

#[derive(Clone, Copy, Default, PartialEq)]
#[repr(i32)]
pub enum Kind {
    #[default]
    Scout,
    Runner,
    Guard,
    Mender,
    Giant,
    Wisp,
    Lancer,
    Captain,
    Ram,
    Chief,
}
use Kind::*;

impl Kind {
    pub fn color(self) -> i32 {
        match self {
            Scout => 0xf5c89e,
            Runner => 0xeef79a,
            Guard => 0x99b6df,
            Mender => 0x4eec98,
            Giant => 0xfa9a5a,
            Wisp => 0xc7a4ef,
            Lancer => 0xffda46,
            Captain => 0xff8dba,
            Ram => 0x99989f,
            Chief => 0xff4747,
        }
    }

    pub fn health(self) -> i32 {
        match self {
            Scout => 7,
            Runner => 5,
            Guard => 10,
            Mender => 9,
            Giant => 22,
            Wisp => 6,
            Lancer => 12,
            Captain => 15,
            Ram => 20,
            Chief => 36,
        }
    }

    pub fn bounty(self) -> i32 {
        match self {
            Chief => 8,
            Giant | Ram => 4,
            Scout | Runner => 1,
            _ => 2,
        }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Enemy {
    pub kind: Kind,
    pub lane: usize,
    pub x: i32,
    pub hp: i32,
    pub full: i32,
    pub shield: i32,
    pub slow: i32,
    pub burn: i32,
    pub poison: i32,
    pub stun: i32,
    pub mark: i32,
    pub age: i32,
}

impl Enemy {
    pub fn new(kind: Kind, lane: usize, round: i32) -> Self {
        let hp = kind.health() + (round * 2).min(40);
        let shield = match kind {
            Guard => 6,
            Chief => 10,
            _ => 0,
        };
        Self { kind, lane, hp, full: hp, shield, ..Self::default() }
    }

    pub fn stride(&self) -> i32 {
        if self.stun > 0 || (self.slow > 0 && self.age % 2 == 0 && self.kind != Wisp) {
            return 0;
        }
        match self.kind {
            Runner => speed() + 2,
            Giant | Ram => 1,
            Lancer if self.age % 6 == 0 => speed() + 4,
            Wisp if self.x < 40 => speed() + 1,
            _ => speed(),
        }
    }

    pub fn ailment(&mut self) {
        if self.burn > 0 {
            if self.age % 2 == 0 {
                self.hp -= 1;
            }
            self.burn -= 1;
        }
        if self.poison > 0 {
            if self.age % 3 == 0 {
                self.hp -= 2;
            }
            self.poison -= 1;
        }
        self.slow = (self.slow - 1).max(0);
        self.stun = (self.stun - 1).max(0);
        self.mark = (self.mark - 1).max(0);
    }
}

pub fn formation(round: i32, index: i32, last: bool) -> Kind {
    if round == 1 && index == 1 {
        return Scout;
    }
    if last && round % 3 == 0 {
        return Chief;
    }
    if index == 0 && round % 4 == 0 {
        return Captain;
    }
    let kinds = [Scout, Runner, Guard, Mender, Giant, Wisp, Lancer, Captain, Ram];
    kinds[((index * 3 + round - 1) % 9) as usize]
}

pub fn wave_size(round: i32) -> i32 {
    2 * (wave() + (round / 3).min(8))
}

pub fn rally(foes: &mut [Enemy], i: usize) {
    let leader = foes[i];
    if leader.hp <= 0 || leader.age % 6 != 0 || !matches!(leader.kind, Mender | Captain) {
        return;
    }
    for e in foes {
        if e.lane != leader.lane || (e.x - leader.x).abs() > 16 || e.hp <= 0 {
            continue;
        }
        match leader.kind {
            Mender if e.poison == 0 => e.hp = (e.hp + 2).min(e.full),
            Captain => e.shield = (e.shield + 1).min(8),
            _ => {}
        }
    }
}

impl Game {
    pub fn schedule(&mut self) {
        if self.rest > 0 {
            self.rest -= 1;
            return;
        }
        if self.left == 0 {
            self.round += 1;
            self.offer();
            self.left = wave_size(self.round);
            self.delay = 0;
            self.sent = 0;
            self.gold += 2;
        }
        if self.delay > 0 {
            self.delay -= 1;
            return;
        }
        if self.alive == LIMIT {
            return;
        }
        let lane = (self.sent / 2 + self.round - 1) as usize % LANES;
        let kind = formation(self.round, self.sent, self.left == 1);
        self.foes[self.alive] = Enemy::new(kind, lane, self.round);
        self.alive += 1;
        self.left -= 1;
        self.sent += 1;
        self.delay = if self.sent % 2 == 0 { 2 } else { 0 };
        if self.left == 0 {
            self.rest = 12;
        }
    }

    pub fn march(&mut self) {
        let foes = &mut self.foes[..self.alive];
        for e in &mut *foes {
            e.age += 1;
            e.x += e.stride();
            e.ailment();
            if e.kind == Chief && e.age % 8 == 0 {
                e.stun = 0;
                e.slow = 0;
            }
            if e.hp > 0 && e.x >= 90 {
                self.gates[e.lane].spring_trap(e);
            }
        }
        for i in 0..foes.len() {
            rally(foes, i);
        }
    }

    pub fn settle(&mut self) {
        let mut kept = 0;
        for i in 0..self.alive {
            let e = self.foes[i];
            if e.hp <= 0 {
                self.kills += 1;
                self.streak += 1;
                self.best = self.best.max(self.streak);
                self.gold += e.kind.bounty();
                self.points += 10 + self.streak.min(20);
                if self.streak % 8 == 0 {
                    self.pulse = 4;
                }
            } else if e.x >= FINISH {
                self.streak = 0;
                self.lost += 1;
                let hit = match e.kind {
                    Chief => 6,
                    Ram => 4,
                    _ => 1,
                };
                self.lives = (self.lives - self.gates[e.lane].breach(hit)).max(0);
            } else {
                self.foes[kept] = e;
                kept += 1;
            }
        }
        self.alive = kept;
    }
}
