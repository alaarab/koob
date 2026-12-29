//! Check a fixed window of list indices once before a short inner loop.
//! Shorter inputs still take the original loop, including its failure order.
use super::*;

impl Opt<'_, '_> {
    pub(super) fn neighbors(&mut self, code: Vec<Inst>, location: Option<u32>) -> Vec<Inst> {
        // Bound the extra compilation work. Only duplicate a flat loop with
        // enough accesses to pay for the length tests.
        if code.len() > 96 || self.regs.len() >= LARGE
            || code.iter().filter(|i| matches!(i, Inst::Item(..))).count() < 4
            || size(&code) > 96 {
            return vec![Inst::Loop(self.block(code), location)];
        }
        let mut body = Vec::with_capacity(code.len());
        let mut checks = vec![];
        for i in code {
            // Capture the bounds before the access. A later successful index
            // check may narrow them, but cannot justify skipping this one.
            let upper = if let Inst::Item(_, _, index, ..) = i {
                let (lo, hi) = self.range[self.get(index) as usize];
                (lo >= 0 && hi < LONGEST).then_some(hi)
            } else { None };
            let k = body.len();
            self.inst(i, &mut body);
            if let (Some(hi), Some(Inst::Item(_, list, ..))) = (upper, body.get(k)) {
                checks.push((k, *list, hi));
            }
            if leaves(&body) {
                break;
            }
        }
        // Neither a replacement nor an in-place resize can then invalidate
        // a length. A store alone changes an item, never the list header.
        let mut changes = false;
        each(&body, &mut |i| changes |= matches!(i, Inst::Runtime(..) | Inst::Call(..) | Inst::Given(..) | Inst::Loop(..)));
        if checks.len() < 4 || changes {
            return vec![Inst::Loop(body, location)];
        }
        let changed = written(&body);
        let mut sizes = Vec::<(R, i64)>::new();
        for &(_, list, hi) in &checks {
            if changed.binary_search(&list).is_ok() {
                return vec![Inst::Loop(body, location)];
            }
            if let Some((_, max)) = sizes.iter_mut().find(|(r, _)| *r == list) {
                *max = (*max).max(hi);
            } else {
                sizes.push((list, hi));
            }
        }
        if sizes.len() * 2 > checks.len() {
            return vec![Inst::Loop(body, location)];
        }
        let mut out = vec![];
        let mut all = None;
        for (list, hi) in sizes {
            let [len, last, fits] = [0; 3].map(|_| self.reg(false));
            out.extend([Inst::Len(len, list), Inst::Int(last, hi), Inst::Bin(Bin::Gt, fits, len, last, NO_CALL)]);
            all = Some(if let Some(prev) = all {
                let both = self.reg(false);
                out.push(Inst::Bin(Bin::And, both, prev, fits, NO_CALL));
                both
            } else { fits });
        }
        let mut fast = body.clone();
        for (k, list, _) in checks {
            let Inst::Item(r, _, index, size, _) = fast[k] else { unreachable!() };
            fast[k] = Inst::KnownItem(r, list, index, size);
        }
        out.push(Inst::If(all.unwrap(), vec![Inst::Loop(fast, location)], vec![Inst::Loop(body, location)]));
        out
    }
}

#[test]
fn a_row_of_neighbors_has_a_checked_fallback() {
    let mut project = crate::project::Project::open("", false);
    project.add("neighbors", "function neighbors(xs: int[], ref out: int[]) {
        for (let i = 1; i < 9; i++) out[i] = xs[i - 1] + xs[i] + xs[i + 1] > 1 ? 1 : 0
    }");
    project.checked(|p| {
        let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == "neighbors").unwrap();
        let mut b = crate::ir::Lower::func(p, &mut Default::default(), i);
        body(p, &mut b);
        let mut checks = vec![];
        each(&b.code, &mut |i| if let Inst::Loop(code, _) = i {
            checks.push(code.iter().filter(|i| matches!(i, Inst::Item(..))).count());
        });
        assert_eq!(checks, [0, 4]);
    }).unwrap();
}

// A fixed list in the frame has no aliases if every use forms an item
// address and each address is used only once, by its initializer or a load.
// Accept only unconditional, ordered initialization before the first read.
struct Offsets {
    ints: Vec<Option<i64>>,
    writes: Vec<u32>,
    ranges: HashMap<R, Range>,
    frames: HashMap<R, i64>,
}

impl Offsets {
    fn new(b: &Body) -> Option<Self> {
        if b.regs.len() >= LARGE || !b.code.iter().any(|i| matches!(i,
            Inst::Stack { room: 2..=8, size: 8, varies: false, .. })) { return None }
        let (mut writes, mut reads) = (vec![0; b.regs.len()], vec![0; b.regs.len()]);
        writes[..b.params].fill(1);
        cores::count(&b.code, &mut writes, &mut reads);
        let mut ints = vec![None; b.regs.len()];
        let mut loads = HashSet::new();
        each(&b.code, &mut |x| match *x {
            Inst::Int(r, n) if writes[r as usize] == 1 => ints[r as usize] = Some(n),
            Inst::Load(_, at, _) => { loads.insert(at); }
            _ => {}
        });
        let mut frames = HashMap::new();
        let mut tables = HashMap::new();
        for (k, inst) in b.code.iter().enumerate() {
            if let Inst::Stack { r, room, size, varies: false, .. } = *inst {
                frames.insert(r, room);
                if size == 8 && (2..=8).contains(&room) && writes[r as usize] == 1 {
                    tables.insert(r, (0, (0_i64, 0_i64), 0));
                }
            }
            each(std::slice::from_ref(inst), &mut |x| {
                let Inst::KnownItem(at, list, index, 8) = *x else { return };
                let Some((n, (lo, hi), uses)) = tables.get_mut(&list) else { return };
                if writes[at as usize] != 1 || reads[at as usize] != 1 { return }
                if *n == frames[&list] && loads.contains(&at) {
                    *uses += 1;
                } else if std::ptr::eq(x, inst) && ints[index as usize] == Some(*n) {
                    let Some(Inst::Store(to, spot, value)) = b.code.get(k + 1) else { return };
                    if *to != at || spot.from != 0 || spot.cell != Cell::Int { return }
                    let Some(v) = ints[*value as usize] else { return };
                    *lo = (*lo).min(v);
                    *hi = (*hi).max(v);
                    *uses += 1;
                    *n += 1;
                }
            });
        }
        let ranges: HashMap<_, _> = tables.into_iter().filter_map(|(r, (n, range, uses))| {
            (uses == reads[r as usize] && n == frames[&r] && uses > n as u32).then_some((r, range))
        }).collect();
        (!ranges.is_empty()).then_some(Self { ints, writes, ranges, frames })
    }

    // A candidate is base + offset. A running choice starts at base and
    // can only be replaced by a candidate. Both therefore stay in the same
    // window, including on paths where the comparison skips a read.
    fn window(&self, before: &[Inst], code: &[Inst]) -> Option<(R, R, Range, Vec<Inst>)> {
        let [Inst::Bin(Bin::Lt, c, i, end, _), Inst::If(test, yes, no),
            Inst::KnownItem(addr, offsets, j, 8), Inst::Load(by, from, spot),
            Inst::Bin(Bin::AddFast, next, a, one, _), Inst::Bin(Bin::Add, candidate, base, delta, loc),
            Inst::Item(_, list, index, ..), .., Inst::Copy(dst, src)] = code else { return None };
        let &(lo, hi) = self.ranges.get(offsets)?;
        if c != test || !yes.is_empty() || !matches!(no[..], [Inst::Break])
            || [j, a, dst].iter().any(|r| *r != i) || next != src || addr != from || by != delta || candidate != index
            || spot.from != 0 || spot.cell != Cell::Int || lo < -LONGEST || hi > LONGEST
            || self.ints[*one as usize] != Some(1) || self.ints[*end as usize] != Some(self.frames[offsets])
            || self.writes[*i as usize] != 2 || [addr, by, next, candidate].iter().any(|r| self.writes[**r as usize] != 1) {
            return None;
        }
        let [.., Inst::Copy(best, start), Inst::Copy(counter, zero)] = before else { return None };
        if start != base || counter != i || self.ints[*zero as usize] != Some(0) || size(code) > 64 { return None }
        let mut safe = true;
        each(code, &mut |x| {
            safe &= matches!(x, Inst::Int(..) | Inst::Float(..) | Inst::Copy(..) | Inst::Bin(..) | Inst::Un(..)
                | Inst::Load(..) | Inst::Item(..) | Inst::KnownItem(..) | Inst::If(..) | Inst::Break | Inst::Continue);
            registers(&mut cores::shallow(x), &mut |r, write| if write {
                safe &= r != base && r != list && (r != best || matches!(x, Inst::Copy(_, v) if v == candidate));
            });
        });
        if !safe { return None }
        let mut fast = code.to_vec();
        fast[5] = Inst::Bin(Bin::AddFast, *candidate, *base, *by, *loc);
        fn inside(code: &mut [Inst], list: R, indices: [R; 2]) {
            for x in code {
                match x {
                    Inst::Item(r, l, i, size, _) if *l == list && indices.contains(i) => *x = Inst::KnownItem(*r, *l, *i, *size),
                    Inst::If(_, yes, no) => { inside(yes, list, indices); inside(no, list, indices); }
                    _ => {}
                }
            }
        }
        inside(&mut fast[6..], *list, [*candidate, *best]);
        Some((*base, *list, (lo, hi), fast))
    }

    fn block(&self, code: &mut Vec<Inst>, regs: &mut Vec<bool>, left: &mut usize) {
        if *left == 0 { return }
        for k in (0..code.len()).rev() {
            if *left == 0 { break }
            let (before, rest) = code.split_at_mut(k);
            match &mut rest[0] {
                Inst::If(_, yes, no) => { self.block(yes, regs, left); self.block(no, regs, left); }
                Inst::Loop(body, loc) => {
                    let Some((base, list, (lo, hi), fast)) = self.window(before, body) else {
                        self.block(body, regs, left);
                        continue;
                    };
                    // Both distances fit in LONGEST. Subtracting hi from a
                    // nonnegative length cannot overflow, even on short inputs.
                    let [len, low, high, end, lower, upper, fits] = [0; 7].map(|_| {
                        let r = regs.len() as R;
                        regs.push(false);
                        r
                    });
                    let length = match self.frames.get(&list) {
                        Some(&n) => Inst::Int(len, n),
                        None => Inst::Len(len, list),
                    };
                    let fast = Inst::Loop(fast, *loc);
                    let slow = Inst::Loop(std::mem::take(body), *loc);
                    code.splice(k..=k, [
                        length, Inst::Int(low, -lo), Inst::Int(high, hi),
                        Inst::Bin(Bin::SubFast, end, len, high, NO_CALL),
                        Inst::Bin(Bin::Ge, lower, base, low, NO_CALL),
                        Inst::Bin(Bin::Lt, upper, base, end, NO_CALL),
                        Inst::Bin(Bin::And, fits, lower, upper, NO_CALL),
                        Inst::If(fits, vec![fast], vec![slow]),
                    ]);
                    *left -= 1;
                }
                _ => {}
            }
        }
    }
}

pub(super) fn relative(b: &mut Body) {
    if let Some(offsets) = Offsets::new(b) {
        offsets.block(&mut b.code, &mut b.regs, &mut 4);
        if !b.single.is_empty() { b.single.resize(b.regs.len(), false); }
        b.new_origins();
    }
}

#[test]
fn a_relative_window_keeps_every_check_on_the_slow_path() {
    // The second read is conditional, and can use a choice made on an
    // earlier iteration. A change to either list must invalidate the proof.
    let source = "function choose(xs: int[], origin: int): int {
        const offsets = [1, -1, 3, -2]
        let best = origin
        for (const delta of offsets) {
            const next = origin + delta
            if (xs[next] >= 0 && xs[next] < xs[best]) best = next
        }
        return best
    }";
    let checks = |src: &str| {
        let mut project = crate::project::Project::open("", false);
        project.add("window", src);
        let mut checks = vec![];
        project.checked(|p| {
            let i = crate::project::entry(p, "choose").unwrap();
            let mut locs = Locs::default();
            let b = crate::ir::Lower::func(p, &mut locs, i);
            let (bodies, _) = program(p, &mut locs, &[i], vec![b], &mut [], |_| true, true);
            each(&bodies[0].code, &mut |x| if let Inst::Loop(body, _) = x {
                let (mut add, mut item) = (0, 0);
                each(body, &mut |i| match i {
                    Inst::Bin(Bin::Add, ..) => add += 1,
                    Inst::Item(..) => item += 1,
                    _ => {}
                });
                checks.push((add, item));
            });
        }).unwrap();
        checks
    };
    assert_eq!(checks(source), [(0, 0), (1, 2)]);
    for changed in [
        source.replace("best = next", "best = 0"),
        source.replace("1, -1", "origin, -1"),
        source.replace("1, -1", "9223372036854775807, -1"),
        source.replace("const offsets", "let offsets").replace("let best", "offsets[1] = origin; let best"),
        source.replace("xs: int[]", "ref xs: int[]").replace("best = next", "xs.push(next)"),
    ] {
        let left = checks(&changed);
        assert_eq!(left.len(), 1, "{changed}");
        assert!(left[0].1 > 0, "{changed}");
    }
}
