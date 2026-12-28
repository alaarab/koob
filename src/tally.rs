//! In a pure scan, count matching items from zero, then add the whole count
//! at the original increment's location. The count only grows, so the final
//! addition overflows exactly when one of the increments would have.
use super::*;

/// The caller proved that the loop advances by one without skipping a step.
/// The returned instructions go right after the loop.
pub(super) fn count(f: &mut Func, code: &mut Vec<Inst>, l: &Counted, before: &mut Vec<Inst>) -> Option<[Inst; 2]> {
    let body = l.at + 2;
    let at = body + code[body..].iter().position(|i| matches!(i, Inst::If(..)))?;
    let Inst::If(c, yes, no) = &code[at] else { return None };
    let [init @ .., Inst::Bin(Bin::Add, tmp, sum, one, loc), Inst::Copy(to, from)] = yes.as_slice() else { return None };
    if !no.is_empty() || to != sum || from != tmp || f.reads[*tmp as usize] != 1 || f.writes[*tmp as usize] != 1 {
        return None;
    }
    // The literal one might be made just for this increment.
    if !matches!(f.defs.get(one), Some(Inst::Int(_, 1)))
        || !init.is_empty() && !matches!(init, [Inst::Int(r, 1)] if r == one && f.reads[*r as usize] == 1) {
        return None;
    }
    // Comparisons produce exactly zero or one.
    if !matches!(f.defs.get(c), Some(Inst::Bin(Bin::Eq | Bin::Ne | Bin::Lt | Bin::Gt | Bin::Le | Bin::Ge
        | Bin::FEq | Bin::FNe | Bin::FLt | Bin::FGt | Bin::FLe | Bin::FGe, ..))) {
        return None;
    }
    // A known index on every round bounds the count by the maximum list
    // length. Nothing else may fail, observe the sum, or have an effect.
    if !code[body..at].iter().any(|i| matches!(i, Inst::KnownItem(_, _, index, _) if *index == l.i))
        || !never_fails(&code[..at]) || !never_fails(&code[at + 1..]) {
        return None;
    }
    let mut independent = true;
    for (k, i) in code.iter().enumerate() {
        if k == at {
            continue;
        }
        if k != l.at + 1 && !matches!(i, Inst::Int(..) | Inst::Float(..) | Inst::Copy(..) | Inst::KnownItem(..)
            | Inst::Load(..) | Inst::Len(..) | Inst::Bin(..) | Inst::Un(..)) {
            return None;
        }
        registers(&mut shallow(i), &mut |r, _| independent &= r != sum);
    }
    if !independent {
        return None;
    }

    let (c, tmp, sum, one, loc) = (*c, *tmp, *sum, *one, *loc);
    let (n, total) = (f.reg(false), f.reg(false));
    before.push(Inst::Int(n, 0));
    let mut increment = init.to_vec();
    increment.extend([Inst::Bin(Bin::AddFast, tmp, n, one, loc), Inst::Copy(n, tmp)]);
    code[at] = Inst::If(c, increment, vec![]);
    Some([Inst::Bin(Bin::Add, total, sum, n, loc), Inst::Copy(sum, total)])
}

#[test]
fn one_overflow_check_for_a_count() {
    let mut project = crate::project::Project::open("", false);
    project.add("count", "
        function countMatches(xs: int[], start: int): int {
            let total = start
            for (let i = 0; i < xs.length; i++) if (xs[i] > 0) total++
            return total
        }
        function readsTotal(xs: int[], start: int): int {
            let total = start
            for (let i = 0; i < xs.length; i++) if (xs[i] < total) total++
            return total
        }
        function canFail(xs: int[], start: int): int {
            let total = start
            for (let i = 0; i < xs.length; i++) if (xs[i] + 1 > 0) total++
            return total
        }");
    project.checked(|p| {
        for (name, checks_inside) in [("countMatches", 0), ("readsTotal", 1), ("canFail", 2)] {
            let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == name).unwrap();
            let mut locs = crate::ir::Locs::default();
            let b = crate::ir::Lower::func(p, &mut locs, i);
            let (bodies, _) = crate::opt::program(p, &mut locs, &[i], vec![b], &mut [], |_| true, true);
            let (mut checks, mut inside) = (0, 0);
            each(&bodies[0].code, &mut |i| {
                checks += matches!(i, Inst::Bin(Bin::Add, ..)) as u32;
                if let Inst::Loop(code, _) = i {
                    each(code, &mut |i| inside += matches!(i, Inst::Bin(Bin::Add, ..)) as u32);
                }
            });
            assert_eq!(inside, checks_inside, "{name}");
            assert_eq!(checks, checks_inside.max(1), "{name}");
        }
    }).unwrap();
}
