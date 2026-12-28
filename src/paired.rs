//! For records the lanes are adjacent fields of one item. Keep the new
//! values together when they feed another pair, as velocity feeds position.
use super::*;

pub(super) struct Record {
    list: R,
    stride: u32,
    pairs: Vec<(u32, Bin, Input)>,
}

enum Input {
    Earlier(usize),
    Invariant([Lane; 2]),
}

enum Lane {
    Reg(R),
    Literal(f64),
}

/// One update of a slot of a record, with no intervening effects.
struct Update {
    at: R,
    spot: ir::Spot,
    op: Bin,
    loaded: R,
    rhs: R,
    result: R,
}

fn update(code: &[Inst]) -> Option<Update> {
    let [Inst::Load(loaded, at, spot), Inst::Bin(op, result, x, rhs, _), Inst::Store(dst, field, value), ..] = code else { return None };
    if !matches!(op, Bin::FAdd | Bin::FSub | Bin::FMul | Bin::FDiv) || spot.cell != Cell::Float
        || at != dst || spot != field || loaded != x || rhs == loaded || result != value {
        return None;
    }
    Some(Update { at: *at, spot: *spot, op: *op, loaded: *loaded, rhs: *rhs, result: *result })
}

fn field<'a>(code: &'a [Inst], literals: &mut HashMap<R, f64>, seen: &mut Vec<R>) -> Option<(Update, &'a [Inst])> {
    let rest = if let [Inst::Float(r, x), rest @ ..] = code {
        literals.insert(*r, *x);
        seen.push(*r);
        rest
    } else { code };
    let f = update(rest)?;
    seen.extend([f.loaded, f.result]);
    Some((f, &rest[3..]))
}

pub(super) fn record(code: &[Inst], i: R, fixed: &impl Fn(&R) -> bool) -> Option<Record> {
    let [Inst::KnownItem(at, list, index, stride), tail @ ..] = code else { return None };
    let mut rest = tail;
    if *index != i || *at == i || !fixed(list) || *stride > i32::MAX as u32 / 4 {
        return None;
    }
    let mut literals = HashMap::new();
    let mut outputs = vec![];
    let mut pairs = vec![];
    let mut seen = vec![];
    while !rest.is_empty() {
        let (a, tail) = field(rest, &mut literals, &mut seen)?;
        // Reading a value before it is set on this round is a dependency
        // on the previous round, even if the later assignment is a literal.
        if matches!(tail.first(), Some(Inst::Float(r, _)) if *r == a.rhs) {
            return None;
        }
        let (b, tail) = field(tail, &mut literals, &mut seen)?;
        rest = tail;
        if a.at != *at || b.at != *at || a.spot.list != b.spot.list || a.op != b.op
            || a.spot.from.checked_add(8)? != b.spot.from || b.spot.from.checked_add(8)? > *stride {
            return None;
        }
        let invariant = |r: R| {
            if fixed(&r) { Some(Lane::Reg(r)) } else { literals.get(&r).copied().map(Lane::Literal) }
        };
        let input = if let Some(k) = outputs.iter().position(|&out| out == (a.rhs, b.rhs)) {
            Input::Earlier(k)
        } else {
            Input::Invariant([invariant(a.rhs)?, invariant(b.rhs)?])
        };
        outputs.push((a.result, b.result));
        pairs.push((a.spot.from, a.op, input));
    }
    seen.sort_unstable();
    if pairs.is_empty() || pairs.len() > 4 || seen.windows(2).any(|w| w[0] == w[1]) {
        return None;
    }
    Some(Record { list: *list, stride: *stride, pairs })
}

impl Gen<'_, '_, '_> {
    pub(super) fn paired(&mut self, record: &Record, index: Value, width: i64) {
        let flags = MemFlagsData::new().with_notrap();
        let list = self.get(record.list);
        let at = self.item(list, index, record.stride);
        let mut values = vec![];
        for k in 0..width {
            values.clear();
            for (offset, op, input) in &record.pairs {
                let from = (k * i64::from(record.stride) + i64::from(*offset)) as i32;
                let left = self.b.ins().load(F64X2, flags, at, from);
                let right = match input {
                    Input::Earlier(n) => values[*n],
                    Input::Invariant(lanes) => {
                        let [x, y] = lanes.each_ref().map(|lane| match lane {
                            Lane::Reg(r) => self.get(*r),
                            Lane::Literal(x) => self.b.ins().f64const(*x),
                        });
                        let pair = self.b.ins().scalar_to_vector(F64X2, x);
                        self.b.ins().insertlane(pair, y, 1)
                    }
                };
                let new = self.bin(*op, left, right);
                self.b.ins().store(flags, new, at, from);
                values.push(new);
            }
        }
    }
}

#[test]
fn a_pair_can_use_an_earlier_pair_but_not_an_updated_neighbor() {
    let mut project = crate::project::Project::open("", false);
    project.add("fields", "
        type Unit = { x: number, y: number, vx: number, vy: number }
        function moveAll(ref units: Unit[], wind: number) {
            for (const u of units) {
                u.vx += wind
                u.vy += 0.25
                u.x += u.vx
                u.y += u.vy
            }
        }
        function sequential(ref units: Unit[], wind: number) {
            for (const u of units) {
                u.x += wind
                u.y += u.x
            }
        }");
    project.checked(|p| {
        for (name, expected) in [("moveAll", true), ("sequential", false)] {
            let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == name).unwrap();
            let mut locs = Locs::default();
            let b = Lower::func(p, &mut locs, i);
            let (bodies, _) = opt::program(p, &mut locs, &[i], vec![b], &mut [], |_| true, true);
            let mut found = false;
            for b in &bodies {
                opt::each(&b.code, &mut |i| if let Inst::Loop(code, _) = i {
                    found |= plan(b, code).is_some_and(|p| p.record.is_some());
                });
            }
            assert_eq!(found, expected, "{name}");
        }
    }).unwrap();
}
