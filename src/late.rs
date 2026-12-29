//! `const other = units[i]` reads every field at once. This moves each read to where its value is first needed, so
//! that a round that ends early, or takes another branch, doesn't pay for it. Clang does the same. Cranelift
//! leaves reads of memory where they are, because it can't know which of them could move past a write.
use super::conditions::Uses;
use crate::ir::{Inst, R};
use crate::opt::{each, registers};
use std::collections::HashMap;

/// Whether an instruction may change what is in memory. Its arms and rounds count too.
fn writes_memory(i: &Inst) -> bool {
    let mut found = false;
    each(std::slice::from_ref(i), &mut |i| {
        found |= matches!(i, Inst::Store(..) | Inst::Call(..) | Inst::Given(..) | Inst::Cores { .. } | Inst::Wide { .. })
            || matches!(i, Inst::Runtime(_, name, ..) if !crate::opt::SAME_AGAIN.contains(name));
    });
    found
}

struct Reads {
    /// The first and the last instruction of the block that reads a register, and how often all of them do.
    first: usize,
    last: usize,
    count: u32,
}

fn read(i: &Inst) -> Option<R> {
    match i {
        Inst::Load(r, ..) | Inst::Len(r, _) => Some(*r),
        _ => None,
    }
}

/// The same block with its reads moved down, or nothing if there is none to move. The inside of
/// a loop stays as it is, and what comes into an arm can move on from there with another call.
pub(super) fn block(code: &[Inst], uses: &Uses) -> Option<Vec<Inst>> {
    // Without a branch every read is needed.
    if !code.iter().any(|i| read(i).is_some()) || !code.iter().any(|i| matches!(i, Inst::If(..))) {
        return None;
    }
    let mut reads: HashMap<R, Reads> = HashMap::new();
    for (k, i) in code.iter().enumerate() {
        each(std::slice::from_ref(i), &mut |i| {
            registers(&mut crate::cores::shallow(i), &mut |r, write| if !write {
                let seen = reads.entry(*r).or_insert(Reads { first: k, last: k, count: 0 });
                (seen.last, seen.count) = (k, seen.count + 1);
            });
        });
    }
    // Nothing can come between the parts of a condition, or it would no longer be seen as one.
    let mut whole: Vec<usize> = (0..=code.len()).collect();
    for (from, to, _) in uses.tests(code) {
        whole[from..=to].fill(from);
    }
    // What goes in front of an instruction, and at the start of the two arms of a branch.
    let mut front: HashMap<usize, Vec<Inst>> = HashMap::new();
    let mut arms: HashMap<usize, [Vec<Inst>; 2]> = HashMap::new();
    let mut moved = vec![false; code.len()];
    let mut wall = code.len();
    for (k, i) in code.iter().enumerate().rev() {
        if writes_memory(i) {
            wall = k;
        }
        let Some(r) = read(i) else { continue };
        let Some(seen) = reads.get(&r) else { continue };
        // Nothing else may give the register a value, or read it before this or in the next round.
        if uses.writes[r as usize] != 1 || seen.count != uses.reads[r as usize] || seen.first <= k {
            continue;
        }
        let (Inst::Load(_, at, _) | Inst::Len(_, at)) = i else { unreachable!() };
        if uses.writes[*at as usize] != 1 {
            continue;
        }
        // The start of an arm comes before anything that the arm writes.
        if let (Inst::If(c, yes, no), true) = (&code[seen.first], seen.first == seen.last && seen.first <= wall) {
            if *c != r {
                let needs = |arm: &[Inst]| {
                    let mut found = false;
                    each(arm, &mut |i| registers(&mut crate::cores::shallow(i), &mut |x, write| found |= !write && *x == r));
                    found
                };
                let all = arms.entry(seen.first).or_default();
                for (arm, into) in [yes, no].into_iter().zip(all) {
                    if needs(arm) { into.push(i.clone()); }
                }
                moved[k] = true;
                continue;
            }
        }
        let to = whole[seen.first.min(wall)];
        // Only a way out or an arm in between can make it worth it.
        if code[k..to].iter().any(|i| matches!(i, Inst::If(..))) {
            front.entry(to).or_default().push(i.clone());
            moved[k] = true;
        }
    }
    if !moved.contains(&true) {
        return None;
    }
    let mut out = Vec::with_capacity(code.len());
    for (k, i) in code.iter().enumerate() {
        // They were found from the last one to the first.
        out.extend(front.remove(&k).into_iter().flatten().rev());
        if moved[k] {
            continue;
        }
        let Inst::If(c, yes, no) = i else {
            out.push(i.clone());
            continue;
        };
        let [x, y] = arms.remove(&k).unwrap_or_default();
        let arm = |start: Vec<Inst>, rest: &[Inst]| start.into_iter().rev().chain(rest.iter().cloned()).collect();
        out.push(Inst::If(*c, arm(x, yes), arm(y, no)));
    }
    Some(out)
}

#[test]
fn a_field_is_read_where_it_is_needed() {
    use crate::check::Cell;
    use crate::ir::{Body, Spot, NO_CALL};
    use Inst::*;
    let field = |r, from| Load(r, 0, Spot { list: 0, from, cell: Cell::Int });
    let look = |code: Vec<Inst>| {
        let b = Body { regs: vec![false; 9], origins: vec![], single: vec![], params: 1, returns: vec![], code };
        format!("{:?}", block(&b.code, &Uses::new(&b)))
    };
    let same = |code: Vec<Inst>| format!("{:?}", Some(code));
    let leave = |c| If(c, vec![Break], vec![]);
    let sum = |r, a, b| Bin(crate::ir::Bin::AddFast, r, a, b, 0);
    let write = Store(0, Spot { list: 0, from: 8, cell: Cell::Int }, 1);
    // Behind a way out, and into the only arm that needs it.
    assert_eq!(look(vec![field(1, 0), field(2, 8), leave(1), sum(3, 2, 2)]), same(vec![field(1, 0), leave(1), field(2, 8), sum(3, 2, 2)]));
    assert_eq!(look(vec![field(1, 0), field(2, 8), If(1, vec![sum(3, 2, 2)], vec![])]), same(vec![field(1, 0), If(1, vec![field(2, 8), sum(3, 2, 2)], vec![])]));
    // Never past a write, a call that may write, or into a loop.
    assert_eq!(look(vec![field(1, 0), field(2, 8), write.clone(), leave(1), sum(3, 2, 2)]), "None");
    assert_eq!(look(vec![field(1, 0), field(2, 8), Runtime(None, "release", vec![0], NO_CALL), leave(1), sum(3, 2, 2)]), "None");
    let round = Loop(vec![leave(1), sum(3, 2, 2)], None);
    assert_eq!(look(vec![field(1, 0), field(2, 8), leave(1), round.clone()]), same(vec![field(1, 0), leave(1), field(2, 8), round]));
    // Into an arm that writes, but before that.
    let arm = |first: Vec<Inst>| If(1, [first, vec![write.clone(), sum(3, 2, 2)]].concat(), vec![]);
    assert_eq!(look(vec![field(1, 0), field(2, 8), arm(vec![])]), same(vec![field(1, 0), arm(vec![field(2, 8)])]));
    // The next round reads what this one left.
    assert_eq!(look(vec![sum(3, 2, 2), field(1, 0), field(2, 8), leave(1), sum(4, 2, 2)]), "None");
}
