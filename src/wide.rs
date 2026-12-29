//! Execute consecutive list updates with packed instructions. Only the loop
//! counter carries information between iterations. Floating-point operations
//! access the current item only. For integer windows, read and write buffers
//! must be separate, which we check again at run time.
use super::*;
use ir::{Bin, Un};
use cranelift_codegen::ir::{types::{F32X4, F64X2, I64X2}, Type};

#[path = "paired.rs"]
mod paired;

struct Plan<'a> {
    head: &'a [Inst],
    index: R,
    limit: R,
    step: Option<R>,
    work: &'a [Inst],
    ty: Type,
    buffers: Option<(R, R)>,
    record: Option<paired::Record>,
}

fn plan<'a>(b: &Body, code: &'a [Inst]) -> Option<Plan<'a>> {
    // Bound how much extra machine code and compilation time a loop can cost.
    if code.len() > 64 || !code.iter().any(|i| matches!(i, Inst::Store(..))) {
        return None;
    }
    let (head, rest) = code.split_at(usize::from(matches!(code.first(), Some(Inst::Len(..) | Inst::Int(..)))));
    let [Inst::Bin(Bin::Lt, c, i, end, _), Inst::If(test, yes, no), body @ ..,
        Inst::Copy(dst, src)] = rest else { return None };
    if c != test || !yes.is_empty() || !matches!(no[..], [Inst::Break]) || dst != i {
        return None;
    }
    // A read at i + 1 can supply the next index too. In that case the
    // addition must stay in the window and define the register just once.
    let (work, step) = match body {
        [work @ .., Inst::Bin(Bin::AddFast | Bin::Add, next, a, by, _)] if i == a && src == next => match work {
            [work @ .., Inst::Int(r, 1)] if r == by => (work, None),
            _ => (work, Some(*by)),
        },
        [.., Inst::Store(_, s, _)] if s.cell == Cell::Int => {
            let by = body.iter().find_map(|inst| match inst {
                Inst::Bin(Bin::AddFast, next, a, by, _) if i == a && src == next => Some(*by),
                _ => None,
            })?;
            (body, Some(by))
        }
        _ => return None,
    };
    let changed = opt::written(code);
    let fixed = |r: &R| changed.binary_search(r).is_err();
    let stable = match head {
        [] => fixed(end),
        // A worker gets its own stopping index. It can still contain the
        // original limit computation, even though the comparison no longer uses it.
        [Inst::Len(r, list)] => r != i && fixed(list) && (r == end || fixed(end)),
        [Inst::Int(r, _)] => r != i && (r == end || fixed(end)),
        _ => false,
    };
    if !stable || i == end || step.is_some_and(|r| !fixed(&r)) {
        return None;
    }

    if matches!(work.last(), Some(Inst::Store(_, s, _)) if s.cell == Cell::Int) {
        let buffers = window(work, *i, &fixed)?;
        return Some(Plan { head, index: *i, limit: *end, step, work, ty: I64X2, buffers: Some(buffers), record: None });
    }
    let single = !b.single.is_empty();
    let (cell, ty) = if single { (Cell::Single, F32X4) } else { (Cell::Float, F64X2) };
    if !single && matches!(work.first(), Some(Inst::KnownItem(_, _, _, n)) if *n >= 16) {
        let record = paired::record(work, *i, &fixed)?;
        return Some(Plan { head, index: *i, limit: *end, step, work, ty, buffers: None, record: Some(record) });
    }
    let mut addresses = vec![];
    let mut values = vec![];
    for inst in work {
        let number = |r: &R| b.regs[*r as usize] && b.is_single(*r) == single && (fixed(r) || values.contains(r));
        let r = match inst {
            Inst::KnownItem(at, list, index, size) if fixed(list) && i == index && *size == cell.size() && at != i && at != end => {
                addresses.push(*at);
                continue;
            }
            Inst::Store(at, spot, v) if addresses.contains(at) && spot.cell == cell && spot.from == 0 && number(v) => continue,
            Inst::Load(r, at, spot) if addresses.contains(at) && spot.cell == cell && spot.from == 0 => r,
            Inst::Float(r, _) => r,
            Inst::Copy(r, x) if number(x) => r,
            Inst::Bin(Bin::FAdd | Bin::FSub | Bin::FMul | Bin::FDiv, r, x, y, _) if number(x) && number(y) => r,
            Inst::Un(Un::FNeg | Un::FAbs | Un::Sqrt, r, x) if number(x) => r,
            _ => return None,
        };
        if b.is_single(*r) != single {
            return None;
        }
        values.push(*r);
    }
    Some(Plan { head, index: *i, limit: *end, step, work, ty, buffers: None, record: None })
}

/// A column is the loop index plus an invariant offset. Each packed load
/// starts at such a column, so its second lane is the next scalar iteration.
/// Only accept arithmetic already proved safe by the ordinary optimizer.
fn window(work: &[Inst], i: R, fixed: &impl Fn(&R) -> bool) -> Option<(R, R)> {
    #[derive(Clone, Copy, PartialEq)]
    enum Shape { Fixed, Column, Address(R), Pair }
    use Shape::*;
    let mut kinds = HashMap::from([(i, Column)]);
    let mut input = None;
    let [reads @ .., Inst::Store(dst, spot, result)] = work else { return None };
    for inst in reads {
        let kind = |r: &R| if fixed(r) { Some(Fixed) } else { kinds.get(r).copied() };
        let (r, k) = match inst {
            Inst::Int(r, _) => (r, Fixed),
            Inst::KnownItem(at, list, x, 8) if fixed(list) && kind(x)? == Column => (at, Address(*list)),
            Inst::Load(r, at, s) if s.cell == Cell::Int && s.from == 0 => {
                let Address(list) = kind(at)? else { return None };
                if *input.get_or_insert(list) != list {
                    return None;
                }
                (r, Pair)
            }
            Inst::Bin(op, r, a, b, _) => (r, match (op, kind(a)?, kind(b)?) {
                (Bin::AddFast | Bin::SubFast | Bin::MulFast, Fixed, Fixed) => Fixed,
                (Bin::AddFast | Bin::SubFast, Column, Fixed) | (Bin::AddFast, Fixed, Column) => Column,
                (Bin::AddFast | Bin::SubFast, Pair, Pair) => Pair,
                (Bin::Ge | Bin::Gt | Bin::Le | Bin::Lt | Bin::Eq | Bin::Ne, Pair, Fixed) => Pair,
                _ => return None,
            }),
            _ => return None,
        };
        if kinds.insert(*r, k).is_some() {
            return None;
        }
    }
    let Address(output) = *kinds.get(dst)? else { return None };
    (spot.from == 0 && kinds.get(result) == Some(&Pair) && output != input?).then_some((input?, output))
}

impl Gen<'_, '_, '_> {
    pub(super) fn wide(&mut self, code: &[Inst]) {
        if !cfg!(any(target_arch = "x86_64", target_arch = "aarch64")) || self.watch != Watch::Nothing && !self.counted {
            return;
        }
        let Some(p) = plan(self.body, code) else { return };
        self.code(p.head);
        let (start, end) = (self.get(p.index), self.get(p.limit));
        let n = self.bin(Bin::Distance, end, start);
        // Leave at least one iteration for the ordinary loop. It also sets all
        // variables that may still be read afterwards, just as the last round did.
        let groups = if p.work.len() <= 10 { 4 } else { 1 };
        let width = if p.record.is_some() { 4 } else { i64::from(p.ty.lane_count()) * groups };
        let mut many = self.b.ins().icmp_imm_s(IntCC::UnsignedGreaterThan, n, width);
        if let Some((input, output)) = p.buffers {
            let (a, b) = (self.get(input), self.get(output));
            let apart = self.b.ins().icmp(IntCC::NotEqual, a, b);
            many = self.b.ins().band(many, apart);
        }
        if let Some(r) = p.step {
            let step = self.get(r);
            let unit = self.b.ins().icmp_imm_s(IntCC::Equal, step, 1);
            many = self.b.ins().band(many, unit);
        }
        let (body, after) = (self.b.create_block(), self.b.create_block());
        let last = self.b.ins().iadd_imm_s(end, -width);
        self.b.ins().brif(many, body, &[], after, &[]);
        self.b.switch_to_block(body);
        let index = self.get(p.index);
        if let Some(record) = &p.record {
            self.paired(record, index, width);
        } else {
            for group in 0..groups {
                self.pack(&p, index, group as i32 * 16);
            }
        }
        let next = self.b.ins().iadd_imm_s(index, width);
        self.set(p.index, next);
        let more = self.b.ins().icmp(IntCC::SignedLessThan, next, last);
        self.b.ins().brif(more, body, &[], after, &[]);
        self.b.switch_to_block(after);
    }

    // In a nested loop the outer blocks are not sealed yet. A constant
    // from an outer scope still looks like a block argument to Cranelift.
    // Recover only literals with a single definition in the entire body.
    pub(super) fn scalar(&mut self, r: R) -> Value {
        let b = self.body;
        let literals = self.literals.get_or_insert_with(|| {
            let mut literals = vec![None; b.regs.len()];
            let mut seen = vec![false; b.regs.len()];
            seen[..b.params].fill(true);
            opt::each(&b.code, &mut |i| {
                opt::registers(&mut crate::cores::shallow(i), &mut |r, write| {
                    if write {
                        let k = *r as usize;
                        literals[k] = match i {
                            Inst::Int(_, n) if !seen[k] => Some(*n),
                            _ => None,
                        };
                        seen[k] = true;
                    }
                });
            });
            literals
        });
        if let Some(k) = literals[r as usize] { self.b.ins().iconst(I64, k) } else { self.get(r) }
    }

    // Fold a chain such as (i - row) + 1 into a byte displacement.
    // Leave the rest of the address alone if the displacement won't fit.
    fn column(&self, mut x: Value, size: u32) -> (Value, i32) {
        let dfg = &self.b.func.dfg;
        let mut displacement = 0i32;
        while let Some(def) = dfg.value_def(x).inst() {
            let InstructionData::Binary { opcode, args: [a, b] } = dfg.insts[def] else { break };
            let Some(k) = self.constant(b) else { break };
            let bytes = i128::from(k) * i128::from(size);
            let shift = match opcode {
                Opcode::Iadd => bytes,
                Opcode::Isub => -bytes,
                _ => break,
            };
            let Ok(n) = i32::try_from(i128::from(displacement) + shift) else { break };
            displacement = n;
            x = a;
        }
        (x, displacement)
    }

    fn pack(&mut self, p: &Plan, index: Value, offset: i32) {
        let mut values: HashMap<R, Value> = HashMap::new();
        // A list or worker's first item may start partway through a vector.
        let flags = MemFlagsData::new().with_notrap();
        values.insert(p.index, index);
        for inst in p.work {
            let scalar = |g: &mut Self, r: R| values.get(&r).copied().unwrap_or_else(|| g.scalar(r));
            let value = |g: &mut Self, r: R| values.get(&r).copied().unwrap_or_else(|| {
                let [x] = g.get_all([r]);
                g.b.ins().splat(p.ty, x)
            });
            let (r, v) = match *inst {
                Inst::KnownItem(r, list, x, size) => {
                    let list = self.get(list);
                    let column = scalar(self, x);
                    let (column, bytes) = self.column(column, size);
                    let at = self.item(list, column, size);
                    (r, self.b.ins().iadd_imm_s(at, i64::from(bytes)))
                }
                Inst::Load(r, at, _) => (r, self.b.ins().load(p.ty, flags, values[&at], offset)),
                Inst::Store(at, _, r) => {
                    let v = value(self, r);
                    self.b.ins().store(flags, v, values[&at], offset);
                    continue;
                }
                Inst::Int(r, n) => (r, self.b.ins().iconst(I64, n)),
                Inst::Bin(op, r, a, b, _) if p.ty == I64X2 => {
                    let (a, b) = (scalar(self, a), scalar(self, b));
                    let v = match op {
                        Bin::AddFast => self.b.ins().iadd(a, b),
                        Bin::SubFast => self.b.ins().isub(a, b),
                        Bin::MulFast => self.b.ins().imul(a, b),
                        _ => {
                            let cc = match op {
                                Bin::Ge => IntCC::SignedGreaterThanOrEqual,
                                Bin::Gt => IntCC::SignedGreaterThan,
                                Bin::Le => IntCC::SignedLessThanOrEqual,
                                Bin::Lt => IntCC::SignedLessThan,
                                Bin::Eq => IntCC::Equal,
                                Bin::Ne => IntCC::NotEqual,
                                _ => unreachable!(),
                            };
                            // Packed signed greater-than is a single instruction.
                            let (cc, b) = match (cc, self.constant(b)) {
                                (IntCC::SignedGreaterThanOrEqual, Some(k)) if k > i64::MIN =>
                                    (IntCC::SignedGreaterThan, self.b.ins().iconst(I64, k - 1)),
                                (IntCC::SignedLessThanOrEqual, Some(k)) if k < i64::MAX =>
                                    (IntCC::SignedLessThan, self.b.ins().iconst(I64, k + 1)),
                                _ => (cc, b),
                            };
                            let b = self.b.ins().splat(I64X2, b);
                            // True is an all-ones mask in each lane.
                            let mask = self.b.ins().icmp(cc, a, b);
                            self.b.ins().ineg(mask)
                        }
                    };
                    (r, v)
                }
                Inst::Float(r, f) => {
                    let x = if p.ty == F32X4 { self.b.ins().f32const(f as f32) } else { self.b.ins().f64const(f) };
                    (r, self.b.ins().splat(p.ty, x))
                }
                Inst::Copy(r, a) => (r, value(self, a)),
                Inst::Bin(op, r, a, b, loc) => {
                    let (a, b) = (value(self, a), value(self, b));
                    self.b.set_srcloc(SourceLoc::new(loc));
                    let v = self.bin(op, a, b);
                    self.b.set_srcloc(SourceLoc::default());
                    (r, v)
                }
                Inst::Un(op, r, a) => {
                    let x = value(self, a);
                    (r, match op {
                        Un::FAbs => self.b.ins().fabs(x),
                        Un::FNeg => self.b.ins().fneg(x),
                        Un::Sqrt => self.b.ins().sqrt(x),
                        _ => unreachable!(),
                    })
                }
                _ => unreachable!(),
            };
            values.insert(r, v);
        }
    }
}

#[test]
fn independent_updates_only() {
    for bits in [32, 64] {
        let mut project = crate::project::Project::open("", false);
        let source = format!("const FLOAT_BITS = {bits}
            function fadeTrail(ref xs: number[], glow: number) {{
                for (let i = 0; i < xs.length; i++) xs[i] = xs[i] * 0.75 + glow
            }}
            function previous(ref xs: number[]) {{
                for (let i = 1; i < xs.length; i++) xs[i] -= xs[i - 1]
            }}
            function running(ref xs: number[]) {{
                let sum = 0.0
                for (let i = 0; i < xs.length; i++) {{ sum += xs[i]; xs[i] = sum }}
            }}");
        project.add("light", &source);
        project.checked(|p| {
            for (name, expected) in [("fadeTrail", true), ("previous", false), ("running", false)] {
                let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == name).unwrap();
                for share in [true, false] {
                    let mut locs = Locs::default();
                    let b = Lower::func(p, &mut locs, i);
                    let (bodies, ids) = opt::program(p, &mut locs, &[i], vec![b], &mut [], |_| true, share);
                    for b in &bodies {
                        let mut found = false;
                        opt::each(&b.code, &mut |i| {
                            if let Inst::Loop(code, _) = i {
                                found |= plan(b, code).is_some();
                            }
                            // A packed loop now uses the same worker for both
                            // short and long inputs. Follow the actual call.
                            if let Inst::Cores { f, parallel: Some(_), .. } = i {
                                let worker = &bodies[ids.iter().position(|id| id == f).unwrap()];
                                assert!(share && expected);
                                assert!(worker.code.iter().any(|op| matches!(op, Inst::Wide { .. })));
                                found |= worker.code.iter().any(|op| matches!(op,
                                    Inst::Loop(code, _) if plan(worker, code).is_some()));
                            }
                        });
                        assert_eq!(found, expected, "{name}, {bits} bits, share {share}: {:?}", b.code);
                    }
                }
            }
        }).unwrap();
        let script = crate::Script::part(&project, "fadeTrail").unwrap();
        let fade = script.quick::<(&[f64], f64), Vec<f64>>("fadeTrail").unwrap();
        for n in 0..=35 {
            let xs: Vec<_> = (0..n).map(|i| i as f64 / 3.0).collect();
            let got = fade.call((&xs, 0.125)).unwrap();
            let want: Vec<_> = xs.iter().map(|&x| if bits == 32 {
                (x as f32 * 0.75 + 0.125) as f64
            } else {
                x * 0.75 + 0.125
            }).collect();
            assert_eq!(got, want);
            assert_eq!(script.taken(), n + 2); // call, rounds, last comparison
        }
    }
}

#[test]
fn adjacent_columns_need_distinct_buffers() {
    for (out, packed) in [("next", true), ("cells", false)] {
        let mut project = crate::project::Project::open("", false);
        let code = format!("function smooth(seed: int): int {{
            let cells: int[] = []
            let next: int[] = []
            for (let i = 0; i < 64; i++) {{
                cells.push(i < seed ? 1 : 0)
                next.push(0)
            }}
            for (let i = 1; i < 63; i++) {{
                {out}[i] = cells[i-1] + cells[i] + cells[i+1] >= 2 ? 1 : 0
            }}
            return {out}[1]
        }}");
        project.add("smooth", &code);
        project.checked(|p| {
            let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == "smooth").unwrap();
            let mut locs = Locs::default();
            let b = Lower::func(p, &mut locs, i);
            let (bodies, _) = opt::program(p, &mut locs, &[i], vec![b], &mut [], |_| true, true);
            let mut found = false;
            for b in &bodies {
                opt::each(&b.code, &mut |i| if let Inst::Loop(code, _) = i {
                    found |= plan(b, code).is_some();
                });
            }
            assert_eq!(found, packed, "{out} {:?}", bodies[0].code);
        }).unwrap();
    }
}
