//! Unroll short read-only scans. One address computation and one loop
//! branch now serve several successive records. Keep a scalar tail.
use super::*;
use ir::Bin;

impl Gen<'_, '_, '_> {
    pub(super) fn scan(&mut self, code: &[Inst]) -> bool {
        let [Inst::Bin(Bin::Lt, c, i, end, _), Inst::If(test, yes, no),
            Inst::KnownItem(at, list, index, stride), work @ ..,
            Inst::Bin(Bin::AddFast, next, a, by, _), Inst::Copy(dst, src)] = code else { return false };
        if self.watch != Watch::Nothing || c != test || !yes.is_empty() || !matches!(no[..], [Inst::Break])
            || *stride <= 8 || i != index || i != a || i != dst || next != src {
            return false;
        }

        // No other way out, no change of list, limit or step, and the index
        // must disappear completely once the address has been computed.
        let fixed = [*i, *end, *list, *at, *by, *c, *next];
        if fixed.iter().enumerate().any(|(k, r)| fixed[..k].contains(r)) {
            return false;
        }
        let mut safe = true;
        opt::each(work, &mut |inst| {
            safe &= match inst {
                Inst::Load(_, from, _) => from == at,
                Inst::Bin(Bin::Add | Bin::Sub | Bin::Mul | Bin::Div | Bin::Rem, ..) => false,
                Inst::Int(..) | Inst::Float(..) | Inst::Bin(..) | Inst::Copy(..) | Inst::If(..) | Inst::Un(..) => true,
                _ => false,
            };
            opt::registers(&mut crate::cores::shallow(inst), &mut |r, write| {
                safe &= if write { !fixed.contains(r) } else { ![*i, *c, *next].contains(r) };
            });
        });
        if !safe || opt::size(work) > 24 {
            return false;
        }
        let step = self.get(*by);
        let Some(def) = self.b.func.dfg.value_def(step).inst() else { return false };
        if !matches!(self.b.func.dfg.insts[def], InstructionData::UnaryImm { opcode: Opcode::Iconst, imm } if imm.bits() == 1) {
            return false;
        }

        let (start, stop, base) = (self.get(*i), self.get(*end), self.get(*list));
        let (body, after) = (self.b.create_block(), self.b.create_block());
        let n = self.bin(Bin::Distance, stop, start);
        let many = self.b.ins().icmp_imm_s(IntCC::UnsignedGreaterThan, n, 4);
        let last = self.b.ins().iadd_imm_s(stop, -4);
        self.b.ins().brif(many, body, &[], after, &[]);
        self.b.switch_to_block(body);
        let j = self.get(*i);
        let first = self.item(base, j, *stride);
        for k in 0..4 {
            let addr = self.b.ins().iadd_imm_s(first, k * i64::from(*stride));
            self.set(*at, addr);
            self.code(work);
        }
        let following = self.b.ins().iadd_imm_s(j, 4);
        self.set(*i, following);
        let more = self.b.ins().icmp(IntCC::SignedLessThan, following, last);
        self.b.ins().brif(more, body, &[], after, &[]);
        self.b.switch_to_block(after);
        // The ordinary loop executes at least the final iteration and
        // restores any temporaries that could be live past the end.
        true
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static OUTSIDE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(not(windows))]
#[test]
fn form_item_addresses_before_the_scan() {
    let mut project = crate::project::Project::open("", false);
    project.add("scan", "
        type Point = { x: int, y: int }
        function scan(points: Point[]): int {
            let count = 0
            const end = points.length
            for (let i = 1; i < end; i++) if (points[i].x < points[i].y) count++
            return count
        }
        function readsIndex(points: Point[]): int {
            let count = 0
            const end = points.length
            for (let i = 1; i < end; i++) if (points[i].x < i) count++
            return count
        }
        function skip(points: Point[]): int {
            let count = 0
            const end = points.length
            for (let i = 1; i < end; i += 2) if (points[i].x < points[i].y) count++
            return count
        }");
    project.checked(|p| {
        for (name, expected) in [("scan", true), ("readsIndex", false), ("skip", false)] {
            let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == name).unwrap();
            OUTSIDE.set(0);
            compile(p, &[i], &[], true, None).free();
            assert_eq!(OUTSIDE.get() > 0, expected, "{name}");
        }
    }).unwrap();
}
