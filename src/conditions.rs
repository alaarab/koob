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
    pub(super) fn conditions(&mut self, code: &[Inst], yes: Block, no: Block) {
        let mut skipped = None;
        for (k, pair) in code.chunks_exact(2).enumerate() {
            let [Inst::Copy(to, from), Inst::If(_, x, y)] = pair else { unreachable!() };
            let any = x.is_empty();
            let done = if 2 * (k + 1) < code.len() { self.b.create_block() } else if any { yes } else { no };
            let next = self.b.create_block();
            let c = self.get(*from);
            self.set(*to, c);
            let (a, b) = if any { (done, next) } else { (next, done) };
            self.b.ins().brif(c, a, &[], b, &[]);
            // The skipped side still performs the copies. Usually nothing
            // reads their results and these blocks disappear.
            if let Some(block) = skipped {
                self.b.switch_to_block(block);
                let c = self.get(*from);
                self.set(*to, c);
                self.b.ins().jump(done, &[]);
            }
            skipped = Some(done);
            self.b.switch_to_block(next);
            self.code(if any { y } else { x });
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
