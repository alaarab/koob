//! Execute consecutive iterations of a number-list update with packed instructions.
//! Only the loop counter carries information between iterations. Every list access
//! is to that iteration's own item, so even aliases cannot link different lanes.
use super::*;
use ir::{Bin, Un};
use cranelift_codegen::ir::{types::{F32X4, F64X2}, Type};

struct Plan<'a> {
    head: &'a [Inst],
    index: R,
    limit: R,
    step: Option<R>,
    work: &'a [Inst],
    ty: Type,
}

fn plan<'a>(b: &Body, code: &'a [Inst]) -> Option<Plan<'a>> {
    // Bound how much extra machine code and compilation time a loop can cost.
    if code.len() > 40 || !code.iter().any(|i| matches!(i, Inst::Store(_, s, _) if matches!(s.cell, Cell::Float | Cell::Single))) {
        return None;
    }
    let (head, rest) = code.split_at(usize::from(matches!(code.first(), Some(Inst::Len(..) | Inst::Int(..)))));
    let [Inst::Bin(Bin::Lt, c, i, end, _), Inst::If(test, yes, no), work @ ..,
        Inst::Bin(Bin::AddFast | Bin::Add, next, a, by, _), Inst::Copy(dst, src)] = rest else { return None };
    if c != test || !yes.is_empty() || !matches!(no[..], [Inst::Break]) || i != a || dst != i || src != next {
        return None;
    }
    let (work, step) = match work {
        [work @ .., Inst::Int(r, 1)] if r == by => (work, None),
        _ => (work, Some(*by)),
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
    if !stable || i == end || step.is_some() && !fixed(by) {
        return None;
    }

    let single = !b.single.is_empty();
    let (cell, ty) = if single { (Cell::Single, F32X4) } else { (Cell::Float, F64X2) };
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
    Some(Plan { head, index: *i, limit: *end, step, work, ty })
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
        let width = i64::from(p.ty.lane_count()) * groups;
        let mut many = self.b.ins().icmp_imm_s(IntCC::UnsignedGreaterThan, n, width);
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
        for group in 0..groups {
            self.pack(&p, index, group as i32 * 16);
        }
        let next = self.b.ins().iadd_imm_s(index, width);
        self.set(p.index, next);
        let more = self.b.ins().icmp(IntCC::SignedLessThan, next, last);
        self.b.ins().brif(more, body, &[], after, &[]);
        self.b.switch_to_block(after);
    }

    fn pack(&mut self, p: &Plan, index: Value, offset: i32) {
        let mut values: HashMap<R, Value> = HashMap::new();
        // A list or worker's first item may start partway through a vector.
        let flags = MemFlagsData::new().with_notrap();
        for inst in p.work {
            let value = |g: &mut Self, r: R| values.get(&r).copied().unwrap_or_else(|| {
                let [x] = g.get_all([r]);
                g.b.ins().splat(p.ty, x)
            });
            let (r, v) = match *inst {
                Inst::KnownItem(r, list, _, size) => {
                    let list = self.get(list);
                    (r, self.item(list, index, size))
                }
                Inst::Load(r, at, _) => (r, self.b.ins().load(p.ty, flags, values[&at], offset)),
                Inst::Store(at, _, r) => {
                    let v = value(self, r);
                    self.b.ins().store(flags, v, values[&at], offset);
                    continue;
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
                    let (bodies, _) = opt::program(p, &mut locs, &[i], vec![b], &mut [], |_| true, share);
                    for b in &bodies {
                        let mut found = false;
                        opt::each(&b.code, &mut |i| {
                            if let Inst::Loop(code) = i {
                                found |= plan(b, code).is_some();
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
