//! A short-circuit condition ending in a branch can jump straight to its
//! destination. The code that evaluates each operand still runs in order.
use super::*;

/// Number of instructions in a chain of `||` or `&&` before the final If.
/// Each pair copies the condition, then on one side computes the next one.
/// Bound the lookahead for long expressions that don't end in an If.
pub(super) fn prefix(code: &[Inst]) -> usize {
    let [Inst::Copy(_, first), Inst::If(_, yes, _), ..] = code else { return 0 };
    let either = yes.is_empty();
    let mut input = *first;
    for k in (0..code.len()).step_by(2).take(9) {
        match &code[k..] {
            [Inst::Copy(to, from), Inst::If(c, x, y), ..]
                if *from == input && c == from && x.is_empty() == either && y.is_empty() != either => input = *to,
            [Inst::If(c, ..), ..] if *c == input => return k,
            _ => return 0,
        }
    }
    0
}

impl Gen<'_, '_, '_> {
    /// A jump over several operands also skips their copies. Only do this
    /// when every destination is used solely by the next test and copy
    /// (or, for the last one, the final test).
    pub(super) fn temporary_conditions(&mut self, code: &[Inst]) -> bool {
        let b = self.body;
        let reads = self.reads.get_or_insert_with(|| {
            let mut reads = vec![0; b.regs.len()];
            opt::each(&b.code, &mut |i| {
                opt::registers(&mut crate::cores::shallow(i), &mut |r, write| {
                    if !write {
                        reads[*r as usize] += 1;
                    }
                });
            });
            reads
        });
        code.chunks_exact(2).enumerate().all(|(k, pair)| {
            let Inst::Copy(to, _) = pair[0] else { unreachable!() };
            reads[to as usize] == if 2 * (k + 1) == code.len() { 1 } else { 2 }
        })
    }

    pub(super) fn conditions(&mut self, code: &[Inst], yes: Block, no: Block) {
        for pair in code.chunks_exact(2) {
            let [Inst::Copy(to, from), Inst::If(_, x, y)] = pair else { unreachable!() };
            let c = self.get(*from);
            self.set(*to, c);
            let next = self.b.create_block();
            let (a, b) = if x.is_empty() { (yes, next) } else { (next, no) };
            self.b.ins().brif(c, a, &[], b, &[]);
            self.b.switch_to_block(next);
            self.code(if x.is_empty() { y } else { x });
        }
    }
}

#[test]
fn conditions_must_feed_the_next_test() {
    use Inst::*;
    let mut code = [
        Copy(1, 0), If(0, vec![], vec![Int(1, 0)]),
        Copy(2, 1), If(1, vec![], vec![Int(2, 1)]),
        If(2, vec![Break], vec![]),
    ];
    assert_eq!(prefix(&code), 4);
    assert_eq!(prefix(&code[..4]), 0);
    code[3] = If(1, vec![Int(2, 0)], vec![]);
    assert_eq!(prefix(&code), 0);
    assert_eq!(prefix(&code[2..]), 2);
    code[1] = If(0, vec![Int(1, 1)], vec![]);
    assert_eq!(prefix(&code), 4);
    code[4] = If(0, vec![Break], vec![]);
    assert_eq!(prefix(&code), 0);
}
