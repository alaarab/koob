use super::*;
use enemies::{formation, rally, wave_size, Kind::*};
use towers::Weapon::*;

#[test]
fn cannot_sell_twice() {
    let mut g = start();
    assert!(g.build(0, Dart));
    assert!(g.sell(0));
    assert!(!g.sell(0));
}

#[test]
fn occupied_sites_cost_nothing() {
    let mut g = start();
    assert!(g.build(1, Rail));
    let left = g.gold;
    assert!(!g.build(1, Dart));
    assert_eq!(g.gold, left);
}

#[test]
fn outside_the_board() {
    assert!(!start().build(SITES, Frost));
}

#[test]
fn upgrade_accounts_for_gold() {
    let mut g = start();
    assert!(g.build(2, Bomb));
    let balance = g.gold;
    let amount = g.towers[0].price();
    assert!(g.upgrade(0));
    assert_eq!(g.gold, balance - amount);
    assert_eq!(g.towers[0].level, 2);
}

#[test]
fn upgrade_limit() {
    let mut g = start();
    g.gold = 100;
    assert!(g.build(3, Torch));
    for _ in 1..MAX_LEVEL {
        assert!(g.upgrade(0));
    }
    assert!(!g.upgrade(0));
}

#[test]
fn wall_absorbs_a_hit() {
    let mut a = Gate::new();
    assert_eq!(a.breach(4), 0);
    assert_eq!(a.wall, 6);
}

#[test]
fn wall_overflow() {
    let mut a = Gate::new();
    assert_eq!(a.breach(12), 2);
    assert_eq!(a.wall, 0);
}

#[test]
fn trap_fires_once() {
    let mut a = Gate::new();
    let mut e = Enemy::new(Ram, 1, 1);
    a.spring_trap(&mut e);
    a.spring_trap(&mut e);
    assert_eq!(e.hp, e.full - 4);
    assert_eq!(e.stun, 3);
}

#[test]
fn repairs_are_capped() {
    let mut a = Gate::new();
    a.wall = 9;
    let mut gold = 4;
    a.fortify(&mut gold);
    assert_eq!((a.wall, gold), (10, 1));
}

#[test]
fn bot_defends_a_threatened_road() {
    let mut g = start();
    g.foes[0] = Enemy::new(Chief, 2, 1);
    g.alive = 1;
    g.shop();
    assert_eq!(g.towers[0].slot, 2);
}

#[test]
fn emergency_needs_gold() {
    let mut g = start();
    g.gold = 7;
    g.gates[2].wall = 0;
    g.foes[0] = Enemy::new(Ram, 2, 1);
    g.foes[0].x = 90;
    g.alive = 1;
    assert!(!g.emergency());
}

#[test]
fn shield_takes_the_first_hit() {
    let mut e = Enemy::new(Guard, 0, 1);
    e.absorb(5);
    assert_eq!((e.hp, e.shield), (e.full, 1));
}

#[test]
fn runner_is_faster() {
    assert!(Enemy::new(Runner, 0, 1).stride() > Enemy::new(Scout, 0, 1).stride());
}

#[test]
fn slow_skips_an_even_step() {
    let mut e = Enemy::new(Runner, 0, 1);
    e.slow = 2;
    assert_eq!(e.stride(), 0);
}

#[test]
fn wisp_ignores_slow() {
    let mut e = Enemy::new(Wisp, 1, 1);
    e.slow = 3;
    assert!(e.stride() > 0);
}

#[test]
fn poison_blocks_healing() {
    let mut foes = [Enemy::new(Mender, 0, 1), Enemy::new(Scout, 0, 1)];
    foes[1].hp = 2;
    foes[1].poison = 1;
    rally(&mut foes, 0);
    assert_eq!(foes[1].hp, 2);
}

#[test]
fn captain_protects_its_lane() {
    let mut foes = [Enemy::new(Captain, 0, 1), Enemy::new(Scout, 1, 1)];
    rally(&mut foes, 0);
    assert_eq!((foes[0].shield, foes[1].shield), (1, 0));
}

#[test]
fn chief_closes_every_third_wave() {
    assert!(formation(3, 5, true) == Chief);
}

#[test]
fn first_wave_starts_immediately() {
    let mut g = start();
    g.schedule();
    assert_eq!((g.round, g.left), (1, wave_size(1) - 1));
}

#[test]
fn blast_reaches_nearby_enemies() {
    let mut foes = [Enemy::new(Scout, 0, 1); 3];
    foes[2].x = 40;
    Tower::new(0, Bomb).blast(&mut foes, 0);
    assert!(foes[1].hp < foes[1].full);
    assert_eq!(foes[2].hp, foes[2].full);
}

#[test]
fn chain_stops_after_two_jumps() {
    let e = Enemy::new(Scout, 0, 1);
    let mut foes = [e; 4];
    Tower::new(0, Storm).chain(&mut foes, 0);
    assert!(foes[2].hp < e.hp);
    assert_eq!(foes[3].hp, e.hp);
}

#[test]
fn frost_extinguishes_fire() {
    let mut e = Enemy::new(Giant, 0, 1);
    e.burn = 2;
    Tower::new(0, Frost).strike(&mut e, 0);
    assert!(e.burn == 0 && e.stun == 2 && e.slow > 0);
}

#[test]
fn venom_lasts() {
    let mut e = Enemy::new(Giant, 0, 1);
    Tower::new(0, Venom).strike(&mut e, 0);
    e.ailment();
    assert_eq!(e.poison, 8);
}

#[test]
fn giant_resists_knockback() {
    let mut e = Enemy::new(Giant, 0, 1);
    e.x = 20;
    Tower::new(0, Hammer).strike(&mut e, 0);
    assert_eq!(e.x, 20);
}

#[test]
fn beacon_marks_without_damage() {
    let mut e = Enemy::new(Scout, 0, 1);
    Tower::new(0, Beacon).strike(&mut e, 0);
    assert!(e.mark > 0 && e.hp == e.full);
}

#[test]
fn mint_collects_without_a_target() {
    let mut g = start();
    assert!(g.build(0, Mint));
    let balance = g.gold;
    g.shoot();
    assert_eq!(g.gold, balance + 1);
}

#[test]
fn ordinary_towers_stay_in_their_lane() {
    assert!(!Tower::new(0, Dart).within(&Enemy::new(Scout, 1, 1)));
}

#[test]
fn dead_enemies_cannot_escape() {
    let mut g = start();
    g.foes[0] = Enemy::new(Ram, 0, 1);
    g.alive = 1;
    g.foes[0].hp = 0;
    g.foes[0].x = FINISH;
    g.settle();
    assert_eq!((g.kills, g.lost, g.alive), (1, 0, 0));
}

#[test]
fn mission_pays_once() {
    let mut g = start();
    g.round = 2;
    g.offer();
    for _ in 0..40 {
        g.evaluate();
    }
    assert_eq!(g.task.wins, 1);
}

#[test]
fn leak_loses_hold_mission() {
    let mut g = start();
    g.round = 2;
    g.offer();
    g.lost += 1;
    for _ in 0..20 {
        g.evaluate();
    }
    assert_eq!(g.task.wins, 0);
}
