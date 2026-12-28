//! Small integer choices in native loops. A single range test can cover
//! several overflow checks, and then a conditional move takes one result.
use super::{Bin, Body, Inst, Out, R};
use crate::opt::{each, registers};
use std::collections::HashMap;
use std::fmt::Write;

#[derive(Default)]
struct Uses {
    reads: usize,
    writes: usize,
    literal: Option<i64>,
}

pub(crate) struct Facts(Vec<Uses>);

impl Facts {
    pub(crate) fn new(b: &Body) -> Option<Self> {
        let mut any = false;
        each(&b.code, &mut |i| any |= matches!(i, Inst::Loop(..)));
        if !any { return None; }
        let mut uses: Vec<Uses> = b.regs.iter().map(|_| Uses::default()).collect();
        for u in &mut uses[..b.params] { u.writes = 1; }
        each(&b.code, &mut |i| {
            registers(&mut crate::cores::shallow(i), &mut |r, w| {
                let u = &mut uses[*r as usize];
                if w { u.writes += 1; } else { u.reads += 1; }
            });
            if let Inst::Int(r, n) = *i { uses[r as usize].literal = Some(n); }
        });
        Some(Self(uses))
    }

    fn int(&self, r: R) -> Option<i64> {
        let u = &self.0[r as usize];
        u.literal.filter(|_| u.writes == 1)
    }

    // Each arm may write private temporaries and finally copy one result.
    // No loads, calls, or operations safe only under the original condition.
    fn arm(&self, side: &[Inst], guard: &mut Guard, fast: &mut Vec<Inst>) -> Option<(R, R)> {
        let (Inst::Copy(dst, result), steps) = side.split_last()? else { return None };
        // How often this arm reads its own temporaries, and which of them
        // are linear expressions of an input from before the choice.
        let mut reads = HashMap::new();
        let mut forms = HashMap::new();
        for i in steps {
            let r = match *i {
                Inst::Int(r, _) => {
                    fast.push(i.clone());
                    r
                }
                Inst::Bin(op, r, a, b, loc) => {
                    for arg in [a, b] {
                        if let Some(n) = reads.get_mut(&arg) { *n += 1; }
                    }
                    let op = match op {
                        Bin::Add | Bin::Sub | Bin::Mul => {
                            let (v, n) = match (self.int(a), self.int(b)) {
                                (None, Some(n)) => (a, n),
                                (Some(n), None) if op != Bin::Sub => (b, n),
                                _ => return None,
                            };
                            let form = if reads.contains_key(&v) { *forms.get(&v)? } else { (v, 1, 0) };
                            forms.insert(r, guard.step(form, op, n)?);
                            match op { Bin::Add => Bin::AddFast, Bin::Sub => Bin::SubFast, _ => Bin::MulFast }
                        }
                        Bin::DivFast | Bin::RemFast if self.int(b)? > 0 => op,
                        Bin::Right if (0..64).contains(&self.int(b)?) => op,
                        Bin::And | Bin::Or | Bin::Xor => op,
                        _ => return None,
                    };
                    fast.push(Inst::Bin(op, r, a, b, loc));
                    r
                }
                _ => return None,
            };
            reads.insert(r, 0usize);
        }
        if let Some(n) = reads.get_mut(result) { *n += 1; }
        for (r, count) in reads {
            let u = &self.0[r as usize];
            if u.writes != 1 || u.reads != count { return None; }
        }
        Some((*dst, *result))
    }
}

type Form = (R, i128, i128);

#[derive(Default)]
struct Guard {
    range: Option<(R, i64, i64)>,
    checks: usize,
}

impl Guard {
    // Intersect the safe intervals for *every* intermediate by*x + more.
    // A later subtraction cannot undo an earlier overflow.
    fn step(&mut self, (x, by, more): Form, op: Bin, n: i64) -> Option<Form> {
        let n = n as i128;
        let (by, more) = match op {
            Bin::Add => (by, more + n),
            Bin::Sub => (by, more - n),
            Bin::Mul => (by.checked_mul(n)?, more.checked_mul(n)?),
            _ => return None,
        };
        if by <= 0 || by > 1 << 32 || more.unsigned_abs() > 1 << 62 { return None; }
        let (input, lo, hi) = self.range.unwrap_or((x, i64::MIN, i64::MAX));
        if input != x { return None; }
        // Round the lower bound up and the upper bound down.
        let low = (lo as i128).max(-(more - i64::MIN as i128).div_euclid(by));
        let high = (hi as i128).min((i64::MAX as i128 - more).div_euclid(by));
        if low > high { return None; }
        self.range = Some((x, low as i64, high as i64));
        self.checks += 1;
        Some((x, by, more))
    }
}

/// A choice whose arms can both run without checks while `x` is from `low` to `high`.
pub(crate) struct Choice {
    pub x: R,
    pub low: i64,
    pub high: i64,
    /// The work of both arms. It cannot fail in that range, and writes only temporaries that nothing else reads.
    pub fast: Vec<Inst>,
    pub test: R,
    pub dst: R,
    pub yes: R,
    pub no: R,
}

/// Whether this can be a choice at all. Most branches aren't, and then nobody needs the facts about the function.
pub(crate) fn likely(i: &Inst) -> bool {
    let Inst::If(_, yes, no) = i else { return false };
    let checked = |i: &&Inst| matches!(i, Inst::Bin(Bin::Add | Bin::Sub | Bin::Mul, ..));
    yes.len() + no.len() <= 12
        && matches!((yes.last(), no.last()), (Some(Inst::Copy(a, _)), Some(Inst::Copy(b, _))) if a == b)
        && yes.iter().chain(no).filter(checked).count() > 1
}

impl Facts {
    pub(crate) fn choice(&self, i: &Inst) -> Option<Choice> {
        let Inst::If(test, yes, no) = i else { return None };
        if !likely(i) { return None; }
        let (mut guard, mut fast) = (Guard::default(), vec![]);
        let (dst, yes) = self.arm(yes, &mut guard, &mut fast)?;
        let (other, no) = self.arm(no, &mut guard, &mut fast)?;
        if dst != other || guard.checks < 2 { return None; }
        let (x, low, high) = guard.range?;
        Some(Choice { x, low, high, fast, test: *test, dst, yes, no })
    }
}

impl Out<'_> {
    pub(super) fn guarded(&mut self, i: &Inst, body: &Body) -> bool {
        let Some(Choice { x, low, high, fast, test, dst, yes, no }) = self.choices.as_ref().and_then(|f| f.choice(i)) else { return false };
        // Unsigned subtraction also handles intervals crossing zero.
        let (start, width) = (low as u64, high.abs_diff(low));
        writeln!(self.code, "if (__builtin_expect((uint64_t)r{x} - UINT64_C({start}) <= UINT64_C({width}), 1)) {{").unwrap();
        self.block(&fast, body, false);
        writeln!(self.code, "r{dst} = __builtin_unpredictable(r{test}) ? r{yes} : r{no};\n}} else {{").unwrap();
        // Outside the interval only the chosen arm runs, with its original
        // checks in source order and its original failure locations.
        self.block(std::slice::from_ref(i), body, false);
        self.code.push_str("}\n");
        true
    }
}

#[test]
fn the_guard_covers_every_intermediate_on_both_sides() {
    for factor in [1, 2, 3, 7, 1 << 32] {
        for offset in [1, 2, 7, 1 << 62] {
            let mut guard = Guard::default();
            for (first, last) in [(Bin::Add, Bin::Sub), (Bin::Sub, Bin::Add)] {
                let v = guard.step((0, 1, 0), Bin::Mul, factor).unwrap();
                let v = guard.step(v, first, offset).unwrap();
                guard.step(v, last, offset).unwrap();
            }
            let (r, lo, hi) = guard.range.unwrap();
            assert_eq!(r, 0);
            for x in [i64::MIN, lo - 1, lo, lo + 1, 0, hi - 1, hi, hi + 1, i64::MAX] {
                let fits = x.checked_mul(factor).is_some_and(|v| v.checked_add(offset).is_some() && v.checked_sub(offset).is_some());
                assert_eq!((lo..=hi).contains(&x), fits, "{factor} * {x} +/- {offset}");
            }
        }
    }
}
