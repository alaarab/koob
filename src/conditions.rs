//! A condition of `&&`, `||` and `!` that ends in a branch jumps straight to its destination, instead of
//! making a number out of each part. The code that evaluates each operand still runs in order.
use super::*;

/// How a condition is put together. An operand comes after the instructions that it alone needs.
pub(super) enum Test<'c> {
    Is(R),
    Not(Box<Test<'c>>),
    /// `a && b`, or with `either` `a || b`.
    Two { either: bool, a: Box<Test<'c>>, before: &'c [Inst], b: Box<Test<'c>> },
}

/// How often each register is read and written in a function.
pub(super) struct Uses {
    pub reads: Vec<u32>,
    pub writes: Vec<u32>,
}

impl Uses {
    pub(super) fn new(b: &Body) -> Self {
        let (mut reads, mut writes) = (vec![0; b.regs.len()], vec![0; b.regs.len()]);
        writes[..b.params].fill(1);
        crate::cores::count(&b.code, &mut writes, &mut reads);
        Self { reads, writes }
    }

    /// What `r` stands for, if the last instructions here make it only for the one that follows, which reads it
    /// `reads` times. Also how many instructions come before those.
    fn test<'c>(&self, code: &'c [Inst], r: R, reads: u32, depth: u32) -> (usize, Test<'c>) {
        let n = code.len();
        let whole = (n, Test::Is(r));
        if depth == 0 || self.reads[r as usize] != reads {
            return whole;
        }
        match code {
            [.., Inst::Un(ir::Un::Not, to, a)] if *to == r && self.writes[r as usize] == 1 => {
                let (n, a) = self.test(&code[..n - 1], *a, 1, depth - 1);
                (n, Test::Not(a.into()))
            }
            [.., Inst::Copy(to, first), Inst::If(c, yes, no)] if *to == r && c == first && self.writes[r as usize] == 2 => {
                let (either, second) = match (&yes[..], &no[..]) {
                    (x, []) => (false, x),
                    ([], x) => (true, x),
                    _ => return whole,
                };
                let Some((Inst::Copy(to, b), before)) = second.split_last() else { return whole };
                if *to != r {
                    return whole;
                }
                let (k, b) = self.test(before, *b, 1, depth - 1);
                let (n, a) = self.test(&code[..n - 2], *first, 2, depth - 1);
                (n, Test::Two { either, a: a.into(), before: &before[..k], b: b.into() })
            }
            _ => whole,
        }
    }

    /// Where the conditions of the branches in a block start, the last one first: the first instruction, the branch, and the condition.
    pub(super) fn tests<'c>(&self, code: &'c [Inst]) -> Vec<(usize, usize, Test<'c>)> {
        let mut found = vec![];
        let mut end = code.len();
        while end > 1 {
            end -= 1;
            let Inst::If(c, ..) = code[end] else { continue };
            let (start, test) = self.test(&code[..end], c, 1, 24);
            if start < end {
                found.push((start, end, test));
                end = start;
            }
        }
        found
    }
}

impl Gen<'_, '_, '_> {
    pub(super) fn uses(&mut self) -> Rc<Uses> {
        let body = self.body;
        self.uses.get_or_insert_with(|| Rc::new(Uses::new(body))).clone()
    }

    /// `x >= 0 && x <= 9`, or `x < 0 || x > 9`, with one comparison: without a sign, every negative number is above 9.
    fn within(&mut self, either: bool, a: &Test, before: &[Inst], b: &Test) -> Option<Value> {
        use ir::Bin::{Ge, Gt, Le, Lt};
        let (Test::Is(low), Test::Is(high), Some((Inst::Bin(op, to, x, limit, _), rest))) = (a, b, before.split_last()) else { return None };
        let test = match (either, op) {
            (false, Le) => IntCC::UnsignedLessThanOrEqual,
            (false, Lt) => IntCC::UnsignedLessThan,
            (true, Gt) => IntCC::UnsignedGreaterThan,
            (true, Ge) => IntCC::UnsignedGreaterThanOrEqual,
            _ => return None,
        };
        // The second part runs in any case now, so it can't do more than give a constant.
        if to != high || self.body.regs[*x as usize] || rest.iter().any(|i| !matches!(i, Inst::Int(..))) {
            return None;
        }
        let low = self.get(*low);
        let dfg = &self.b.func.dfg;
        let mut made_by = dfg.value_def(dfg.resolve_aliases(low)).inst()?;
        if let InstructionData::Unary { opcode: Opcode::Uextend, arg } = dfg.insts[made_by] {
            made_by = dfg.value_def(dfg.resolve_aliases(arg)).inst()?;
        }
        let InstructionData::IntCompare { args: [first, zero], cond, .. } = dfg.insts[made_by] else { return None };
        if cond != (if either { IntCC::SignedLessThan } else { IntCC::SignedGreaterThanOrEqual }) || self.constant(zero) != Some(0) {
            return None;
        }
        let most = match rest.iter().rev().find_map(|i| if let Inst::Int(r, n) = i { (r == limit).then_some(*n) } else { None }) {
            Some(n) => n,
            None => { let v = self.scalar(*limit); self.constant(v)? }
        };
        let x = self.get(*x);
        let dfg = &self.b.func.dfg;
        if most < 0 || dfg.resolve_aliases(first) != dfg.resolve_aliases(x) {
            return None;
        }
        self.code(rest);
        let most = self.b.ins().iconst(I64, most);
        Some(self.b.ins().icmp(test, x, most))
    }

    pub(super) fn jump(&mut self, test: &Test, yes: Block, no: Block) {
        match test {
            Test::Is(r) => {
                let c = self.get(*r);
                self.b.ins().brif(c, yes, &[], no, &[]);
            }
            Test::Not(a) => self.jump(a, no, yes),
            Test::Two { either, a, before, b } => {
                if let Some(c) = self.within(*either, a, before, b) {
                    self.b.ins().brif(c, yes, &[], no, &[]);
                    return;
                }
                let next = self.b.create_block();
                if *either { self.jump(a, yes, next) } else { self.jump(a, next, no) }
                self.b.switch_to_block(next);
                self.code(before);
                self.jump(b, yes, no);
            }
        }
    }
}

#[cfg(test)]
fn shape(t: &Test) -> String {
    match t {
        Test::Is(r) => r.to_string(),
        Test::Not(a) => format!("!{}", shape(a)),
        Test::Two { either, a, before, b } => format!("({} {} {}:{})", shape(a), if *either { "|" } else { "&" }, before.len(), shape(b)),
    }
}

#[test]
fn a_condition_is_only_taken_apart_if_nothing_else_reads_it() {
    use ir::Un::Not;
    use Inst::*;
    let look = |code: Vec<Inst>| {
        let b = Body { regs: vec![false; 9], origins: vec![], single: vec![], params: 0, returns: vec![], code };
        Uses::new(&b).tests(&b.code).iter().map(|(from, to, t)| format!("{from}..{to} {}", shape(t))).collect::<Vec<_>>().join(", ")
    };
    let and = |r, a, b| [Copy(r, a), If(a, vec![Int(b, 1), Copy(r, b)], vec![])];
    let or = |r, a, b| [Copy(r, a), If(a, vec![], vec![Int(b, 0), Copy(r, b)])];
    let end = |r| If(r, vec![Break], vec![]);
    let all = |parts: &[&[Inst]]| parts.concat();
    // (0 && 1) || 3, and the same with a `!` around it.
    assert_eq!(look(all(&[&[Int(0, 1)], &and(2, 0, 1), &or(4, 2, 3), &[end(4)]])), "1..5 ((0 & 1:1) | 1:3)");
    assert_eq!(look(all(&[&[Int(0, 1)], &and(2, 0, 1), &or(4, 2, 3), &[Un(Not, 5, 4), end(5)]])), "1..6 !((0 & 1:1) | 1:3)");
    // Something reads the inner or the outer one again.
    assert_eq!(look(all(&[&[Int(0, 1)], &and(2, 0, 1), &or(4, 2, 3), &[end(4), Copy(8, 2)]])), "3..5 (2 | 1:3)");
    assert_eq!(look(all(&[&[Int(0, 1)], &and(2, 0, 1), &[end(2), Copy(8, 2)]])), "");
    // One that another instruction can change.
    assert_eq!(look(all(&[&[Int(0, 1), Int(2, 0)], &and(2, 0, 1), &[end(2)]])), "");
}
