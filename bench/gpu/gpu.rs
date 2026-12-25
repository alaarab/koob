//! Finds out from how many items on the graphics card is faster than all cores of the processor, for the three
//! loops in main.koob: cargo run --release --features gpu --example gpu
use std::process::Command;

/// Milliseconds for each step, the hash of the result, and what the card said about itself.
struct Run {
    ms: f64,
    hash: String,
    log: String,
}
fn run(what: &str, n: usize, steps: usize, card: &str) -> Run {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/bench/gpu");
    let mut c = Command::new(std::env::current_exe().unwrap());
    let c = c.args(["run", folder, what, &n.to_string(), &steps.to_string()]).env("KOOB_GPU", card).env("KOOB_GPU_TIMES", "1");
    let out = c.output().unwrap();
    let (text, log) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr).into_owned());
    let Some((ms, hash)) = text.trim().split_once(' ') else {
        eprintln!("{what} with {n} stopped:\n{log}");
        std::process::exit(1)
    };
    Run { ms: ms.parse().unwrap(), hash: hash.into(), log }
}
/// The time that the card spent computing in the loop that counts, which is the last one of each step.
fn busy(log: &str, steps: usize, loops: usize) -> Option<f64> {
    let all: Vec<f64> = log.lines().filter_map(|l| l.split_once("busy ")?.1.strip_suffix(" ms")?.parse().ok()).collect();
    let mut last: Vec<f64> = all.into_iter().rev().step_by(loops).take(steps).collect();
    last.sort_by(f64::total_cmp);
    last.get(last.len() / 2).copied().filter(|&t| t > 0.0)
}

fn main() {
    if std::env::args().len() > 1 {
        // The main thread's stack is small on Windows.
        return std::thread::Builder::new().stack_size(64 << 20).spawn(koob::cli::main).unwrap().join().unwrap();
    }
    let first = run("particles", 1000, 1, "1").log;
    let Some(card) = first.lines().find(|l| l.contains("arithmetic")) else {
        println!("{}", first.lines().rfind(|l| l.contains("card")).unwrap_or("This computer has no graphics card that this can use."));
        return;
    };
    println!("{}", card.trim_start_matches("gpu: "));
    println!("{} threads", std::thread::available_parallelism().map_or(1, |n| n.get()));
    if card.contains(", Cpu)") {
        println!("This card is only simulated by the processor, so its times say nothing about real ones.");
    }
    println!("\nMilliseconds for each step. \"Without moving\" is what is left if the items could stay on the card.\n");
    println!("{:<22}{:>10}{:>12}{:>10}{:>17}", "", "items", "all cores", "card", "without moving");
    let mut same = true;
    for (what, name, sizes, loops) in [
        ("particles", "particles", [1_000, 10_000, 100_000, 1_000_000], 1),
        ("enemies", "enemies, neighbours", [1_000, 10_000, 100_000, 400_000], 2),
        ("gravity", "stars, all pairs", [250, 1_000, 4_000, 16_000], 1),
    ] {
        let (mut wins, mut stays) = (None, None);
        for n in sizes {
            // As many steps as take about a fifth of a second, because the clock only has milliseconds.
            let guess = run(what, n, 3, "0").ms.max(0.02);
            let steps = ((200.0 / guess) as usize).clamp(3, 1000);
            let (cores, card) = (run(what, n, steps, "0"), run(what, n, steps, "1"));
            let busy = busy(&card.log, steps, loops);
            let back = card.log.contains("gpu: gave");
            let equal = cores.hash == card.hash;
            same &= equal;
            let note = if !equal { "  DIFFERENT RESULT" } else if back { "  (some done by the processor)" } else { "" };
            let show = busy.map_or("?".into(), |t| format!("{t:.2}"));
            println!("{name:<22}{n:>10}{:>12.2}{:>10.2}{show:>17}{note}", cores.ms, card.ms);
            wins = wins.or((card.ms < cores.ms).then_some(n));
            stays = stays.or(busy.is_some_and(|t| t < cores.ms).then_some(n));
        }
        let at = |n: Option<usize>| n.map_or("at none of these sizes".into(), |n| format!("from {n} on"));
        println!("  The card wins {}, and {} if the items could stay there.\n", at(wins), at(stays));
    }
    println!("{}", if same { "Every result is the same as the processor's, down to the last bit." } else { "SOME RESULTS DIFFER, so games would not replay the same." });
}
