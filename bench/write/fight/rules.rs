#[derive(Clone, Copy)]
pub struct State {
    pub wave: usize,
    pub hp: i64,
    left: i64,
    right: i64,
}

struct Enemy {
    steps: i64,
    hp: i64,
    speed: i64,
}

pub fn valid(s: &str) -> bool {
    (1..=8).contains(&s.len()) && s.bytes().all(|b| matches!(b, b'L' | b'R'))
}

fn fire(enemies: &mut [Enemy], power: i64) {
    if let Some(nearest) = enemies.iter_mut().min_by_key(|e| e.steps) {
        nearest.hp -= power;
    }
}

fn breaches(wave: i64, power: i64, scouts: bool) -> i64 {
    let mut enemies = Vec::new();
    let mut escaped = 0;
    let mut tick = 0;
    while tick <= 6 || !enemies.is_empty() {
        if tick <= 6 && tick % 2 == 0 {
            enemies.push(Enemy { steps: 5, hp: wave + 1, speed: 1 });
        }
        if scouts && matches!(tick, 1 | 5) {
            enemies.push(Enemy { steps: 5, hp: wave, speed: 2 });
        }
        fire(&mut enemies, power);
        enemies.retain_mut(|e| {
            if e.hp <= 0 {
                return false;
            }
            e.steps -= e.speed;
            if e.steps <= 0 {
                escaped += 1;
            }
            e.steps > 0
        });
        tick += 1;
    }
    escaped
}

impl State {
    pub fn fresh() -> Self {
        Self { wave: 0, hp: 8, left: 1, right: 1 }
    }

    pub fn advance(mut self, heavy: u8, upgrade: u8) -> Self {
        self.wave += 1;
        if upgrade == b'L' {
            self.left += 1;
        } else {
            self.right += 1;
        }
        self.hp -= breaches(self.wave as i64, self.left, heavy == b'L');
        self.hp -= breaches(self.wave as i64, self.right, heavy == b'R');
        self.hp = self.hp.max(0);
        self
    }

    pub fn result(self, schedule: &str) -> String {
        let status = if self.hp == 0 {
            "lost".to_owned()
        } else if self.wave == schedule.len() {
            "won".to_owned()
        } else {
            format!("next {}", schedule.as_bytes()[self.wave] as char)
        };
        format!("{} {} {status}", self.wave, self.hp)
    }
}

#[test]
fn nearest_then_earliest() {
    let mut enemies = [
        Enemy { steps: 4, hp: 5, speed: 1 },
        Enemy { steps: 2, hp: 5, speed: 1 },
        Enemy { steps: 2, hp: 5, speed: 2 },
    ];
    fire(&mut enemies, 3);
    assert_eq!(enemies.map(|e| e.hp), [5, 2, 5]);
}
