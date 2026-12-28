//! Replay a deterministic host against a saved sequence of decisions.
//! Recreate the world on every edit, even after a bad rule or a failed tick.
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::time::{Duration, Instant};

const HELP: &str = "Usage: [--watch] [[--seed N] [--ticks N] [--record FILE] | --replay FILE]
By default check 100 ticks from seed 1 once. Tick and unit indices start at zero.
--record writes the reference decisions to a new file. --replay uses a saved run.
--watch checks each edit until Ctrl-C.";

struct Wave<const N: usize> {
    seed: u64,
    decisions: Vec<[i64; N]>,
}

impl<const N: usize> Wave<N> {
    fn write(&self, path: &str) -> io::Result<()> {
        let mut out = io::BufWriter::new(fs::File::create_new(path)?);
        writeln!(out, "wave-v1 {} {} {N}", self.seed, self.decisions.len())?;
        for row in &self.decisions {
            for x in row {
                write!(out, "{x} ")?;
            }
            writeln!(out)?;
        }
        out.flush()
    }

    fn read(text: &str) -> Result<Self, String> {
        let mut lines = text.lines();
        let header: Vec<_> = lines.next().unwrap_or("").split_whitespace().collect();
        let ["wave-v1", seed, ticks, units] = header[..] else { return Err("invalid wave header".into()) };
        let seed = seed.parse().map_err(|_| "invalid seed")?;
        let ticks = ticks.parse::<usize>().map_err(|_| "invalid tick count")?;
        if ticks == 0 || units.parse::<usize>() != Ok(N) || lines.clone().count() != ticks {
            return Err(format!("expected {ticks} nonempty ticks of {N} units"));
        }
        let mut decisions = vec![];
        for (t, line) in lines.enumerate() {
            let mut fields = line.split_whitespace();
            let mut row = [0; N];
            for (i, x) in row.iter_mut().enumerate() {
                *x = fields.next().and_then(|s| s.parse().ok())
                    .ok_or_else(|| format!("invalid decision at tick {t}, unit {i}"))?;
            }
            if fields.next().is_some() {
                return Err(format!("extra decision at tick {t}"));
            }
            decisions.push(row);
        }
        Ok(Self { seed, decisions })
    }

    fn check<S>(&self, mut state: S, mut tick: impl FnMut(&mut S) -> Result<[i64; N], String>) -> Result<(), String> {
        for (t, expected) in self.decisions.iter().enumerate() {
            let got = tick(&mut state).map_err(|e| format!("tick {t}: {e}"))?;
            if let Some(i) = got.iter().zip(expected).position(|(a, b)| a != b) {
                return Err(format!("tick {t}, unit {i}: expected {}, got {}", expected[i], got[i]));
            }
        }
        Ok(())
    }
}

pub fn run<S, R, const N: usize>(
    path: &Path, args: &[String], start: impl Fn(u64) -> S, reference: impl Fn(&mut S) -> [i64; N],
    load: impl Fn(&Path) -> Result<R, String>, tick: impl Fn(&R, &mut S) -> Result<[i64; N], String>,
) -> Result<(), String> {
    let mut args = args.iter().map(String::as_str);
    let (mut seed, mut ticks, mut record, mut replay) = (None, None, None, None);
    let mut watch = false;
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{flag} needs a value"));
        match flag {
            "--seed" => seed = Some(value()?.parse().map_err(|_| "invalid seed")?),
            "--ticks" => ticks = Some(value()?.parse::<usize>().map_err(|_| "invalid tick count")?),
            "--record" => record = Some(value()?),
            "--replay" => replay = Some(value()?),
            "--watch" => watch = true,
            "--help" => { println!("{HELP}"); return Ok(()) }
            _ => return Err(format!("unknown option {flag}\n{HELP}")),
        }
    }
    let wave = if let Some(file) = replay {
        if seed.is_some() || ticks.is_some() || record.is_some() {
            return Err(HELP.into());
        }
        let text = fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
        Wave::read(&text).map_err(|e| format!("{file}: {e}"))?
    } else {
        let seed = seed.unwrap_or(1);
        let ticks = ticks.unwrap_or(100);
        if ticks == 0 { return Err("need at least one tick".into()) }
        let mut state = start(seed);
        let mut decisions = Vec::new();
        decisions.try_reserve_exact(ticks).map_err(|e| e.to_string())?;
        decisions.extend((0..ticks).map(|_| reference(&mut state)));
        let wave = Wave { seed, decisions };
        if let Some(file) = record {
            wave.write(file).map_err(|e| format!("{file}: {e}"))?;
        }
        wave
    };

    if watch { println!("Watching {}", path.display()); }
    // Compare contents too. Some filesystems give two quick saves the same timestamp.
    let snapshot = || (fs::metadata(path).and_then(|m| m.modified()).ok(), fs::read(path).ok());
    let mut last_save = None;
    loop {
        let before = watch.then(snapshot);
        let now = Instant::now();
        let result = load(path).and_then(|rule| wave.check(start(wave.seed), |s| tick(&rule, s)));
        let mut time = format!("{:.2} ms to load and check", now.elapsed().as_secs_f64() * 1000.);
        // The initial file might be days old. Use its timestamp only after a new save.
        let saved = before.as_ref().and_then(|(stamp, _)| *stamp);
        if last_save.is_some() && saved != last_save {
            if let Some(age) = saved.and_then(|stamp| stamp.elapsed().ok()) {
                time += &format!(", {:.2} ms since save", age.as_secs_f64() * 1000.);
            }
        }
        last_save = saved;
        match result {
            Ok(()) => println!("seed {} matched {} ticks ({time})", wave.seed, wave.decisions.len()),
            Err(e) if watch => eprintln!("seed {}: {e} ({time})", wave.seed),
            Err(e) => return Err(format!("seed {}: {e} ({time})", wave.seed)),
        }
        let Some(before) = before else { return Ok(()) };
        while snapshot() == before {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_difference() {
        let wave = Wave::<2>::read("wave-v1 7 3 2\n1 2\n2 3\n4 5\n").unwrap();
        let error = wave.check(0, |i| { *i += 1; Ok([*i, 2]) }).unwrap_err();
        assert_eq!(error, "tick 1, unit 1: expected 3, got 2");
    }

    #[test]
    fn reject_broken_recordings() {
        for bad in ["", "wave-v1 1 0 2", "wave-v1 1 1 1\n2", "wave-v1 1 2 2\n3 4", "wave-v1 1 1 2\n3 4 5", "wave-v1 1 1 2\n3 ?"] {
            assert!(Wave::<2>::read(bad).is_err(), "{bad}");
        }
    }
}
