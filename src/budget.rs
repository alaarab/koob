//! Counts the steps of a loop once, where it is left, instead of in each round. Its first round and its limit say how
//! many rounds there are. If the steps don't last for all of them, the loop gets an earlier limit: it stops before the
//! very round that would have been one too many, after everything that the rounds before it do. So it doesn't matter
//! what a round can do, if nothing in it takes steps as well.
use crate::cores::{counted_until, limit, shallow, Func};
use crate::ir::{Body, Inst, R};
use crate::opt::each;

/// What a round may call. None of these takes steps, whatever it is given.
const FREE: [&str; 31] = [
    "retain", "release", "keep", "leave", "copy_words", "unique", "push", "last", "remove", "insert", "shorten", "list", "empty_list", "cut", "reuse", "char_at", "to_int",
    "find_int", "find_text", "known", "fmod", "fail", "sin", "cos", "atan2", "exp", "ln", "pow", "noise", "is_int", "is_float",
];

/// The same function for code that counts its steps, or nothing if it has no such loop.
pub fn body(b: &Body) -> Option<Body> {
    let mut any = false;
    each(&b.code, &mut |i| any |= matches!(i, Inst::Loop(..)));
    if !any {
        return None;
    }
    let mut f = Func::new(b.regs.clone(), b.params, &b.code);
    let code = block(&mut f, &b.code);
    if f.regs.len() == b.regs.len() {
        return None;
    }
    let mut new = Body { regs: f.regs, origins: b.origins.clone(), single: b.single.clone(), params: b.params, returns: b.returns.clone(), code };
    new.new_origins();
    if !new.single.is_empty() {
        new.single.resize(new.regs.len(), false);
    }
    Some(new)
}

fn block(f: &mut Func, code: &[Inst]) -> Vec<Inst> {
    let mut out = Vec::with_capacity(code.len());
    for i in code {
        match i {
            Inst::If(c, x, y) => {
                let x = block(f, x);
                out.push(Inst::If(*c, x, block(f, y)));
            }
            Inst::Loop(x, at) if matches!(out.last(), Some(Inst::Rounds(..))) || !alone(x) => out.push(Inst::Loop(block(f, x), *at)),
            Inst::Loop(x, at) => {
                let Some(l) = counted_until(f, x) else {
                    out.push(i.clone());
                    continue;
                };
                let end = limit(f, x, &l, &mut out);
                let (first, stop) = (f.reg(false), f.reg(false));
                out.push(Inst::Copy(first, l.i));
                out.push(Inst::Until(stop, first, end));
                let mut x = leave(x, first, l.i);
                let Inst::Bin(_, _, _, to, _) = &mut x[l.at] else { unreachable!() };
                *to = stop;
                x[l.at + 1] = match &x[l.at + 1] {
                    Inst::If(c, ..) => Inst::If(*c, vec![], vec![Inst::Spent(first, l.i, true, *at), Inst::Break]),
                    _ => unreachable!(),
                };
                out.push(Inst::Loop(x, *at));
            }
            i => out.push(i.clone()),
        }
    }
    out
}
/// Whether only the rounds of a loop take steps, and nothing in one of them.
fn alone(code: &[Inst]) -> bool {
    let mut fine = true;
    each(code, &mut |i| match i {
        Inst::Loop(..) | Inst::Call(..) | Inst::Given(..) | Inst::Cores { .. } | Inst::Wide { .. } | Inst::Rounds(..) => fine = false,
        Inst::Runtime(_, name, ..) => fine &= FREE.contains(name),
        _ => {}
    });
    fine
}
/// Counts the rounds so far in front of each way out.
fn leave(code: &[Inst], first: R, i: R) -> Vec<Inst> {
    let mut out = Vec::with_capacity(code.len());
    for x in code {
        match x {
            Inst::If(c, x, y) => out.push(Inst::If(*c, leave(x, first, i), leave(y, first, i))),
            Inst::Break | Inst::Return(_) => out.extend([Inst::Spent(first, i, false, None), shallow(x)]),
            x => out.push(x.clone()),
        }
    }
    out
}

#[test]
fn only_loops_that_take_a_known_number_of_steps_count_them_at_once() {
    use Inst::*;
    // for (i = 0; i < r0; i++) { .. }
    let look = |inside: Vec<Inst>| {
        let mut x = vec![Bin(crate::ir::Bin::Lt, 2, 1, 0, 0), If(2, vec![], vec![Break])];
        x.extend(inside);
        x.extend([Int(3, 1), Bin(crate::ir::Bin::AddFast, 4, 1, 3, 0), Copy(1, 4)]);
        let b = Body { regs: vec![false; 8], origins: vec![], single: vec![], params: 1, returns: vec![], code: vec![Int(1, 0), Loop(x, None), Return(vec![])] };
        body(&b).map(|b| {
            let (mut spent, mut steps) = (0, 0);
            each(&b.code, &mut |i| {
                spent += matches!(i, Spent(..)) as u32;
                steps += matches!(i, Until(..)) as u32;
            });
            (steps, spent)
        })
    };
    let run = |name| Runtime(None, name, vec![5], crate::ir::NO_CALL);
    assert_eq!(look(vec![]), Some((1, 1)));
    assert_eq!(look(vec![If(5, vec![Break], vec![Return(vec![])])]), Some((1, 3)));
    assert_eq!(look(vec![run("release")]), Some((1, 1)));
    // These take steps themselves, or change the number of rounds.
    for other in [run("show"), run("sort"), run("text_eq"), Call(vec![], 0, vec![], 0), Loop(vec![Break], None), Int(1, 9), Int(0, 9)] {
        assert_eq!(look(vec![other]), None);
    }
}
