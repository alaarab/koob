//! Bounds on integer fields of lists filled here. Unlike a fact about one load,
//! these must hold for every item on every trip through every loop.
use super::{cores, each, registers, Bin, Cell, Inst, Map, Range, Spot, ANY, R};

#[derive(Default)]
pub(super) struct Fields {
    local: Vec<bool>,
    ranges: Map<Spot, Range>,
}

impl Fields {
    pub(super) fn get(&self, at: R, s: Spot) -> Option<Range> {
        self.local.get(at as usize).copied().filter(|&l| l)?;
        self.ranges.get(&s).copied()
    }
}

pub(super) fn infer(code: &[Inst], n: usize, params: usize, given: &[Range]) -> Fields {
    let (mut reads, mut stores, mut fresh) = (false, false, false);
    each(code, &mut |i| match i {
        Inst::Runtime(_, "list" | "empty_list", ..) => fresh = true,
        Inst::Load(_, _, s) => reads |= s.cell == Cell::Int,
        Inst::Store(_, s, _) => stores |= s.cell == Cell::Int,
        _ => {}
    });
    if !fresh || !reads || !stores {
        return Fields::default();
    }

    // A list or item address can be local only if every path to it starts at a
    // fresh list. Push fills the new item with stores and unique only copies.
    // A parameter, call result, loaded list or bulk append rules it out, even
    // through copies around the back of a loop.
    let mut local = vec![true; n];
    local[..params].fill(false);
    let mut copies: Map<R, Vec<R>> = Map::default();
    let mut writes = vec![0u32; n];
    writes[..params].fill(1);
    each(code, &mut |i| {
        registers(&mut cores::shallow(i), &mut |r, w| {
            if w {
                writes[*r as usize] += 1;
                match i {
                    Inst::Runtime(_, "list" | "empty_list", ..) => {}
                    Inst::Runtime(_, "push" | "unique", args, _) => copies.entry(args[0]).or_default().push(*r),
                    Inst::Copy(_, a) | Inst::Item(_, a, ..) | Inst::KnownItem(_, a, ..) => copies.entry(*a).or_default().push(*r),
                    _ => local[*r as usize] = false,
                }
            }
        });
    });
    let mut todo: Vec<R> = copies.keys().copied().filter(|&r| !local[r as usize]).collect();
    while let Some(r) = todo.pop() {
        if let Some(next) = copies.remove(&r) {
            for a in next {
                if std::mem::replace(&mut local[a as usize], false) {
                    todo.push(a);
                }
            }
        }
    }

    // Take both arms of a conditional together. A register has a bound only
    // after all its definitions, including ones in later rounds, are accounted
    // for. A parameter or an unknown definition keeps its count above zero.
    let mut values = vec![(i64::MAX, i64::MIN); n];
    let mut ranges: Map<Spot, Range> = Map::default();
    for (r, &range) in given.iter().enumerate().filter(|g| g.1.0 > i64::MIN || g.1.1 < i64::MAX) {
        values[r] = range;
        writes[r] -= 1;
    }
    each(code, &mut |i| {
        let read = |r: R| {
            let (l, h) = values[r as usize];
            if writes[r as usize] == 0 && l <= h { (l, h) } else { ANY }
        };
        let (r, (l, h)) = match *i {
            Inst::Int(r, k) => (r, (k, k)),
            Inst::Copy(r, a) => (r, read(a)),
            Inst::Bin(op, r, a, b, _) => {
                let ((al, ah), (bl, bh)) = (read(a), read(b));
                let range = match op {
                    Bin::Rem | Bin::RemFast if bl > 0 => (1 - bh, bh - 1),
                    Bin::And if bl >= 0 => (0, bh),
                    Bin::And if al >= 0 => (0, ah),
                    Bin::Add | Bin::AddFast => (al.saturating_add(bl), ah.saturating_add(bh)),
                    Bin::Sub | Bin::SubFast => (al.saturating_sub(bh), ah.saturating_sub(bl)),
                    _ => return,
                };
                (r, range)
            }
            Inst::Store(_, s, a) if s.cell == Cell::Int => {
                // Include every store of the same field and type in the function.
                let (l, h) = read(a);
                let range = ranges.entry(s).or_insert((l, h));
                *range = (l.min(range.0), h.max(range.1));
                return;
            }
            _ => return,
        };
        let range = &mut values[r as usize];
        *range = (l.min(range.0), h.max(range.1));
        writes[r as usize] -= 1;
    });
    ranges.retain(|_, r| *r != ANY);
    Fields { local, ranges }
}

/// The same for a field that the program only adds a little to, such as the health of a unit, if there is a limit to how often.
/// `seen` has all numbers that each register can get. Returns whether this found out more.
///
/// No item can get lower than the lowest number that was stored in any of them by itself, less the most that one store can take
/// away from what it or another item had, for each time that it runs.
pub(super) fn steps(fields: &mut Fields, code: &[Inst], seen: &[Range], params: usize) -> bool {
    let mut defs: Map<R, Vec<&Inst>> = Map::default();
    collect(code, &mut defs);
    // A parameter also has the number that it came with, which no instruction here writes.
    defs.retain(|&r, _| r as usize >= params);
    let mut stores = vec![];
    count(code, 1, &defs, seen, &mut stores);
    let mut spots: Map<Spot, Option<Steps>> = Map::default();
    for (s, r, times) in stores {
        let all = spots.entry(s).or_insert(Some(Steps::default()));
        let one = follow(r, s, fields, &defs, seen, 0);
        *all = match (*all, one) {
            (Some(a), Some(b)) => Some(Steps {
                base: (a.base.0.min(b.base.0), a.base.1.max(b.base.1)),
                // Something that is stored again as it was can happen without a limit.
                down: a.down.saturating_add(b.down.saturating_mul(if b.down == 0 { 0 } else { times })),
                up: a.up.saturating_add(b.up.saturating_mul(if b.up == 0 { 0 } else { times })),
            }),
            _ => None,
        };
    }
    let mut better = false;
    for (s, steps) in spots {
        let Some(Steps { base: (low, high), down, up }) = steps else { continue };
        let old = fields.ranges.get(&s).copied().unwrap_or(ANY);
        let fits = |n: i128| n.abs() < ENOUGH as i128;
        if low > high || !fits(down) || !fits(up) {
            continue;
        }
        let new = ((low as i128 - down).max(old.0 as i128) as i64, (high as i128 + up).min(old.1 as i128) as i64);
        better |= new != old;
        fields.ranges.insert(s, new);
    }
    better
}
/// What is stored: numbers that don't depend on the field, or one from it after at most this much was taken away or added.
#[derive(Clone, Copy)]
struct Steps {
    base: Range,
    down: i128,
    up: i128,
}
impl Default for Steps {
    fn default() -> Self {
        Steps { base: (i64::MAX, i64::MIN), down: 0, up: 0 }
    }
}
/// Far from where a sum could fail.
const ENOUGH: i64 = 1 << 61;

fn known(r: R, seen: &[Range]) -> Option<Range> {
    seen.get(r as usize).copied().filter(|r| r.0 <= r.1 && r.0 > -ENOUGH && r.1 < ENOUGH)
}
fn collect<'c>(code: &'c [Inst], defs: &mut Map<R, Vec<&'c Inst>>) {
    for i in code {
        registers(&mut cores::shallow(i), &mut |r, w| if w { defs.entry(*r).or_default().push(i) });
        match i {
            Inst::If(_, x, y) => {
                collect(x, defs);
                collect(y, defs);
            }
            Inst::Loop(x, _) => collect(x, defs),
            _ => {}
        }
    }
}
/// Every path from a register back to the field or to known numbers. One that goes in a circle has no end.
fn follow(r: R, s: Spot, fields: &Fields, defs: &Map<R, Vec<&Inst>>, seen: &[Range], depth: u32) -> Option<Steps> {
    if let Some(base) = known(r, seen) {
        return Some(Steps { base, down: 0, up: 0 });
    }
    if depth == 12 {
        return None;
    }
    let mut all = Steps::default();
    for d in defs.get(&r)? {
        let next = |a: R| follow(a, s, fields, defs, seen, depth + 1);
        // The part that is known goes to what is stored by itself, too.
        let add = |a: R, (low, high): Range| next(a).map(|n| {
            let moved = |n: i64, by: i64| n.saturating_add(by);
            Steps {
                base: if n.base.0 <= n.base.1 { (moved(n.base.0, low), moved(n.base.1, high)) } else { n.base },
                down: n.down + (-(low as i128)).max(0),
                up: n.up + (high as i128).max(0),
            }
        });
        let one = match **d {
            Inst::Copy(_, a) => next(a),
            Inst::Load(_, at, from) if from == s && fields.local.get(at as usize) == Some(&true) => Some(Steps::default()),
            Inst::Bin(Bin::Add | Bin::AddFast, _, a, b, _) => match (known(a, seen), known(b, seen)) {
                (_, Some(n)) => add(a, n),
                (Some(n), _) => add(b, n),
                _ => None,
            },
            Inst::Bin(Bin::Sub | Bin::SubFast, _, a, b, _) => known(b, seen).and_then(|(l, h)| add(a, (-h, -l))),
            _ => None,
        }?;
        all.base = (all.base.0.min(one.base.0), all.base.1.max(one.base.1));
        (all.down, all.up) = (all.down.max(one.down), all.up.max(one.up));
    }
    Some(all)
}
/// All stores of whole numbers, with how often each one can happen.
fn count(code: &[Inst], times: i128, defs: &Map<R, Vec<&Inst>>, seen: &[Range], out: &mut Vec<(Spot, R, i128)>) {
    for i in code {
        match i {
            Inst::Store(_, s, r) if s.cell == Cell::Int => out.push((*s, *r, times)),
            Inst::If(_, x, y) => {
                count(x, times, defs, seen, out);
                count(y, times, defs, seen, out);
            }
            Inst::Loop(x, _) => {
                let rounds = rounds(x, defs, seen).unwrap_or(i128::MAX);
                count(x, times.saturating_mul(rounds), defs, seen, out);
            }
            _ => {}
        }
    }
}
/// How many rounds a loop has at most: it begins with `if (i < end)`, and each round that ends adds to `i`.
fn rounds(code: &[Inst], defs: &Map<R, Vec<&Inst>>, seen: &[Range]) -> Option<i128> {
    let one = |r: R| defs.get(&r).filter(|d| d.len() == 1).map(|d| d[0]);
    let start = code.iter().position(|i| !matches!(i, Inst::Int(..) | Inst::Len(..) | Inst::Bin(..)))?;
    let Inst::If(c, yes, no) = &code[start] else { return None };
    // Both the condition and the next number have to be worked out anew in each round.
    if !yes.is_empty() || !matches!(no[..], [Inst::Break]) || !super::writes_to(&code[..start], *c) {
        return None;
    }
    let (i, end, equal) = match *one(*c)? {
        Inst::Bin(Bin::Lt, _, a, b, _) | Inst::Bin(Bin::Gt, _, b, a, _) => (a, b, 0),
        Inst::Bin(Bin::Le, _, a, b, _) | Inst::Bin(Bin::Ge, _, b, a, _) => (a, b, 1),
        _ => return None,
    };
    let mut writes = 0;
    each(code, &mut |x| registers(&mut cores::shallow(x), &mut |r, w| writes += (w && *r == i) as u32));
    if writes != 1 {
        return None;
    }
    for x in &code[start + 1..] {
        match *x {
            Inst::Copy(r, a) if r == i => {
                if !super::writes_to(code, a) {
                    return None;
                }
                let Inst::Bin(Bin::Add | Bin::AddFast, _, x, by, _) = *one(a)? else { return None };
                let by = if x == i { by } else if by == i { x } else { return None };
                let ((first, _), (_, last)) = (seen.get(i as usize)?, seen.get(end as usize)?);
                // One more for the round that only finds out that it is over.
                return (known(by, seen)?.0 >= 1).then_some((*last as i128 - *first as i128 + equal + 1).max(1));
            }
            ref x if super::continues(x) => return None,
            _ => {}
        }
    }
    None
}

#[cfg(test)]
use super::body;

#[test]
fn local_field_bounds_cover_all_writes() {
    let mut project = crate::project::Project::open("", false);
    project.add("fields", "
        type Point = { x: int, r: int }
        function distance(seed: int): int {
            let points: Point[] = []
            for (let i = 0; i < 4; i++) points.push({ x: seed % 512, r: 3 + i % 6 })
            for (const p of points) p.x = (p.x + 1) % 512
            const d = points[0].x - points[1].x
            return d * d + points[0].r * points[1].r
        }
        function changed(seed: int): int {
            let points: Point[] = []
            points.push({ x: seed % 512, r: 1 })
            if (seed > 0) points[0].x = seed
            const x = points[0].x
            return x * x
        }
        function mixed(seed: int): int {
            let points: Point[] = []
            points.push({ x: seed > 0 ? 1 : seed, r: 1 })
            const x = points[0].x
            return x * x
        }
        function fromOutside(other: Point[], seed: int): int {
            let points: Point[] = []
            points.push({ x: seed % 512, r: 1 })
            if (seed > 0) points = other
            const x = points[0].x
            return x * x
        }");
    project.checked(|p| {
        for (name, checked) in [("distance", false), ("changed", true), ("mixed", true), ("fromOutside", true)] {
            let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == name).unwrap();
            let mut b = crate::ir::Lower::func(p, &mut Default::default(), i);
            body(p, &mut b);
            let mut mul = vec![];
            each(&b.code, &mut |i| if let Inst::Bin(op @ (Bin::Mul | Bin::MulFast), ..) = i {
                mul.push(*op);
            });
            assert_eq!(mul, if checked { vec![Bin::Mul] } else { vec![Bin::MulFast; 2] }, "{name}");
        }
    }).unwrap();
}

#[test]
fn counts_from_swapped_lists() {
    let mut project = crate::project::Project::open("", false);
    project.add("cells", "
        function total(seed: int): int {
            let cells: int[] = []
            let next: int[] = []
            for (let i = 0; i < 4; i++) {
                cells.push(i < seed ? 1 : 0)
                next.push(1)
            }
            for (let pass = 0; pass < 2; pass++) {
                next[0] = cells[0] + cells[1] >= 1 ? 1 : 0
                const old = cells
                cells = next
                next = old
            }
            return cells[0] + cells[1]
        }");
    project.checked(|p| {
        let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == "total").unwrap();
        let mut b = crate::ir::Lower::func(p, &mut Default::default(), i);
        body(p, &mut b);
        each(&b.code, &mut |i| assert!(!matches!(i, Inst::Bin(Bin::Add, ..)), "{i:?}"));
    }).unwrap();
}
