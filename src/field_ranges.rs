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

pub(super) fn infer(code: &[Inst], n: usize, params: usize) -> Fields {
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
