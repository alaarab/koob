//! Clang combines adjacent fields of a unit on its own. Do the same in
//! Cranelift worker functions when two assignments have the same shape.
use super::{Body, Cell, Gen, Inst, InstBuilder, MemFlagsData, SourceLoc, F64X2, R};
use crate::ir::{Bin, Spot};

pub(super) struct Uses {
    writes: Vec<u32>,
    reads: Vec<u32>,
}

fn adjacent(a: Spot, b: Spot) -> bool {
    a.cell == Cell::Float && b.cell == Cell::Float && a.list == b.list && a.from.checked_add(8) == Some(b.from)
}

impl Uses {
    pub(super) fn new(body: &Body) -> Self {
        let (mut writes, mut reads) = (vec![0; body.regs.len()], vec![0; body.regs.len()]);
        writes[..body.params].fill(1);
        crate::cores::count(&body.code, &mut writes, &mut reads);
        Self { writes, reads }
    }

    /// The two assignments may use shared scalar inputs. All other
    /// temporaries must be defined and consumed here, in matching pairs.
    pub(super) fn width(&self, code: &[Inst]) -> Option<usize> {
        let Inst::Load(_, at, Spot { cell: Cell::Float, .. }) = code.first()? else { return None };
        let last = code.iter().take(12).position(|i| matches!(i, Inst::Store(..)))?;
        let n = last + 1;
        let (Inst::Store(x, a, s), Inst::Store(y, b, t)) = (&code[last], code.get(n + last)?) else { return None };
        if x != at || y != at || !adjacent(*a, *b) {
            return None;
        }
        let temporary = |r: R| self.writes[r as usize] == 1 && self.reads[r as usize] == 1;
        let mut temps = vec![];
        let mut arithmetic = false;
        for (left, right) in code[..last].iter().zip(&code[n..]) {
            let (r, q) = match (left, right) {
                (Inst::Load(r, x, u), Inst::Load(q, y, v)) if x == at && y == at && adjacent(*u, *v) => {
                    // The second read moves before the first store.
                    if v.from.abs_diff(a.from) < 8 {
                        return None;
                    }
                    (*r, *q)
                }
                (Inst::Bin(op, r, l, h, _), Inst::Bin(other, q, j, k, _))
                    if op == other && matches!(op, Bin::FAdd | Bin::FSub | Bin::FMul | Bin::FDiv) => {
                    for (&u, &v) in [(l, j), (h, k)] {
                        if u != v {
                            let i = temps.iter().position(|p| *p == (u, v))?;
                            temps.swap_remove(i);
                        }
                    }
                    arithmetic = true;
                    (*r, *q)
                }
                _ => return None,
            };
            if !temporary(r) || !temporary(q) {
                return None;
            }
            temps.push((r, q));
        }
        (arithmetic && temps == [(*s, *t)]).then_some(n)
    }
}

impl Gen<'_, '_, '_> {
    /// The second assignment has the same instructions with field
    /// offsets eight bytes higher, so only the first one is needed.
    pub(super) fn pair(&mut self, left: &[Inst]) {
        let flags = MemFlagsData::new().with_notrap();
        let mut values = vec![];
        for inst in left {
            match *inst {
                Inst::Load(r, at, s) => {
                    let base = self.get(at);
                    values.push((r, self.b.ins().load(F64X2, flags, base, s.from as i32)));
                }
                Inst::Bin(op, r, a, b, loc) => {
                    if self.profile.is_some() && loc != 0 {
                        self.b.set_srcloc(SourceLoc::new(loc));
                    }
                    let [a, b] = [a, b].map(|x| {
                        if let Some(&(_, v)) = values.iter().find(|(k, _)| *k == x) {
                            return v;
                        }
                        let uniform = self.get(x);
                        self.b.ins().splat(F64X2, uniform)
                    });
                    values.push((r, self.bin(op, a, b)));
                }
                Inst::Store(at, s, r) => {
                    let base = self.get(at);
                    let &(_, v) = values.iter().find(|(k, _)| *k == r).unwrap();
                    self.b.ins().store(flags, v, base, s.from as i32);
                }
                _ => unreachable!(),
            }
        }
    }
}

#[test]
fn adjacent_fields_require_independent_assignments() {
    let field = |from| Spot { list: 0, from, cell: Cell::Float };
    let width = |offset, other, extra| {
        let mut code = vec![
            Inst::Load(3, 0, field(0)),
            Inst::Bin(Bin::FMul, 4, 3, 1, 0),
            Inst::Store(0, field(offset), 4),
            Inst::Load(5, 0, field(8)),
            Inst::Bin(Bin::FMul, 6, 5, other, 0),
            Inst::Store(0, field(offset + 8), 6),
        ];
        if extra {
            code.push(Inst::Store(0, field(32), 4));
        }
        let b = Body { regs: vec![false, true, true, true, true, true, true], origins: vec![], single: vec![], params: 3, returns: vec![], code };
        Uses::new(&b).width(&b.code)
    };
    assert_eq!(width(0, 1, false), Some(3));
    assert_eq!(width(16, 1, false), Some(3));
    assert_eq!(width(8, 1, false), None); // y just changed
    assert_eq!(width(0, 2, false), None); // different multipliers
    assert_eq!(width(0, 1, true), None); // first product needed again
}
