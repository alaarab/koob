//! Counts the steps of a loop once, where it is left, instead of in each round. Its first round and its limit say how
//! many rounds there are. If the steps don't last for all of them, the loop gets an earlier limit: it stops before the
//! very round that would have been one too many, after everything that the rounds before it do. So it doesn't matter
//! what a round can do, if nothing in it takes steps as well.
//! If nobody knows the number of rounds, each one still counts, but in a register instead of in memory.
use crate::cores::{counted_until, limit, shallow, Func};
use crate::ir::{Body, Inst};
use crate::opt::{each, size};

/// How long a loop can be to count in a register. In a longer one that takes the place of something the rounds need more.
const SMALL: usize = 64;

/// What a round may call. None of these takes steps, whatever it is given. `remove` and `insert` do for a long list, and `is_int` for a long text.
const FREE: [&str; 28] = [
    "retain", "release", "keep", "leave", "copy_words", "unique", "push", "last", "shorten", "list", "empty_list", "cut", "reuse", "char_at", "to_int",
    "find_int", "find_text", "known", "fmod", "fail", "sin", "cos", "atan2", "exp", "ln", "pow", "noise", "is_float",
];

/// The same function for code that counts its steps, or nothing if it has no such loop.
pub fn body(b: &Body) -> Option<Body> {
    let mut any = false;
    each(&b.code, &mut |i| any |= matches!(i, Inst::Loop(..)));
    if !any {
        return None;
    }
    let mut f = Func::new(b.regs.clone(), b.params, &b.code);
    let code = block(&mut f, &b.code, false);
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

/// With `held`, a loop around this one has the steps in a register.
fn block(f: &mut Func, code: &[Inst], held: bool) -> Vec<Inst> {
    let mut out = Vec::with_capacity(code.len());
    for i in code {
        match i {
            Inst::If(c, x, y) => {
                let x = block(f, x, held);
                out.push(Inst::If(*c, x, block(f, y, held)));
            }
            Inst::Loop(x, at) if matches!(out.last(), Some(Inst::Rounds(..))) || !alone(x) || !held && x.iter().any(has_loop) && size(x) > SMALL => out.push(Inst::Loop(block(f, x, held), *at)),
            Inst::Loop(x, at) => {
                let inner = x.iter().any(has_loop);
                let Some(l) = (if inner { None } else { counted_until(f, x) }) else {
                    let x = if inner { block(f, x, true) } else { x.clone() };
                    if held || size(&x) > SMALL {
                        out.push(Inst::Loop(x, *at));
                    } else {
                        let left = f.reg(false);
                        out.extend([Inst::Borrow(left), Inst::Loop(leave(&x, &Inst::Settle(left), true), *at)]);
                    }
                    continue;
                };
                let end = limit(f, x, &l, &mut out);
                let (first, stop) = (f.reg(false), f.reg(false));
                out.push(Inst::Copy(first, l.i));
                out.push(Inst::Until(stop, first, end));
                let mut x = leave(x, &Inst::Spent(first, l.i, false, None), true);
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
fn has_loop(i: &Inst) -> bool {
    match i {
        Inst::Loop(..) => true,
        Inst::If(_, x, y) => x.iter().chain(y).any(has_loop),
        _ => false,
    }
}
/// Whether only the rounds of a loop and of the loops in it take steps, and nothing else there.
fn alone(code: &[Inst]) -> bool {
    let mut fine = true;
    each(code, &mut |i| match i {
        Inst::Call(..) | Inst::Given(..) | Inst::Cores { .. } | Inst::Wide { .. } | Inst::Rounds(..) => fine = false,
        Inst::Runtime(_, name, ..) => fine &= FREE.contains(name),
        _ => {}
    });
    fine
}
/// Puts what counts the rounds so far in front of each way out.
/// `Break` in a loop further inside, where `breaks` is false, isn't one.
fn leave(code: &[Inst], count: &Inst, breaks: bool) -> Vec<Inst> {
    let mut out = Vec::with_capacity(code.len());
    for x in code {
        match x {
            Inst::If(c, x, y) => out.push(Inst::If(*c, leave(x, count, breaks), leave(y, count, breaks))),
            Inst::Loop(x, at) => out.push(Inst::Loop(leave(x, count, false), *at)),
            Inst::Break if !breaks => out.push(x.clone()),
            Inst::Break | Inst::Return(_) => out.extend([count.clone(), shallow(x)]),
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
            let (mut spent, mut steps, mut kept) = (0, 0, 0);
            each(&b.code, &mut |i| {
                spent += matches!(i, Spent(..)) as u32;
                steps += matches!(i, Until(..)) as u32;
                kept += matches!(i, Borrow(..) | Settle(..)) as u32;
            });
            (steps, spent, kept)
        })
    };
    let run = |name| Runtime(None, name, vec![5], crate::ir::NO_CALL);
    assert_eq!(look(vec![]), Some((1, 1, 0)));
    assert_eq!(look(vec![If(5, vec![Break], vec![Return(vec![])])]), Some((1, 3, 0)));
    assert_eq!(look(vec![run("release")]), Some((1, 1, 0)));
    // These take steps themselves.
    for other in [run("show"), run("sort"), run("text_eq"), run("remove"), run("insert"), run("is_int"), Call(vec![], 0, vec![], 0)] {
        assert_eq!(look(vec![other]), None);
    }
    // Both loops count in the register that the outer one takes. Only its own way out and `return` put the steps back.
    assert_eq!(look(vec![Loop(vec![Break], None)]), Some((0, 0, 2)));
    assert_eq!(look(vec![Loop(vec![If(5, vec![Break], vec![Return(vec![])])], None)]), Some((0, 0, 3)));
    // These change the number of rounds, so each one counts by itself, and each way out puts the steps back.
    for other in [Int(1, 9), Int(0, 9)] {
        assert_eq!(look(vec![other.clone()]), Some((0, 0, 2)));
        assert_eq!(look(vec![other, If(5, vec![Break], vec![Return(vec![])])]), Some((0, 0, 4)));
    }
}
