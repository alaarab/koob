use super::*;
use towers::Weapon::Mint;

#[derive(Clone, Copy, Default, PartialEq)]
#[repr(i32)]
pub enum Goal {
    #[default]
    Hold,
    Hunt,
    Save,
    Engineer,
    Combo,
}
use Goal::*;

#[derive(Default)]
#[repr(C)]
pub struct Mission {
    pub kind: Goal,
    goal: i32,
    left: i32,
    kills: i32,
    lost: i32,
    levels: i32,
    pub wins: i32,
    chain: i32,
    paid: i32,
}

impl Mission {
    pub fn digest(&self, h: i32) -> i32 {
        let mut value = mix(mix(mix(h, self.kind as i32), self.goal), self.left);
        value = mix(mix(mix(value, self.kills), self.lost), self.levels);
        mix(mix(mix(value, self.wins), self.chain), self.paid)
    }
}

const CAP: i32 = SITES as i32 * MAX_LEVEL;

fn contract(round: i32, levels: i32) -> Goal {
    let kind = [Hold, Hunt, Save, Engineer, Combo][((round - 2) % 5) as usize];
    if kind == Engineer && levels == CAP { Hunt } else { kind }
}

fn threshold(kind: Goal, round: i32, levels: i32) -> i32 {
    match kind {
        Hold => 0,
        Hunt => 8.min(2 + round / 3),
        Save => 40.min(6 + round),
        Engineer => 2.min(CAP - levels),
        Combo => 12.min(round + 1),
    }
}

impl Game {
    fn investment(&self) -> i32 {
        self.towers[..self.built].iter().map(|t| t.level).sum()
    }

    pub fn offer(&mut self) {
        if self.round < 2 {
            return;
        }
        let levels = self.investment();
        let kind = contract(self.round, levels);
        self.task.kind = kind;
        self.task.goal = threshold(kind, self.round, levels);
        self.task.left = 20;
        self.task.kills = self.kills;
        self.task.lost = self.lost;
        self.task.levels = levels;
    }

    fn progress(&self) -> i32 {
        match self.task.kind {
            Hold => self.task.lost - self.lost,
            Hunt => self.kills - self.task.kills,
            Save => self.gold,
            Engineer => self.investment() - self.task.levels,
            Combo => self.streak,
        }
    }

    fn reinforce(&mut self) {
        let gate = self.gates.iter_mut().min_by_key(|a| a.wall).unwrap();
        gate.wall = 10.min(gate.wall + 2);
        gate.trap = 2.min(gate.trap + 1);
        gate.wait = 0;
    }

    fn rally_towers(&mut self) {
        for t in &mut self.towers[..self.built] {
            if t.kind != Mint {
                t.cool /= 2;
                t.heat = 0;
            }
        }
    }

    fn reward(&mut self) {
        self.task.wins += 1;
        self.task.chain += 1;
        let amount = 2 + self.task.chain.min(5);
        self.gold += amount;
        self.task.paid += amount;
        self.points += 5 * amount;
        match self.task.kind {
            Hold => self.reinforce(),
            Save => self.lives = 50.min(self.lives + 1),
            Hunt => self.pulse = 6,
            Engineer => self.rally_towers(),
            Combo => self.points += 2 * self.streak,
        }
    }

    pub fn evaluate(&mut self) {
        if self.task.left == 0 {
            return;
        }
        self.task.left -= 1;
        if self.task.left == 0 {
            if self.progress() >= self.task.goal {
                self.reward();
            } else {
                self.task.chain = 0;
            }
        }
    }

    pub fn mission_bar(&self) {
        if self.task.left > 0 {
            let color = if self.progress() >= self.task.goal { 0x57da96 } else { 0xffbb79 };
            rect(0, 320, self.task.left * 16, 4, color);
        }
    }
}
