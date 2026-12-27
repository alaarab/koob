#[path = "../fight/rules.rs"]
mod rules;
use rules::{valid, State};
use std::io::{self, BufWriter, Write};

struct Plan {
    moves: String,
    state: State,
}

fn search(schedule: &[u8], state: State, moves: &mut String, best: &mut Option<Plan>) {
    if state.hp == 0 || state.wave == schedule.len() {
        let score = (state.hp, state.wave);
        if best.as_ref().is_none_or(|p| score > (p.state.hp, p.state.wave)) {
            *best = Some(Plan { moves: moves.clone(), state });
        }
        return;
    }
    for upgrade in [b'L', b'R'] {
        moves.push(upgrade as char);
        let next = state.advance(schedule[state.wave], upgrade);
        search(schedule, next, moves, best);
        moves.pop();
    }
}

fn plan(schedule: &str) -> String {
    if !valid(schedule) {
        return "invalid".into();
    }
    let mut best = None;
    search(schedule.as_bytes(), State::fresh(), &mut String::new(), &mut best);
    let best = best.unwrap();
    format!("{} {}", best.moves, best.state.result(schedule))
}

fn main() -> io::Result<()> {
    let mut out = BufWriter::new(io::stdout().lock());
    for row in io::read_to_string(io::stdin())?.lines() {
        let schedule = row.trim_matches(|c: char| c.is_ascii_whitespace() || c == '\x0b');
        if !schedule.is_empty() {
            writeln!(out, "{}", plan(schedule))?;
        }
    }
    out.flush()
}

#[test]
fn alphabetical_tie() {
    assert_eq!(plan("R"), "L 1 8 won");
}

#[test]
fn plan_ahead() {
    assert_eq!(plan("RRL"), "LRL 3 8 won");
    assert_eq!(plan("LRRLRLLR"), "LRRLLRLR 8 3 won");
}

#[test]
fn invalid_schedules() {
    assert_eq!(plan("LL L"), "invalid");
    assert_eq!(plan("LLLLLLLLL"), "invalid");
}
