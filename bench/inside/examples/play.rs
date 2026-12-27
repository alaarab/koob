//! Edit rules/damage.koob and press Enter to run the next tick in the same process.
//! cargo run --release --manifest-path bench/inside/Cargo.toml --example play --features live
#[path = "../src/model.rs"]
mod model;
use koob::{Engine, Script, Value};
use model::Source;
use std::path::Path;
use std::time::Instant;

fn play(mut script: Script, edit: Option<(&Path, &Path, &str)>) -> Result<(), String> {
    let mut state = script.list(&vec![Source { x: 3., y: 4., power: 60., radius: 1. }; 6400])?;
    let bind = |s: &Script| s.quick::<(&Value, f64, f64), f64>("damage");
    let mut rule = bind(&script)?;
    println!("Damage {:.2}", rule.call((state.value(), 0., 0.))?);
    let Some((file, source, types)) = edit else { return Ok(()) };

    println!("Edit {} and press Enter to reload. Type q to stop.", source.display());
    for line in std::io::stdin().lines() {
        if line.map_err(|e| e.to_string())?.trim() == "q" {
            break;
        }
        let start = Instant::now();
        let result = save(file, source, types).and_then(|_| script.reload_with(|next| {
            let state = next.adopt(state.value())?.into_list::<Source>()?;
            let rule = bind(next)?;
            let hit = rule.call((state.value(), 0., 0.))?;
            Ok((state, rule, hit))
        }));
        let hit = match result {
            Ok(Some((new, tick, hit))) => {
                (state, rule) = (new, tick);
                hit
            }
            other => {
                if let Err(why) = other {
                    eprintln!("Keeping the last good rule. {why}");
                }
                rule.call((state.value(), 0., 0.))?
            }
        };
        println!("Damage {hit:.2} in {:.2} ms", start.elapsed().as_secs_f64() * 1000.);
    }
    Ok(())
}

// Put generated types last so errors have the line numbers of the edited file.
fn save(file: &Path, source: &Path, types: &str) -> Result<(), String> {
    let code = std::fs::read_to_string(source).map_err(|e| e.to_string())?;
    std::fs::write(file, code + "\n" + types).map_err(|e| e.to_string())
}

fn main() -> Result<(), String> {
    if !Script::LIVE {
        let script = Script::built(koob::built!("rules"), Engine::default())?;
        return play(script, None);
    }
    let source = std::env::args_os().nth(1).map(std::path::PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("rules/damage.koob"));
    let mut types = koob::Declarations::default();
    types.add::<Source>()?;
    let types = types.source();
    let dir = std::env::temp_dir().join(format!("inside-play-{}", std::process::id()));
    std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let file = dir.join(format!("damage.{}", koob::NAME));
    let result = save(&file, &source, &types).and_then(|_| Script::load_restricted(&file))
        .and_then(|script| play(script, Some((&file, &source, &types))));
    std::fs::remove_dir_all(dir).map_err(|e| e.to_string())?;
    result
}
