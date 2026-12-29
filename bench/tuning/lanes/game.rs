use super::{mix, rect};
#[path = "missions.rs"]
mod missions;
#[path = "economy.rs"]
mod economy;
#[path = "enemies.rs"]
mod enemies;
#[path = "towers.rs"]
mod towers;
#[cfg(test)]
#[path = "tests.rs"]
mod tests;

use economy::Gate;
use enemies::Enemy;
use towers::{site_x, Tower};

const LANES: usize = 5;
const SITES: usize = 20;
const FINISH: i32 = 100;
const LIMIT: usize = 64;
const MAX_LEVEL: i32 = 4;

#[repr(C)]
pub struct Game {
    tick: i32,
    gold: i32,
    lives: i32,
    kills: i32,
    lost: i32,
    round: i32,
    left: i32,
    sent: i32,
    delay: i32,
    rest: i32,
    streak: i32,
    best: i32,
    points: i32,
    pulse: i32,
    towers: [Tower; SITES],
    foes: [Enemy; LIMIT],
    gates: [Gate; LANES],
    task: missions::Mission,
    built: usize,
    alive: usize,
}

pub fn start() -> Game {
    Game {
        tick: 0, gold: 13, lives: 50, kills: 0, lost: 0,
        round: 0, left: 0, sent: 0, delay: 0, rest: 0,
        streak: 0, best: 0, points: 0, pulse: 0,
        towers: [Tower::default(); SITES],
        foes: [Enemy::default(); LIMIT],
        gates: [Gate::new(); LANES],
        task: missions::Mission::default(),
        built: 0, alive: 0,
    }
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
    pub fn step(&mut self) {
        self.tick += 1;
        if self.tick % 6 != 0 {
            return;
        }
        if self.tick % 60 == 0 {
            self.gold += 1;
            self.maintain();
        }
        self.schedule();
        if self.tick % 12 == 0 {
            self.shop();
        }
        self.march();
        self.shoot();
        self.settle();
        self.evaluate();
        self.pulse = (self.pulse - 1).max(0);
    }

    pub fn digest(&self) -> i32 {
        let mut h = mix(self.tick, self.gold);
        h = mix(mix(mix(h, self.lives), self.kills), self.lost);
        h = mix(mix(mix(h, self.round), self.left), self.sent);
        h = mix(mix(h, self.delay), self.rest);
        h = mix(mix(mix(mix(h, self.streak), self.best), self.points), self.pulse);
        for a in &self.gates {
            h = mix(mix(mix(h, a.wall), a.trap), a.wait);
            h = mix(mix(h, a.leaks), a.pressure);
        }
        h = mix(h, self.built as i32);
        for t in &self.towers[..self.built] {
            h = mix(mix(mix(h, t.slot as i32), t.kind as i32), t.level);
            h = mix(mix(mix(h, t.cool), t.heat), t.shots);
            h = mix(mix(mix(h, t.flash), t.aim), t.spent);
        }
        h = mix(h, self.alive as i32);
        for e in &self.foes[..self.alive] {
            h = mix(mix(mix(h, e.kind as i32), e.lane as i32), e.x);
            h = mix(mix(mix(h, e.hp), e.full), e.shield);
            h = mix(mix(mix(h, e.slow), e.burn), e.poison);
            h = mix(mix(mix(h, e.stun), e.mark), e.age);
        }
        h = self.task.digest(h);
        h
    }

    pub fn paint(&self) {
        self.mission_bar();
        for (i, gate) in self.gates.iter().enumerate() {
            let y = 8 + i as i32 * 54;
            rect(0, y, 480, 48, 0x223046);
            rect(0, y + 24, 480, 2, 0x394966);
            rect(454, y, 6, gate.wall * 4, 0x57da96);
            if gate.trap > 0 {
                rect(416, y + 21, 8, 8, 0xffd451);
            }
        }
        for t in &self.towers[..self.built] {
            let x = site_x(t.slot) * 4 + 16;
            let y = (t.slot % LANES) as i32 * 54 + 10;
            rect(x, y, 16, 13, t.kind.color());
            rect(x, y + 14, t.level * 4, 2, 0xffffff);
            if t.flash > 0 {
                rect(t.aim * 4 + 16, y + 18, 16, 4, 0xffd451);
            }
        }
        for e in &self.foes[..self.alive] {
            let y = e.lane as i32 * 54 + 34;
            let x = 16 + e.x * 4;
            rect(x, y, 14, 14, e.kind.color());
            rect(x, y + 15, (14 * e.hp + e.full - 1) / e.full, 2, 0x57da96);
            if e.slow > 0 {
                rect(x, y, 14, 3, 0x60dcff);
            }
            if e.burn > 0 {
                rect(x, y + 8, 14, 3, 0xff785a);
            }
        }
        rect(0, 284, (self.gold * 4).min(480), 8, 0xffd451);
        rect(0, 300, self.lives.max(0) * 6, 8, 0xff785a);
    }
}
