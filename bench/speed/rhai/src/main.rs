//! The enemies of ../lang/enemies.koob, with the rules in Rhai. As in Amper, the script runs
//! once for each enemy and tick, and keeps its state in script variables.
use rhai::{Dynamic, Engine, Scope, AST, CallFnOptions};
use std::time::Instant;

const SCRIPT: &str = r#"
fn physics(dt, tick, players) {
    let speed = 2.0;
    mode = "patrol";
    let dx = if tick % 120 < 60 { speed } else { -speed };
    for p in players {
        let gap = p - x;
        if abs(gap) < 1.0 {
            mode = "attack";
            dx = 0.0;
            if wait == 0 { hits += 1; wait = 30; }
            break;
        }
        if abs(gap) < 6.0 {
            mode = "chase";
            dx = if gap < 0.0 { -speed } else { speed };
        }
    }
    if wait > 0 { wait -= 1; }
    x += dx * dt;
}
"#;

fn main() {
    let ticks: i64 = 200;
    let engine = Engine::new();
    // Script functions can't see outer variables, so Amper gives each entity a scope.
    let ast: AST = engine.compile(SCRIPT.replace("fn physics(dt, tick, players) {", "").trim_end().trim_end_matches('}')).unwrap();
    let players: Vec<Dynamic> = (0..4).map(|i| Dynamic::from(i as f64 * 25.0 + 10.0)).collect();
    let mut enemies: Vec<Scope> = (0..1000i64)
        .map(|i| {
            let mut s = Scope::new();
            s.push("x", (i * 7919 % 1000) as f64 * 0.1).push("mode", "patrol").push("wait", 0i64).push("hits", 0i64);
            s.push("dt", 1.0f64 / 60.0).push("tick", 0i64).push("players", players.clone());
            s
        })
        .collect();
    let _ = CallFnOptions::new();
    let start = Instant::now();
    for t in 0..ticks {
        for (i, s) in enemies.iter_mut().enumerate() {
            s.set_value("tick", t + i as i64);
            let keep = s.len();
            engine.run_ast_with_scope(s, &ast).unwrap();
            s.rewind(keep);
        }
    }
    let per = start.elapsed().as_nanos() as f64 / (ticks * 1000) as f64;
    println!("{}", enemies.iter().map(|s| s.get_value::<i64>("hits").unwrap()).sum::<i64>());
    println!("{per:.0} ns for each enemy and tick");
}
