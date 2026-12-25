//! What a game engine in Rust does with a script: runs its rules at every tick, takes
//! snapshots, goes back, and takes over new code while the game runs.
//!
//!     cargo run --release --example engine
use koob::{Script, Value, NAME};
use std::time::Instant;

fn main() -> Result<(), String> {
    let rules = std::fs::read_to_string(format!("examples/engine/rules.{NAME}")).map_err(|e| e.to_string())?;
    let file = std::env::temp_dir().join(format!("rules-{}.{NAME}", std::process::id()));
    let save = |text: &str| std::fs::write(&file, text).map_err(|e| e.to_string());
    save(&rules)?;

    let t = Instant::now();
    let mut script = Script::load(&file)?;
    println!("load and compile   {:>9.1} ms", t.elapsed().as_secs_f64() * 1e3);

    let step = |s: &Script, w: Value| s.call("step", [w, (1.0 / 60.0).into()]);
    let mut world = script.call("start", [1000.into()])?;
    let t = Instant::now();
    for _ in 0..2000 {
        world = step(&script, world)?;
    }
    println!("1 enemy, 1 tick    {:>9.1} ns", t.elapsed().as_secs_f64() * 1e9 / 2e6);

    let mut small = script.call("start", [1.into()])?;
    let t = Instant::now();
    for _ in 0..100_000 {
        small = step(&script, small)?;
    }
    println!("call with 1 enemy  {:>9.1} ns", t.elapsed().as_secs_f64() * 1e9 / 1e5);

    // Rollback: keep every state, then go back 8 ticks and play them again.
    let mut past = vec![world.clone()];
    let t = Instant::now();
    for i in 0..200 {
        let next = step(&script, past[i].clone())?;
        past.push(next);
    }
    println!("tick and snapshot  {:>9.1} us for 1,000 enemies", t.elapsed().as_secs_f64() * 1e6 / 200.0);
    let t = Instant::now();
    let mut again = past[192].clone();
    for _ in 0..8 {
        again = step(&script, again)?;
    }
    println!("go back 8 ticks    {:>9.1} us", t.elapsed().as_secs_f64() * 1e6);
    assert!(again == past[200] && again.hash() == past[200].hash());

    let hits = script.call("hits", [world.clone()])?.int();
    save(&rules.replace("SPEED = 2\n", "SPEED = 50\n"))?;
    let t = Instant::now();
    // Accept the new code only if both the world and the next tick are ready.
    let Some((kept, tick)) = script.reload_with(|next| {
        Ok((next.adopt(&world)?, next.quick::<(Value, f64), Value>("step")?))
    })? else { return Err("the rules did not change".into()) };
    world = kept;
    println!("reload, keep state {:>9.1} ms", t.elapsed().as_secs_f64() * 1e3);
    assert_eq!(script.call("hits", [world.clone()])?.int(), hits);
    world = tick.call((world, 1.0 / 60.0))?;
    println!("enemy 0 is now {:?}", world.get("enemies.0")?);

    std::fs::remove_file(&file).map_err(|e| e.to_string())
}
