//! Check a fixed window of list indices once before a short inner loop.
//! Shorter inputs still take the original loop, including its failure order.
use super::*;

impl Opt<'_, '_> {
    pub(super) fn neighbors(&mut self, code: Vec<Inst>, location: Option<u32>) -> Vec<Inst> {
        // Bound the extra compilation work. Only duplicate a flat loop with
        // enough accesses to pay for the length tests.
        if code.len() > 96 || self.regs.len() >= LARGE
            || code.iter().filter(|i| matches!(i, Inst::Item(..))).count() < 4
            || size(&code) > 96 {
            return vec![Inst::Loop(self.block(code), location)];
        }
        let mut body = Vec::with_capacity(code.len());
        let mut checks = vec![];
        for i in code {
            // Capture the bounds before the access. A later successful index
            // check may narrow them, but cannot justify skipping this one.
            let upper = if let Inst::Item(_, _, index, ..) = i {
                let (lo, hi) = self.range[self.get(index) as usize];
                (lo >= 0 && hi < LONGEST).then_some(hi)
            } else { None };
            let k = body.len();
            self.inst(i, &mut body);
            if let (Some(hi), Some(Inst::Item(_, list, ..))) = (upper, body.get(k)) {
                checks.push((k, *list, hi));
            }
            if leaves(&body) {
                break;
            }
        }
        // Neither a replacement nor an in-place resize can then invalidate
        // a length. A store alone changes an item, never the list header.
        let mut changes = false;
        each(&body, &mut |i| changes |= matches!(i, Inst::Runtime(..) | Inst::Call(..) | Inst::Given(..) | Inst::Loop(..)));
        if checks.len() < 4 || changes {
            return vec![Inst::Loop(body, location)];
        }
        let changed = written(&body);
        let mut sizes = Vec::<(R, i64)>::new();
        for &(_, list, hi) in &checks {
            if changed.binary_search(&list).is_ok() {
                return vec![Inst::Loop(body, location)];
            }
            if let Some((_, max)) = sizes.iter_mut().find(|(r, _)| *r == list) {
                *max = (*max).max(hi);
            } else {
                sizes.push((list, hi));
            }
        }
        if sizes.len() * 2 > checks.len() {
            return vec![Inst::Loop(body, location)];
        }
        let mut out = vec![];
        let mut all = None;
        for (list, hi) in sizes {
            let [len, last, fits] = [0; 3].map(|_| self.reg(false));
            out.extend([Inst::Len(len, list), Inst::Int(last, hi), Inst::Bin(Bin::Gt, fits, len, last, NO_CALL)]);
            all = Some(if let Some(prev) = all {
                let both = self.reg(false);
                out.push(Inst::Bin(Bin::And, both, prev, fits, NO_CALL));
                both
            } else { fits });
        }
        let mut fast = body.clone();
        for (k, list, _) in checks {
            let Inst::Item(r, _, index, size, _) = fast[k] else { unreachable!() };
            fast[k] = Inst::KnownItem(r, list, index, size);
        }
        out.push(Inst::If(all.unwrap(), vec![Inst::Loop(fast, location)], vec![Inst::Loop(body, location)]));
        out
    }
}

#[test]
fn a_row_of_neighbors_has_a_checked_fallback() {
    let mut project = crate::project::Project::open("", false);
    project.add("neighbors", "function neighbors(xs: int[], ref out: int[]) {
        for (let i = 1; i < 9; i++) out[i] = xs[i - 1] + xs[i] + xs[i + 1] > 1 ? 1 : 0
    }");
    project.checked(|p| {
        let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == "neighbors").unwrap();
        let mut b = crate::ir::Lower::func(p, &mut Default::default(), i);
        body(p, &mut b);
        let mut checks = vec![];
        each(&b.code, &mut |i| if let Inst::Loop(code, _) = i {
            checks.push(code.iter().filter(|i| matches!(i, Inst::Item(..))).count());
        });
        assert_eq!(checks, [0, 4]);
    }).unwrap();
}
