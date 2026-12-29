
impl Game {
    pub fn draw(&self) {
        rect(0, 0, 480, 336, 0x101928);
        self.paint();
        let settings = damage() + 8 * speed() + 32 * cost() + 256 * reach() + 1024 * wave();
        let rules = ready(cost()) as i32 + 2 * prefer(1, 2) as i32 + 4 * impact(0);
        rect(432, 300, 48, 36, 0x200000 + settings + rules * 8192 + bonus(&start()) * 524288);
        rect(384, 300, 48, 36, self.tick);
    }
}

#[test]
fn shots_do_damage() {
    assert!(damage() > 0);
}

#[test]
fn wave_fits() {
    assert!((1..=10).contains(&wave()));
}

#[test]
fn need_energy() {
    assert!(!ready(0));
}

#[test]
fn targets_tie() {
    assert!(!prefer(2, 2));
}

#[test]
fn hit_cannot_heal_healthy_enemy() {
    assert!(impact(5) <= 6);
}

#[test]
fn clock() {
    let mut g = start();
    for _ in 0..120 {
        g.step();
    }
    assert_eq!(g.tick, 120);
}
