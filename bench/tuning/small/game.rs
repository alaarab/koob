use super::{mix, rect};

#[derive(Default, Clone, Copy)]
#[repr(C)]
struct Target {
    x: i32,
    y: i32,
    hp: i32,
    slow: i32,
}

#[derive(Default)]
#[repr(C)]
pub struct Game {
    tick: i32,
    score: i32,
    energy: i32,
    cooldown: i32,
    shot_x: i32,
    shot_y: i32,
    targets: [Target; 10],
    count: i32,
}

pub fn start() -> Game {
    Game { energy: 8, ..Game::default() }
}

fn damage() -> i32 { 2 }
fn speed() -> i32 { 1 }
fn cost() -> i32 { 3 }
fn reach() -> i32 { 1 }
fn wave() -> i32 { 4 }
fn ready(gold: i32) -> bool { gold >= cost() }
fn prefer(x: i32, best: i32) -> bool { x > best }
fn impact(hp: i32) -> i32 { (hp - damage()).max(0) + 1 }
fn bonus(_g: &Game) -> i32 { 0 }

impl Game {
    fn turn(&mut self) {
        if self.count == 0 {
            self.count = wave();
            for i in 0..self.count {
                self.targets[i as usize] = Target {
                    x: [1, 2, 7, 9, 4][i as usize], y: [1, 1, 5, 5, 4][i as usize], hp: 2 + (i + 2) % 3, slow: 0,
                };
            }
        }
        self.energy = (self.energy + 1).min(8);
        let targets = &mut self.targets[..self.count as usize];
        if self.cooldown == 0 && ready(self.energy) {
            let mut best = &targets[0];
            for t in &targets[1..] {
                if prefer(t.x, best.x) {
                    best = t;
                }
            }
            self.shot_x = best.x;
            self.shot_y = best.y;
            self.energy -= cost();
            self.cooldown = 2;
        } else {
            self.cooldown = (self.cooldown - 1).max(0);
        }
        let extra = bonus(self);
        let mut kept = 0;
        for i in 0..self.count as usize {
            let mut t = self.targets[i];
            let d = (t.x - self.shot_x).abs() + (t.y - self.shot_y).abs();
            if self.cooldown == 2 && d == 0 {
                t.hp -= damage() + extra;
            } else if (self.cooldown == 2 && d <= reach()) || (self.cooldown == 1 && d == reach() + 1) {
                t.hp = impact(t.hp) - extra;
                t.slow = 3;
            }
            if t.hp <= 0 {
                self.score += 2;
                continue;
            }
            if t.slow % 2 == 0 {
                t.x = (t.x + speed()) % 10;
            }
            t.slow = (t.slow - 1).max(0);
            self.targets[kept] = t;
            kept += 1;
        }
        self.count = kept as i32;
    }

    pub fn step(&mut self) {
        self.tick += 1;
        if self.tick % 6 == 0 {
            self.turn();
        }
    }

    pub fn digest(&self) -> i32 {
        let mut h = mix(mix(mix(self.tick, self.score), self.energy), self.cooldown);
        h = mix(mix(h, self.shot_x), self.shot_y);
        for t in &self.targets[..self.count as usize] {
            h = mix(mix(mix(mix(h, t.x), t.y), t.hp), t.slow);
        }
        h
    }

    pub fn paint(&self) {
        for t in &self.targets[..self.count as usize] {
            rect(t.x * 48 + 2, t.y * 48 + 2, 44, 44, if t.slow > 0 { 0x60dcff } else { 0xff785a });
        }
        if self.cooldown > 0 {
            rect(self.shot_x * 48 + 16, self.shot_y * 48 + 16, 16, 16, 0xffffff);
        }
        rect(0, 288, self.energy * 48, 8, 0xffd451);
    }
}
