mod rules;
use rules::{valid, State};
use std::io::{self, BufWriter, Write};

fn play(words: &[&str]) -> String {
    let (schedule, moves) = match words {
        [s] if valid(s) => (*s, ""),
        [s, m] if valid(s) && valid(m) && m.len() <= s.len() => (*s, *m),
        _ => return "invalid".into(),
    };
    let mut state = State::fresh();
    for (heavy, upgrade) in schedule.bytes().zip(moves.bytes()) {
        state = state.advance(heavy, upgrade);
        if state.hp == 0 {
            break;
        }
    }
    state.result(schedule)
}

fn main() -> io::Result<()> {
    let mut out = BufWriter::new(io::stdout().lock());
    for row in io::read_to_string(io::stdin())?.lines() {
        let words: Vec<_> = row.split('\x0b').flat_map(str::split_ascii_whitespace).collect();
        if !words.is_empty() {
            writeln!(out, "{}", play(&words))?;
        }
    }
    out.flush()
}

#[test]
fn stop_between_waves() {
    assert_eq!(play(&["LR"]), "0 8 next L");
    assert_eq!(play(&["LR", "L"]), "1 8 next R");
    assert_eq!(play(&["L", "L"]), "1 8 won");
}

#[test]
fn validate_before_playing() {
    assert_eq!(play(&["LLLLLLLL", "RRRRRRRX"]), "invalid");
    assert_eq!(play(&["R", "RR"]), "invalid");
}

#[test]
fn final_or_earlier_defeat() {
    assert_eq!(play(&["LLRRLRRR", "LLRRLRRR"]), "8 0 lost");
    assert_eq!(play(&["LLLLLLLL", "RRRRRRRR"]), "3 0 lost");
}
