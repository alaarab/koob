use super::*;
use enemies::Kind::{Chief, Giant};

#[derive(Clone, Copy, Default, PartialEq)]
#[repr(i32)]
pub enum Weapon {
    #[default]
    Dart,
    Frost,
    Bomb,
    Torch,
    Rail,
    Mint,
    Storm,
    Venom,
    Hammer,
    Beacon,
}
use Weapon::*;

impl Weapon {
    pub fn color(self) -> i32 {
        match self {
            Dart => 0xffe2ab,
            Frost => 0x60dcff,
            Bomb => 0xff8460,
            Torch => 0xffbe5c,
            Rail => 0xedf3f7,
            Mint => 0xffd451,
            Storm => 0xb4a7ff,
            Venom => 0x80ed92,
            Hammer => 0xb59881,
            Beacon => 0xff86c2,
        }
    }
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Tower {
    pub slot: usize,
    pub kind: Weapon,
    pub level: i32,
    pub cool: i32,
    pub heat: i32,
    pub shots: i32,
    pub flash: i32,
    pub aim: i32,
    pub spent: i32,
}

pub fn site_x(slot: usize) -> i32 {
    15 + 23 * (slot / LANES) as i32
}

impl Tower {
    pub fn new(slot: usize, kind: Weapon) -> Self {
        Self { slot, kind, level: 1, spent: cost(), ..Self::default() }
    }

    pub fn reload_time(&self) -> i32 {
        let base = match self.kind {
            Dart => 3,
            Frost => 5,
            Bomb => 8,
            Torch => 4,
            Rail => 10,
            Mint => 20,
            Storm => 6,
            Venom => 5,
            Hammer => 8,
            Beacon => 4,
        };
        let delay = if self.heat >= 6 { 2 } else { 0 };
        (base + delay - self.level / 2).max(2)
    }

    pub fn radius(&self) -> i32 {
        let base = match self.kind {
            Dart => 12,
            Frost => 10,
            Bomb => 16,
            Torch => 8,
            Rail => 36,
            Mint => 0,
            Storm => 14,
            Venom => 18,
            Hammer => 6,
            Beacon => 20,
        };
        base + 4 * reach() + self.level
    }

    pub fn within(&self, e: &Enemy) -> bool {
        if e.hp <= 0 || self.kind == Mint {
            return false;
        }
        let gap = (self.slot % LANES).abs_diff(e.lane) as i32;
        if gap > 0 && !matches!(self.kind, Beacon | Rail) {
            return false;
        }
        gap <= 1 && (site_x(self.slot) - e.x).abs() + 12 * gap <= self.radius()
    }

    pub fn select(&self, foes: &[Enemy]) -> Option<usize> {
        let mut best: Option<usize> = None;
        for (i, e) in foes.iter().enumerate() {
            if self.within(e) && best.is_none_or(|b| prefer(e.x, foes[b].x)) {
                best = Some(i);
            }
        }
        best
    }

    pub fn strike(&self, e: &mut Enemy, extra: i32) {
        let marked = if e.mark > 0 { 2 } else { 0 };
        let power = self.level + marked + extra;
        match self.kind {
            Rail => e.hp -= power * 2 + damage(),
            Beacon => e.mark = 6 + self.level,
            Dart => {
                e.hp = impact(e.hp);
                if self.level > 1 || extra > 0 {
                    e.absorb(power - 1);
                }
            }
            _ => e.absorb(damage() + power),
        }
        match self.kind {
            Frost => {
                if e.burn > 0 {
                    e.burn = 0;
                    e.stun = 2;
                }
                e.slow = 4 + self.level;
            }
            Torch => {
                if e.slow > 0 {
                    e.slow = 0;
                    e.hp -= 2;
                }
                e.burn = 5 + self.level;
            }
            Venom => e.poison = 8 + self.level,
            Hammer => {
                if !matches!(e.kind, Giant | Chief) {
                    e.x = (e.x - 3 * self.level).max(0);
                }
                e.stun = 1;
            }
            _ => {}
        }
    }

    pub fn blast(&self, foes: &mut [Enemy], index: usize) {
        let center = foes[index];
        for (i, e) in foes.iter_mut().enumerate() {
            if i == index || e.hp <= 0 {
                continue;
            }
            let gap = e.lane.abs_diff(center.lane) as i32;
            let distance = (e.x - center.x).abs() + 12 * gap;
            if distance > 10 + self.level {
                continue;
            }
            let power = if distance < 5 { 2 * self.level } else { self.level };
            e.absorb(power + damage());
        }
    }

    pub fn chain(&self, foes: &mut [Enemy], index: usize) {
        let center = foes[index];
        let mut hits = 0;
        for (i, e) in foes.iter_mut().enumerate() {
            if i == index || e.hp <= 0 || e.lane.abs_diff(center.lane) > 1 {
                continue;
            }
            if (e.x - center.x).abs() > 18 {
                continue;
            }
            e.absorb((damage() + self.level - hits).max(1));
            hits += 1;
            if hits > self.level {
                break;
            }
        }
    }

    pub fn cool_down(&mut self) {
        self.flash = (self.flash - 1).max(0);
        self.cool = (self.cool - 1).max(0);
        self.heat = (self.heat - 1).max(0);
    }

    pub fn discharge(&mut self, aim: i32) {
        self.shots += 1;
        self.flash = 2;
        self.aim = aim;
        self.heat = (self.heat + 4).min(10);
        self.cool = self.reload_time();
    }
}

impl Enemy {
    pub fn absorb(&mut self, power: i32) {
        let blocked = self.shield.min(power);
        self.shield -= blocked;
        self.hp -= power - blocked;
    }
}

impl Game {
    pub fn shoot(&mut self) {
        let extra = bonus(self) + i32::from(self.pulse > 0);
        let foes = &mut self.foes[..self.alive];
        for t in &mut self.towers[..self.built] {
            t.cool_down();
            if t.cool > 0 {
                continue;
            }
            if t.kind == Mint {
                self.gold += t.level;
                t.discharge(site_x(t.slot));
                continue;
            }
            let Some(index) = t.select(foes) else { continue };
            let aim = foes[index].x;
            t.strike(&mut foes[index], extra);
            match t.kind {
                Bomb => t.blast(foes, index),
                Storm => t.chain(foes, index),
                _ => {}
            }
            t.discharge(aim);
        }
    }
}
