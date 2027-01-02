//! Two changes to loops, after everything else is optimized. A loop that adds one item to a
//! list each time makes room for all of them first. And a loop whose rounds don't depend on
//! each other is also written as a function that does some of the rounds, so that several
//! cores can share the work. The runtime decides that while the loop runs, by how long it
//! takes, and a program always does the same as if it ran on one core.
use crate::check::Cell;
use crate::ir::{Bin, Body, Inst, Packed, Spot, Un, R};
use crate::opt::{each, registers, written};
use std::collections::{HashMap, HashSet};

#[path = "tally.rs"]
mod tally;
#[path = "tree.rs"]
pub mod tree;

/// Runtime functions that only compute something.
const PLAIN: [&str; 19] = [
    "sin", "cos", "atan2", "exp", "ln", "pow", "noise", "fmod", "to_int", "text_eq", "text_cmp", "find_int", "find_text", "known",
    "is_int", "parse_int_or", "is_float", "fail", "slice_eq",
];
/// Those that give back their first list, changed.
const SAME_LIST: [&str; 12] = ["unique", "reuse", "cut", "push", "insert", "remove", "shorten", "sort", "sort_by", "append", "reverse", "extend"];
/// Those that make, change or free lists, and touch nothing else. None of them makes a text.
const LISTS: [&str; 23] = [
    "empty_list", "list", "unique", "reuse", "cut", "push", "fits_extend", "fits_lists", "extend", "shorten", "remove", "append", "slice_list", "reverse",
    "insert", "last", "retain", "release", "sort", "sort_by", "list_eq", "rows_eq", "find",
];
/// Rounds that make lists are worth sharing even if there are few of them, if each does at least this much.
const LONG_ROUND: u64 = 200;
/// The work that a loop needs before it's worth asking the runtime, in simple instructions.
const ENOUGH: u64 = 8000;
/// Sums must stay below this, which is far enough from overflow for rounding not to matter.
const SAFE: f64 = (1u64 << 62) as f64;

/// What a worker puts next to a largest or smallest number, where the size of a sum is otherwise. `add_sums` knows them.
const LARGEST: f64 = -1.0;
const LOWEST: f64 = -2.0;

/// A function without side effects can still fail, for example on division by zero.
pub struct Estimate {
    cost: u64,
    can_reserve: bool,
    /// Whether it also makes or changes lists. That can only happen in a heap of its own, see `alone`.
    lists: bool,
    /// Which parameters it computes with, so they are numbers and not lists.
    numbers: Vec<bool>,
}
pub type Plain = HashMap<usize, Estimate>;

pub fn plain<'b>(bodies: impl Iterator<Item = (usize, &'b Body)>) -> Plain {
    // Calls come after what they call in most programs, and one that doesn't isn't plain.
    let mut plain = Plain::new();
    for (i, b) in bodies {
        let lists = !is_plain(&b.code, &plain, false);
        if !lists || keeps_to_lists(&b.code, &plain) {
            let f = Func::new(b.regs.clone(), b.params, &b.code).learn(&b.code, &plain);
            let numbers = (0..b.params).map(|r| f.number(r as R)).collect();
            plain.insert(i, Estimate { cost: cost(&b.code, &plain), can_reserve: !lists && can_reserve(&b.code, &plain), lists, numbers });
        }
    }
    plain
}
fn is_plain(code: &[Inst], plain: &Plain, stores: bool) -> bool {
    let mut fine = true;
    each(code, &mut |i| match i {
        Inst::Runtime(_, name, _, _) => fine &= PLAIN.contains(name),
        Inst::Call(_, f, ..) => fine &= plain.get(f).is_some_and(|e| !e.lists),
        Inst::Store(..) => fine &= stores,
        Inst::Cores { .. } | Inst::Given(..) => fine = false,
        _ => {}
    });
    fine
}
/// Whether code only computes something, and works with lists.
fn keeps_to_lists(code: &[Inst], plain: &Plain) -> bool {
    let mut fine = true;
    each(code, &mut |i| match i {
        Inst::Runtime(_, name, _, _) => fine &= PLAIN.contains(name) || LISTS.contains(name),
        Inst::Call(_, f, ..) => fine &= plain.contains_key(f),
        Inst::Cores { .. } | Inst::Given(..) => fine = false,
        _ => {}
    });
    fine
}
/// Whether all that the loop gets from outside are numbers. It can then only reach lists that it made itself, and literals, which never
/// change. So each core can do rounds in a heap of its own.
fn alone(f: &Func, code: &[Inst], changed: &HashSet<R>) -> bool {
    let mut lengths: HashMap<R, u32> = HashMap::new();
    let mut uses: HashMap<R, u32> = HashMap::new();
    each(code, &mut |i| {
        if let Inst::Len(_, list) = i {
            *lengths.entry(*list).or_default() += 1;
        }
        registers(&mut shallow(i), &mut |r, w| if !w { *uses.entry(*r).or_default() += 1 });
    });
    uses.iter().all(|(&r, &n)| {
        changed.contains(&r) || f.number(r) || lengths.get(&r) == Some(&n)
            || matches!(f.defs.get(&r), Some(Inst::Table(..) | Inst::Text(..) | Inst::Desc(..)))
    })
}
fn cost(code: &[Inst], plain: &Plain) -> u64 {
    let one = |i: &Inst| match i {
        Inst::Loop(x, _) => 16 * cost(x, plain),
        Inst::If(_, x, y) => 1 + (cost(x, plain) + cost(y, plain)) / 2,
        Inst::Call(_, f, ..) => 5 + plain.get(f).map_or(10, |e| e.cost),
        Inst::Runtime(..) => 20,
        Inst::Bin(Bin::FDiv | Bin::Div | Bin::Rem | Bin::DivFast | Bin::RemFast, ..) | Inst::Un(Un::Sqrt, ..) => 8,
        Inst::Int(..) | Inst::Float(..) | Inst::Table(..) | Inst::Text(..) | Inst::Desc(..) | Inst::Copy(..) => 0,
        _ => 1,
    };
    code.iter().map(one).fold(1, u64::saturating_add).min(1 << 32)
}

/// What a function knows about its registers.
pub(crate) struct Func {
    pub regs: Vec<bool>,
    origins: Vec<u32>,
    /// How often each one is written and read.
    writes: Vec<u32>,
    reads: Vec<u32>,
    /// The instruction that writes a register, for those that only one writes.
    defs: HashMap<R, Inst>,
    /// Every register that is copied to one with several writes.
    copies: HashMap<R, Vec<R>>,
    /// Those that are known to hold a number, and not a list or a text.
    numbers: HashSet<R>,
    /// Where a row begins in a list that `rows` made room in, and the counter of the outer loop. No two rounds of that one share an item.
    rows: HashMap<R, R>,
    /// The lists that `tables` made. Each round has one that nothing else in the loop can reach.
    fresh: HashSet<R>,
}
impl Func {
    pub fn new(regs: Vec<bool>, params: usize, code: &[Inst]) -> Func {
        let n = regs.len();
        let mut f = Func { regs, origins: vec![], writes: vec![0; n], reads: vec![0; n], defs: HashMap::new(), copies: HashMap::new(), numbers: HashSet::new(), rows: HashMap::new(), fresh: HashSet::new() };
        f.writes[..params].fill(1);
        count(code, &mut f.writes, &mut f.reads);
        each(code, &mut |i| {
            if let Inst::Copy(r, a) = i {
                if f.writes[*r as usize] > 1 {
                    f.copies.entry(*r).or_default().push(*a);
                }
            }
            if let Inst::Bin(op, r, a, b, _) = i {
                f.numbers.insert(*r);
                if !matches!(op, Bin::Eq | Bin::Ne) {
                    f.numbers.extend([*a, *b]);
                }
            }
            registers(&mut shallow(i), &mut |r, w| {
                if w && f.writes[*r as usize] == 1 {
                    f.defs.insert(*r, shallow(i));
                }
            });
        });
        f.settle();
        f
    }
    /// Adds all variables that only ever get numbers, also if they get them from each other. This looks at each copy once, as a program can
    /// have very many.
    fn settle(&mut self) {
        let mut users = HashMap::<R, Vec<R>>::new();
        let mut other = vec![];
        for r in 0..self.regs.len() as R {
            let from = match self.defs.get(&r) {
                Some(Inst::Copy(_, a)) => std::slice::from_ref(a),
                Some(Inst::Int(..) | Inst::Un(..) | Inst::Len(..)) => &[],
                None => match self.copies.get(&r) {
                    Some(all) if all.len() == self.writes[r as usize] as usize => &all[..],
                    _ => {
                        other.push(r);
                        continue;
                    }
                },
                _ => {
                    other.push(r);
                    continue;
                }
            };
            from.iter().for_each(|a| users.entry(*a).or_default().push(r));
        }
        other.retain(|r| !self.number(*r));
        // What gets something that may be no number may be none either, unless something computes with it.
        let mut maybe = vec![false; self.regs.len()];
        other.iter().for_each(|r| maybe[*r as usize] = true);
        while let Some(a) = other.pop() {
            for &r in users.get(&a).into_iter().flatten() {
                if !maybe[r as usize] && !self.number(r) {
                    maybe[r as usize] = true;
                    other.push(r);
                }
            }
        }
        self.numbers.extend((0..self.regs.len() as R).filter(|r| !maybe[*r as usize]));
    }
    /// What a called function computes with is a number here, too.
    fn learn(mut self, code: &[Inst], plain: &Plain) -> Func {
        each(code, &mut |i| {
            if let Inst::Call(_, g, args, _) = i {
                if let Some(e) = plain.get(g) {
                    self.numbers.extend(args.iter().zip(&e.numbers).filter(|(_, number)| **number).map(|(a, _)| *a));
                }
            }
        });
        self.settle();
        self
    }
    pub fn reg(&mut self, float: bool) -> R {
        self.regs.push(float);
        self.writes.push(1);
        self.reads.push(1);
        self.regs.len() as R - 1
    }
    /// Whether it is known to hold a number, and not a list or a text.
    fn number(&self, r: R) -> bool {
        self.regs[r as usize] || self.numbers.contains(&r)
    }
    /// The number in a register that never holds another one.
    fn int(&self, r: R) -> Option<i64> {
        match self.defs.get(&r) {
            Some(Inst::Int(_, n)) => Some(*n),
            Some(Inst::Copy(_, a)) => self.int(*a),
            _ => None,
        }
    }
}
/// The instruction without those inside it.
pub fn shallow(i: &Inst) -> Inst {
    match i {
        Inst::If(c, ..) => Inst::If(*c, vec![], vec![]),
        Inst::Loop(_, at) => Inst::Loop(vec![], *at),
        i => i.clone(),
    }
}
pub(super) fn count(code: &[Inst], writes: &mut [u32], reads: &mut [u32]) {
    each(code, &mut |i| {
        registers(&mut shallow(i), &mut |r, w| if w { writes[*r as usize] += 1 } else { reads[*r as usize] += 1 });
    });
}

/// Changes the loops of a function. The new functions get numbers from `first` on, and without
/// that all the work stays on one core.
pub fn body(b: &mut Body, plain: &Plain, first: Option<usize>, chunks: &mut Vec<Body>) {
    let mut any = false;
    each(&b.code, &mut |i| any |= matches!(i, Inst::Loop(..)));
    if !any {
        return;
    }
    let mut code = std::mem::take(&mut b.code);
    if first.is_some() {
        let (mut writes, mut reads) = (vec![0; b.regs.len()], vec![0; b.regs.len()]);
        count(&code, &mut writes, &mut reads);
        plain_choices(&mut code, &b.regs, &writes, &reads);
    }
    let mut f = Func::new(std::mem::take(&mut b.regs), b.params, &code).learn(&code, plain);
    let mut fallback = HashMap::new();
    // Both changes in room (reserving space and counting matches)
    // allocate registers. If neither applied, all of the original read
    // counts and definitions are still valid.
    let before = f.regs.len();
    let code = room(&mut f, code, plain, &mut fallback, first.is_some());
    if f.regs.len() != before {
        let (rows, fresh) = (std::mem::take(&mut f.rows), std::mem::take(&mut f.fresh));
        f = Func::new(f.regs, b.params, &code).learn(&code, plain);
        (f.rows, f.fresh) = (rows, fresh);
    }
    b.code = match first {
        Some(first) => {
            let groups = groups(&f, &code);
            f.origins = std::mem::take(&mut b.origins);
            let code = share(&mut f, code, plain, &groups, first, chunks, &fallback);
            b.origins = std::mem::take(&mut f.origins);
            code
        }
        None => rounds(&mut f, code),
    };
    if !fallback.is_empty() {
        restore_loops(&mut b.code, &mut fallback);
        debug_assert!(fallback.is_empty());
    }
    b.regs = f.regs;
    b.new_origins();
}

/// A loop that counts up by one to a limit that stays the same.
pub(crate) struct Counted {
    /// Where the comparison is. What comes before it finds the limit.
    pub at: usize,
    pub i: R,
    limit: R,
}
/// Only looks at how the loop starts, not whether each round moves `i` by one.
fn head(f: &Func, code: &[Inst]) -> Option<Counted> {
    let at = code.iter().position(|i| matches!(i, Inst::Bin(Bin::Lt, ..)))?;
    let &Inst::Bin(_, c, i, limit, _) = &code[at] else { return None };
    let Some(Inst::If(c2, x, y)) = code.get(at + 1) else { return None };
    if c != *c2 || !x.is_empty() || !matches!(y[..], [Inst::Break]) || f.reads[c as usize] != 1 {
        return None;
    }
    let changed: HashSet<R> = written(code).into_iter().collect();
    let mut known = HashSet::new();
    for i in &code[..at] {
        let fine = match i {
            Inst::Int(..) | Inst::Float(..) | Inst::Desc(..) | Inst::Table(..) | Inst::Text(..) => true,
            Inst::Copy(_, a) | Inst::Len(_, a) | Inst::Un(_, _, a) => !changed.contains(a) || known.contains(a),
            Inst::Bin(Bin::AddFast | Bin::SubFast | Bin::MulFast, _, a, b, _) => [a, b].iter().all(|a| !changed.contains(a) || known.contains(*a)),
            _ => false,
        };
        let mut once = true;
        registers(&mut i.clone(), &mut |r, w| {
            if w {
                once &= f.writes[*r as usize] == 1;
                known.insert(*r);
            }
        });
        if !fine || !once {
            return None;
        }
    }
    (!changed.contains(&limit) || known.contains(&limit)).then_some(Counted { at, i, limit }).filter(|_| changed.contains(&i))
}
/// Whether `t` is one more than `i`.
fn next(f: &Func, i: R, t: R) -> bool {
    matches!(f.defs.get(&t), Some(Inst::Bin(Bin::Add | Bin::AddFast, _, a, b, _))
        if *a == i && f.int(*b) == Some(1) || *b == i && f.int(*a) == Some(1))
}
/// `straight` asks for a loop without `continue`.
fn counted(f: &Func, code: &[Inst], straight: bool) -> Option<Counted> {
    counts(f, code, straight, false)
}
/// The same for a loop that may also be left earlier.
pub(crate) fn counted_until(f: &Func, code: &[Inst]) -> Option<Counted> {
    counts(f, code, false, true)
}
fn counts(f: &Func, code: &[Inst], straight: bool, leave: bool) -> Option<Counted> {
    let l = head(f, code)?;
    let changed: HashSet<R> = written(code).into_iter().collect();
    // Everything else that leaves the round, or changes `i`.
    fn steps(f: &Func, changed: &HashSet<R>, code: &[Inst], i: R, top: bool, inside: bool, straight: bool, leave: bool) -> bool {
        for (k, x) in code.iter().enumerate() {
            let fine = match x {
                Inst::Copy(r, t) if *r == i => {
                    let one = changed.contains(t) && next(f, i, *t);
                    let last = if k + 1 == code.len() { top } else { matches!(code[k + 1], Inst::Continue) };
                    one && last && !inside
                }
                Inst::Return(_) => leave,
                Inst::Break => inside || leave,
                Inst::Continue => {
                    inside || !straight && k > 0 && matches!(code[k - 1], Inst::Copy(r, _) if r == i)
                }
                Inst::If(_, x, y) => steps(f, changed, x, i, false, inside, straight, leave) && steps(f, changed, y, i, false, inside, straight, leave),
                Inst::Loop(x, _) => steps(f, changed, x, i, false, true, straight, leave),
                x => {
                    let mut fine = true;
                    registers(&mut x.clone(), &mut |r, w| fine &= !w || *r != i);
                    fine
                }
            };
            if !fine {
                return false;
            }
        }
        true
    }
    let ends = matches!(code.last(), Some(Inst::Copy(r, _)) if *r == l.i);
    (ends && steps(f, &changed, &code[l.at + 2..], l.i, true, false, straight, leave)).then_some(l)
}
/// Computes the limit of a loop in front of it.
pub(crate) fn limit(f: &mut Func, code: &[Inst], l: &Counted, out: &mut Vec<Inst>) -> R {
    let mut new: HashMap<R, R> = HashMap::new();
    for i in &code[..l.at] {
        let mut i = i.clone();
        registers(&mut i, &mut |r, w| {
            if w {
                let n = f.reg(f.regs[*r as usize]);
                new.insert(*r, n);
            }
            *r = new.get(r).copied().unwrap_or(*r);
        });
        out.push(i);
    }
    new.get(&l.limit).copied().unwrap_or(l.limit)
}

// ---- Counting rounds ----

/// Counts the rounds of a loop in front of it, where that can't be told from counting each one:
/// nothing in the loop fails, calls or shows anything, so too few steps have only one outcome.
/// Without a second way out, C compilers can do several rounds at once.
fn rounds(f: &mut Func, code: Vec<Inst>) -> Vec<Inst> {
    let mut out = Vec::with_capacity(code.len());
    for i in code {
        match i {
            Inst::If(c, x, y) => {
                let x = rounds(f, x);
                out.push(Inst::If(c, x, rounds(f, y)));
            }
            Inst::Loop(x, at) => {
                let x = rounds(f, x);
                if let Some(l) = Some(&x).filter(|x| never_fails(x)).and_then(|x| counted(f, x, false).or_else(|| moves_early(f, x))) {
                    let end = limit(f, &x, &l, &mut out);
                    out.push(Inst::Rounds(l.i, end));
                }
                out.push(Inst::Loop(x, at));
            }
            i => out.push(i),
        }
    }
    out
}
/// The same as `counted`, for a loop that moves on to the next item right after it reads one.
fn moves_early(f: &Func, code: &[Inst]) -> Option<Counted> {
    let l = head(f, code)?;
    let body = &code[l.at + 2..];
    let k = body.iter().position(|i| matches!(i, Inst::Copy(r, _) if *r == l.i))?;
    let Inst::Copy(_, t) = body[k] else { return None };
    let new = body[..k].iter().any(|i| matches!(i, Inst::Bin(_, r, ..) if *r == t));
    let (mut moves, mut breaks, mut skips) = (0, 0, false);
    each(code, &mut |i| {
        registers(&mut shallow(i), &mut |r, w| moves += (w && *r == l.i) as u32);
        breaks += matches!(i, Inst::Break) as u32;
    });
    each(&body[..k], &mut |i| skips |= matches!(i, Inst::Continue));
    // The only way out is the one where the limit is reached.
    (new && next(f, l.i, t) && moves == 1 && breaks == 1 && !skips).then_some(l)
}
fn never_fails(code: &[Inst]) -> bool {
    let mut fine = true;
    each(code, &mut |i| match i {
        Inst::Bin(Bin::Add | Bin::Sub | Bin::Mul | Bin::Div | Bin::Rem, ..) | Inst::Item(..) => fine = false,
        Inst::Runtime(_, name, _, _) => fine &= ["sin", "cos", "atan2", "exp", "ln", "pow", "noise", "fmod"].contains(name),
        Inst::Call(..) | Inst::Given(..) | Inst::Cores { .. } | Inst::Loop(..) | Inst::Rounds(..) | Inst::Return(_) => fine = false,
        _ => {}
    });
    fine
}

// ---- Making room ----

/// Reserving an entire list must not fail before a loop prints, calls
/// the host or reports an error in the calculation of an item.
fn can_reserve(code: &[Inst], plain: &Plain) -> bool {
    let mut safe = true;
    each(code, &mut |i| match i {
        Inst::Bin(Bin::Add | Bin::Sub | Bin::Mul | Bin::Div | Bin::Rem, ..)
        | Inst::Item(..) | Inst::Given(..) => safe = false,
        Inst::Call(_, f, ..) => safe &= plain.get(f).is_some_and(|e| e.can_reserve),
        Inst::Runtime(_, name, ..) => safe &= matches!(*name, "push" | "last" | "retain" | "release")
            || PLAIN.contains(name) && *name != "fail",
        _ => {}
    });
    safe
}

// Keep a single push in a pure loop eligible for sharing even if computing
// an item can fail. Check space first. No other allocation may intervene.
fn can_try(code: &[Inst], plain: &Plain) -> bool {
    let (mut pure, mut pushes) = (true, 0);
    each(code, &mut |i| match i {
        Inst::Runtime(_, "push", ..) => pushes += 1,
        Inst::Runtime(_, name, ..) => pure &= *name == "last" || PLAIN.contains(name),
        Inst::Call(_, f, ..) => pure &= plain.get(f).is_some_and(|e| !e.lists),
        Inst::Given(..) => pure = false,
        _ => {}
    });
    pure && pushes == 1
}

// The original loop uses the same registers as the fast path. Restore
// it after the sharing proof has counted the writes in the fast path.
fn restore_loops(code: &mut [Inst], fallback: &mut HashMap<R, Inst>) {
    for i in code {
        match i {
            Inst::If(c, x, y) => {
                restore_loops(x, fallback);
                if let Some(original) = fallback.remove(c) {
                    debug_assert!(y.is_empty());
                    y.push(original);
                } else {
                    restore_loops(y, fallback);
                }
            }
            Inst::Loop(x, _) => restore_loops(x, fallback),
            _ => {}
        }
    }
}

fn room(f: &mut Func, code: Vec<Inst>, plain: &Plain, fallback: &mut HashMap<R, Inst>, counts: bool) -> Vec<Inst> {
    let mut out = Vec::with_capacity(code.len());
    for i in code {
        match i {
            Inst::If(c, x, y) => {
                let x = room(f, x, plain, fallback, counts);
                out.push(Inst::If(c, x, room(f, y, plain, fallback, counts)));
            }
            Inst::Loop(mut x, at) => {
                if let Some(fits) = Some(&mut x).filter(|_| counts).and_then(|x| rows(f, x, at, plain, fallback, &mut out).or_else(|| tables(f, x, at, plain, fallback, &mut out))) {
                    let (fits, before) = fits;
                    let x = room(f, x, plain, fallback, counts);
                    out.push(Inst::If(fits, before.into_iter().chain([Inst::Loop(x, at)]).collect(), vec![]));
                    continue;
                }
                let mut x = room(f, x, plain, fallback, counts);
                let mut guard = None;
                let mut finish = None;
                if let Some(l) = counted(f, &x, true) {
                    // Script step limits can fail before the count does.
                    if counts {
                        finish = tally::count(f, &mut x, &l, &mut out);
                    }
                    let safe = can_reserve(&x, plain);
                    if !safe && !can_try(&x, plain) {
                        out.push(Inst::Loop(x, at));
                        if let Some(finish) = finish { out.extend(finish); }
                        continue;
                    }
                    let mut end = None;
                    let mut k = l.at;
                    while k + 4 < x.len() {
                        k += 1;
                        let Some((list, desc)) = one_push(f, &x, k) else { continue };
                        let end = *end.get_or_insert_with(|| limit(f, &x, &l, &mut out));
                        let [n, d, len, base, new, index] = [0; 6].map(|_| f.reg(false));
                        out.extend([
                            Inst::Bin(Bin::Distance, n, end, l.i, 0),
                            Inst::Desc(d, desc),
                        ]);
                        if !safe {
                            let fits = f.reg(false);
                            out.push(Inst::Runtime(Some(fits), "fits_extend", vec![list, d, n], crate::ir::NO_CALL));
                            fallback.insert(fits, Inst::Loop(x.clone(), at));
                            guard = Some((fits, out.len()));
                        }
                        out.extend([
                            Inst::Len(len, list),
                            Inst::Bin(Bin::SubWrap, base, len, l.i, 0),
                            Inst::Runtime(Some(new), "extend", vec![list, d, n], crate::ir::NO_CALL),
                            Inst::Copy(list, new),
                        ]);
                        let Inst::KnownItem(to, _, _, size) = x[k + 3] else { unreachable!() };
                        x.splice(k..k + 4, [Inst::Bin(Bin::AddWrap, index, base, l.i, 0), Inst::KnownItem(to, list, index, size)]);
                    }
                }
                out.push(Inst::Loop(x, at));
                if let Some((fits, start)) = guard {
                    let fast = out.split_off(start);
                    out.push(Inst::If(fits, fast, vec![]));
                }
                if let Some(finish) = finish {
                    out.extend(finish);
                }
            }
            i => out.push(i),
        }
    }
    out
}
/// A loop, and the first one in it, which does the same number of rounds each time.
struct Nested {
    l: Counted,
    m: Counted,
    /// Where the inner one is.
    place: usize,
    writes: Vec<u32>,
    reads: Vec<u32>,
}
fn nested(f: &Func, code: &[Inst]) -> Option<Nested> {
    let l = counted(f, code, true)?;
    let place = (l.at + 2..code.len()).find(|&k| matches!(code[k], Inst::Loop(..)))?;
    let Inst::Loop(inner, _) = &code[place] else { unreachable!() };
    let m = counted(f, inner, true)?;
    let (mut writes, mut reads) = (vec![0; f.regs.len()], vec![0; f.regs.len()]);
    count(code, &mut writes, &mut reads);
    // The inner loop begins at 0 in each round, and its limit is the same in all of them.
    let start = code[l.at + 2..place].iter().rev().find_map(|i| match i {
        Inst::Copy(r, a) if *r == m.i => Some(f.int(*a) == Some(0)),
        _ => None,
    });
    if start != Some(true) || writes[m.i as usize] != 2 {
        return None;
    }
    let mut own = HashSet::new();
    let mut same = true;
    for i in &inner[..m.at] {
        registers(&mut i.clone(), &mut |r, w| if w { own.insert(*r); } else { same &= writes[*r as usize] == 0 || own.contains(r) });
    }
    if !same || writes[m.limit as usize] != 0 && !own.contains(&m.limit) {
        return None;
    }
    Some(Nested { l, m, place, writes, reads })
}
/// A loop that makes a list in each round, fills it in a loop of its own and adds it to a list of lists. With this, all of them are made
/// before the loop, as long as they will be, and each round only fills the one that belongs to it. So the cores can share the rounds.
/// Between the two it may also read and change the items of its list.
/// The result is the same as for `rows`.
fn tables(f: &mut Func, code: &mut Vec<Inst>, at: Option<u32>, plain: &Plain, fallback: &mut HashMap<R, Inst>, out: &mut Vec<Inst>) -> Option<(R, Vec<Inst>)> {
    let Nested { l, m, place, writes, reads } = nested(f, code)?;
    let Inst::Loop(inner, _) = &code[place] else { unreachable!() };
    let (writes, reads) = (|r: R| writes[r as usize], |r: R| reads[r as usize]);
    // Only these do anything but compute, so nothing else can see the lists.
    let (mut pure, mut made, mut pushes, mut counts, mut uniques) = (true, 0, 0, 0, 0);
    each(code, &mut |i| match i {
        Inst::Runtime(_, name, ..) => match *name {
            "list" => made += 1,
            "push" => pushes += 1,
            "retain" | "release" => counts += 1,
            "unique" => uniques += 1,
            name => pure &= name == "last" || PLAIN.contains(&name),
        },
        Inst::Call(_, g, ..) => pure &= plain.get(g).is_some_and(|e| !e.lists),
        Inst::Given(..) | Inst::Cores { .. } => pure = false,
        _ => {}
    });
    if !pure || made != 1 || pushes != 2 || counts != 0 && counts != 2 || uniques > 1 {
        return None;
    }
    // The new list, and the variable that holds it while it grows.
    let start = (l.at + 2..place).find(|&k| matches!(code[k], Inst::Runtime(_, "list", ..)))?;
    let Inst::Runtime(Some(empty), _, how, _) = &code[start] else { return None };
    let (empty, zero) = (*empty, *how.get(1)?);
    let held = (start + 1..place).find(|&k| matches!(code[k], Inst::Copy(_, a) if a == empty))?;
    let Inst::Copy(row, _) = code[held] else { unreachable!() };
    let (k, list, desc) = (m.at + 2..inner.len().saturating_sub(3)).find_map(|k| one_push(f, inner, k).map(|(list, desc)| (k, list, desc)))?;
    let (Inst::Runtime(Some(new), ..), Inst::KnownItem(to, _, _, size)) = (&inner[k], &inner[k + 3]) else { unreachable!() };
    let (new, to, size) = (*new, *to, *size);
    // Then the list of lists gets it.
    let (j, all, all_desc) = (place + 1..code.len().saturating_sub(4)).find_map(|k| one_push(f, code, k).map(|(list, desc)| (k, list, desc)))?;
    let (Inst::Runtime(Some(longer), ..), Inst::KnownItem(last, _, _, 8), Inst::Store(there, cell, value)) = (&code[j], &code[j + 3], &code[j + 4]) else { return None };
    let (longer, last, cell) = (*longer, *last, *cell);
    // Before it changes an item, it makes sure that nobody else has the list. Nobody does.
    let own = (place + 1..j).find_map(|k| match &code[k..k + 2] {
        [Inst::Runtime(Some(own), "unique", args, _), Inst::Copy(to, from)] if args[0] == row && *to == row && from == own => Some((k, *own)),
        _ => None,
    });
    if own.is_none() && uniques > 0 {
        return None;
    }
    let same = |r: R| r == row || own.is_some_and(|o| o.1 == r);
    let kept = |k: usize, what: &str| matches!(&code[k], Inst::Runtime(None, name, args, _) if *name == what && matches!(args[..], [a] if same(a)));
    let counted = counts == 2;
    if list != row || all == row || *there != last || !same(*value) || cell.cell != Cell::Int || cell.from != 0 || f.int(zero) != Some(0)
        || counted && !(kept(j - 1, "retain") && code.get(j + 5).is_some() && kept(j + 5, "release")) {
        return None;
    }
    // Nothing else uses any of them, apart from items of the new list once it is full.
    let mut items = 0;
    code[place + 1..j].iter().for_each(|i| each(std::slice::from_ref(i), &mut |i| {
        items += matches!(i, Inst::Item(_, a, ..) | Inst::KnownItem(_, a, ..) | Inst::Len(_, a) if same(*a)) as u32;
    }));
    let changed = own.is_some() as u32;
    let (own_writes, own_reads) = own.map_or((0, 0), |o| (writes(o.1), reads(o.1)));
    if (writes(row), writes(empty), writes(new), writes(all), writes(longer), writes(last)) != (2 + changed, 1, 1, 1, 1, 1)
        || (reads(empty), reads(new), reads(all), reads(longer), reads(last)) != (1, 3, 1, 3, 1)
        || own_writes != changed || reads(row) + own_reads != if counted { 4 } else { 2 } + 2 * changed + items
        || [Some(row), own.map(|o| o.1)].into_iter().flatten().any(|r| f.reads[r as usize] != reads(r)) {
        return None;
    }

    let inner = inner.clone();
    let end = limit(f, code, &l, out);
    let width = limit(f, &inner, &m, out);
    let [n, zero, w, d, most, each, words, head, sum, need, room] = [0; 11].map(|_| f.reg(false));
    out.extend([
        Inst::Bin(Bin::Distance, n, end, l.i, 0),
        Inst::Int(zero, 0),
        Inst::Bin(Bin::Distance, w, width, zero, 0),
        // What all lists take at most, in items of the outer one: each takes the next power of two.
        Inst::Int(each, 2 * ((size as i64 + 7) / 8)),
        Inst::Bin(Bin::MulWrap, words, w, each, 0),
        Inst::Int(head, 32),
        Inst::Bin(Bin::AddWrap, sum, words, head, 0),
        Inst::Bin(Bin::MulWrap, need, sum, n, 0),
        Inst::Desc(d, all_desc),
        Inst::Int(most, 1 << 20),
        Inst::Runtime(Some(room), "fits_lists", vec![all, need], crate::ir::NO_CALL),
    ]);
    let mut fits = room;
    for (op, a, b) in [(Bin::Le, n, most), (Bin::Ge, n, zero), (Bin::Le, w, most), (Bin::Ge, w, zero)] {
        let (fine, both) = (f.reg(false), f.reg(false));
        out.extend([Inst::Bin(op, fine, a, b, 0), Inst::Bin(Bin::And, both, fits, fine, 0)]);
        fits = both;
    }
    fallback.insert(fits, Inst::Loop(code.clone(), at));

    // All lists, before the loop.
    let [first, len, grown, t, t0, more, one, next, item_desc] = [0; 9].map(|_| f.reg(false));
    let [fresh, full, index, item] = [0; 4].map(|_| f.reg(false));
    let before = vec![
        Inst::Copy(first, l.i),
        Inst::Len(len, all),
        Inst::Runtime(Some(grown), "extend", vec![all, d, n], crate::ir::NO_CALL),
        Inst::Copy(all, grown),
        Inst::Desc(item_desc, desc),
        Inst::Int(one, 1),
        Inst::Int(t0, 0),
        Inst::Copy(t, t0),
        Inst::Loop(vec![
            Inst::Bin(Bin::Lt, more, t, n, 0),
            Inst::If(more, vec![], vec![Inst::Break]),
            Inst::Runtime(Some(fresh), "list", vec![item_desc, zero], crate::ir::NO_CALL),
            Inst::Runtime(Some(full), "extend", vec![fresh, item_desc, w], crate::ir::NO_CALL),
            Inst::Bin(Bin::AddWrap, index, len, t, 0),
            Inst::KnownItem(item, all, index, 8),
            Inst::Store(item, cell, full),
            Inst::Bin(Bin::AddFast, next, t, one, 0),
            Inst::Copy(t, next),
        ], None),
    ];
    // Each round takes its own.
    let [round, place_of, slot, mine, mark, spot] = [0; 6].map(|_| f.reg(false));
    code.drain(if counted { j - 1..j + 6 } else { j..j + 5 });
    if let Some((k, _)) = own {
        code.drain(k..k + 2);
    }
    for i in &mut code[place + 1..] {
        rename(std::slice::from_mut(i), &mut |r, w| if !w && same(*r) { *r = mine });
    }
    let Inst::Loop(inner, _) = &mut code[place] else { unreachable!() };
    inner.splice(k..k + 4, [Inst::Bin(Bin::AddWrap, spot, mark, m.i, 0), Inst::KnownItem(to, mine, spot, size)]);
    code.splice(held..=held, [
        Inst::Bin(Bin::SubWrap, round, l.i, first, 0),
        Inst::Bin(Bin::AddWrap, place_of, len, round, 0),
        Inst::KnownItem(slot, all, place_of, 8),
        Inst::Load(mine, slot, cell),
        Inst::Int(mark, 0),
    ]);
    code.remove(start);
    f.rows.insert(mark, l.i);
    f.fresh.insert(mine);
    Some((fits, before))
}
/// Makes room for all items that a loop in a loop adds to a list, one in each of its rounds, if the inner one always does as many.
/// Every item then has its place, so the rounds of the outer loop don't depend on each other. `code` is the outer loop, which this changes.
/// The result says whether there is room, and has what comes right before the loop if so.
fn rows(f: &mut Func, code: &mut Vec<Inst>, at: Option<u32>, plain: &Plain, fallback: &mut HashMap<R, Inst>, out: &mut Vec<Inst>) -> Option<(R, Vec<Inst>)> {
    let Nested { l, m, place, writes, reads } = nested(f, code)?;
    if code[place + 1..].iter().any(|i| matches!(i, Inst::Loop(..))) {
        return None;
    }
    // All that fails or does something has to be in the original loop too, in the same order. Only then may the room come first.
    if !can_try(code, plain) {
        return None;
    }
    let Inst::Loop(inner, _) = &code[place] else { unreachable!() };
    let (k, list, desc) = (m.at + 2..inner.len().saturating_sub(3)).find_map(|k| one_push(f, inner, k).map(|(list, desc)| (k, list, desc)))?;
    let (Inst::Runtime(Some(new), ..), Inst::KnownItem(to, _, _, size)) = (&inner[k], &inner[k + 3]) else { unreachable!() };
    let (new, to, size) = (*new, *to, *size);
    // Nothing else in the outer loop uses the list either.
    if writes[list as usize] != 1 || reads[list as usize] + reads[new as usize] != 4 {
        return None;
    }

    let inner = inner.clone();
    let end = limit(f, code, &l, out);
    let width = limit(f, &inner, &m, out);
    let [n, zero, w, all, d, most, room] = [0; 7].map(|_| f.reg(false));
    out.extend([
        Inst::Bin(Bin::Distance, n, end, l.i, 0),
        Inst::Int(zero, 0),
        Inst::Bin(Bin::Distance, w, width, zero, 0),
        Inst::Bin(Bin::MulWrap, all, n, w, 0),
        Inst::Desc(d, desc),
        Inst::Int(most, 1 << 31),
        Inst::Runtime(Some(room), "fits_extend", vec![list, d, all], crate::ir::NO_CALL),
    ]);
    // Of numbers this small the product can't be too large. A count above i64::MAX is below 0 here.
    let mut fits = room;
    for (op, a, b) in [(Bin::Le, n, most), (Bin::Ge, n, zero), (Bin::Le, w, most)] {
        let (fine, both) = (f.reg(false), f.reg(false));
        out.extend([Inst::Bin(op, fine, a, b, 0), Inst::Bin(Bin::And, both, fits, fine, 0)]);
        fits = both;
    }
    fallback.insert(fits, Inst::Loop(code.clone(), at));
    let [first, len, longer, round, offset, row, index] = [0; 7].map(|_| f.reg(false));
    let before = vec![
        Inst::Copy(first, l.i),
        Inst::Len(len, list),
        Inst::Runtime(Some(longer), "extend", vec![list, d, all], crate::ir::NO_CALL),
        Inst::Copy(list, longer),
    ];
    let Inst::Loop(inner, _) = &mut code[place] else { unreachable!() };
    inner.splice(k..k + 4, [Inst::Bin(Bin::AddWrap, index, row, m.i, 0), Inst::KnownItem(to, list, index, size)]);
    code.splice(place..place, [
        Inst::Bin(Bin::SubWrap, round, l.i, first, 0),
        Inst::Bin(Bin::MulWrap, offset, round, w, 0),
        Inst::Bin(Bin::AddWrap, row, len, offset, 0),
    ]);
    f.rows.insert(row, l.i);
    Some((fits, before))
}
/// The list, and its type, that the four instructions at `k` add an item to, if nothing else
/// in the loop uses it.
fn one_push(f: &Func, code: &[Inst], k: usize) -> Option<(R, u32)> {
    let [Inst::Runtime(Some(new), "push", args, _), Inst::Copy(list, a), Inst::Runtime(Some(last), "last", of, _), Inst::KnownItem(_, b, c, _)] =
        &code[k..k + 4]
    else {
        return None;
    };
    let same = |r: &R| r == new || r == list;
    let Some(Inst::Desc(_, d)) = f.defs.get(&args[1]) else { return None };
    if args[0] != *list || a != new || !same(&of[0]) || !same(b) || c != last {
        return None;
    }
    let (mut writes, mut reads) = (vec![0; f.regs.len()], vec![0; f.regs.len()]);
    count(code, &mut writes, &mut reads);
    // The four use them four times.
    let alone = writes[*list as usize] == 1 && reads[*list as usize] + reads[*new as usize] == 4 && f.reads[*new as usize] == reads[*new as usize];
    (alone && f.reads[*last as usize] == 1).then_some((*list, *d))
}

// ---- Sharing the work ----

/// Which registers could hold the same list: two with the same number might.
struct Groups {
    group: Vec<R>,
    /// The same, but only for lists that are in no other list.
    names: Vec<R>,
    /// Whether the list could also be an item of another list.
    inside: HashSet<R>,
}
fn groups(f: &Func, code: &[Inst]) -> Groups {
    fn find(g: &mut [R], mut r: R) -> R {
        while g[r as usize] != r {
            g[r as usize] = g[g[r as usize] as usize];
            r = g[r as usize];
        }
        r
    }
    fn join(g: &mut [R], a: R, b: R) {
        let (a, b) = (find(g, a), find(g, b));
        g[a as usize] = b;
    }
    let mut group: Vec<R> = (0..f.regs.len() as R).collect();
    let mut names = group.clone();
    let mut spots: HashMap<Spot, R> = HashMap::new();
    let mut nested = vec![];
    each(code, &mut |i| match i {
        Inst::Copy(a, b) => {
            join(&mut group, *a, *b);
            join(&mut names, *a, *b);
        }
        Inst::Runtime(Some(a), name, args, _) if SAME_LIST.contains(name) => {
            join(&mut group, *a, args[0]);
            join(&mut names, *a, args[0]);
        }
        Inst::Load(r, _, s) | Inst::Store(_, s, r) if s.cell == Cell::Int => {
            nested.push(*r);
            join(&mut group, *r, *spots.entry(*s).or_insert(*r));
        }
        _ => {}
    });
    let inside = nested.into_iter().map(|r| find(&mut group, r)).collect();
    for r in 0..group.len() as R {
        group[r as usize] = find(&mut group, r);
        names[r as usize] = find(&mut names, r);
    }
    Groups { group, names, inside }
}
/// The registers with lists that this code, which comes right before the loop, has just made or
/// made unique. Every variable holds its own count, so no other register has the same list.
fn just_made(f: &Func, before: &[Inst], code: &[Inst], groups: &Groups) -> HashMap<R, R> {
    let after = before.iter().rposition(|i| matches!(i, Inst::Store(..) | Inst::Call(..) | Inst::Given(..) | Inst::If(..) | Inst::Loop(..)));
    let mut made: HashMap<R, R> = HashMap::new();
    for i in &before[after.map_or(0, |k| k + 1)..] {
        match i {
            // The old list stays in use, and can be the same.
            Inst::Runtime(Some(r), "reuse", args, _) => {
                let name = groups.names[args[0] as usize];
                made.extend(groups.names.iter().enumerate().filter(|n| *n.1 == name).map(|n| (n.0 as R, *r)));
            }
            Inst::Runtime(Some(r), "extend" | "unique", args, _) => {
                made.insert(args[0], *r);
                made.insert(*r, *r);
            }
            Inst::Runtime(Some(r), "list", _, _) => {
                made.insert(*r, *r);
            }
            Inst::Copy(a, b) => {
                match made.get(b).copied() {
                    Some(m) => made.insert(*a, m),
                    None => made.remove(a),
                };
            }
            i => registers(&mut shallow(i), &mut |r, w| {
                if w {
                    made.remove(r);
                }
            }),
        }
    }
    // Copies in the loop. One that sometimes holds something else counts as both.
    for _ in 0..4 {
        each(code, &mut |i| {
            if let Inst::Copy(a, b) = i {
                if let Some(&m) = made.get(b) {
                    made.insert(*a, m);
                }
            }
        });
    }
    // One that sometimes holds another list tells nothing.
    let mut clear = true;
    each(code, &mut |i| {
        if let Inst::Copy(a, b) = i {
            clear &= !made.contains_key(a) || made.contains_key(b);
        }
    });
    let mut made = if clear { made } else { HashMap::new() };
    made.extend(f.fresh.iter().map(|&r| (r, r)));
    made
}

/// `fallback` has the loops that `restore_loops` puts back later.
fn share(f: &mut Func, code: Vec<Inst>, plain: &Plain, groups: &Groups, first: usize, chunks: &mut Vec<Body>, fallback: &HashMap<R, Inst>) -> Vec<Inst> {
    let mut out = Vec::with_capacity(code.len());
    for i in code {
        match i {
            Inst::If(c, x, y) => {
                let x = share(f, x, plain, groups, first, chunks, fallback);
                out.push(Inst::If(c, x, share(f, y, plain, groups, first, chunks, fallback)));
            }
            Inst::Loop(x, at) => {
                let l = counted(f, &x, false).filter(|l| !short(f, l) || !is_plain(&x, plain, true) && cost(&x, plain) >= LONG_ROUND);
                match l.and_then(|l| Some((independent(f, &x, &l, plain, groups, &just_made(f, &out, &x, groups))?, l))) {
                    Some((work, l)) => {
                        // Rounds that make or fill lists have loops of their own, which are written as functions too. Clang does better with those.
                        // Only the shared rounds call them, as the original loop is just for failures.
                        let mut rows = false;
                        each(&x, &mut |i| registers(&mut shallow(i), &mut |r, _| rows |= f.fresh.contains(r)));
                        let body = (work.alone || rows).then(|| {
                            let mut body = share(f, x.clone(), plain, groups, first, chunks, fallback);
                            restore_loops(&mut body, &mut fallback.clone());
                            body
                        });
                        let id = first + chunks.len();
                        chunks.push(chunk(f, x, body, at, &l, &work, id, plain, &mut out));
                    }
                    None => out.push(Inst::Loop(share(f, x, plain, groups, first, chunks, fallback), at)),
                }
            }
            i => out.push(i),
        }
    }
    out
}

/// Whether a loop is known to have so few rounds that asking the runtime about them only costs.
fn short(f: &Func, l: &Counted) -> bool {
    const FEW: i64 = 64;
    // It never starts below 0 if nothing else is ever written to `i`.
    let from_zero = f.copies.get(&l.i).is_some_and(|all| {
        all.len() == f.writes[l.i as usize] as usize && all.iter().all(|&a| f.int(a).is_some_and(|n| n >= 0) || next(f, l.i, a))
    });
    from_zero && f.int(l.limit).is_some_and(|n| n <= FEW) && std::env::var_os("SHARE_ALL").is_none()
}

/// Writes `best = Math.max(best, x)` and `best = Math.max(x, best)` as `if (x > best) best = x`.
fn plain_choices(code: &mut Vec<Inst>, regs: &[bool], writes: &[u32], reads: &[u32]) {
    let mut k = 0;
    while k < code.len() {
        if let [Inst::Bin(op, c, a, b, at), Inst::Copy(t, first), Inst::If(test, yes, no), Inst::Copy(best, last), ..] = &code[k..] {
            let (op, c, a, b, at, t, first, best) = (*op, *c, *a, *b, *at, *t, *first, *best);
            if let ([Inst::Copy(to, second)], true) = (&yes[..], no.is_empty() && *test == c && *last == t && reads[c as usize] == 1) {
                let second = *second;
                // The choice is used just here, and is one of the two that are compared.
                let fine = *to == t && writes[t as usize] == 2 && reads[t as usize] == 1 && !regs[best as usize] && first != second
                    && t != best && (first, second) != (t, t) && [(a, b), (b, a)].contains(&(first, second));
                let op = match op {
                    Bin::Gt | Bin::Ge | Bin::Lt | Bin::Le if first == best => Some(op),
                    Bin::Gt if second == best => Some(Bin::Le),
                    Bin::Ge if second == best => Some(Bin::Lt),
                    Bin::Lt if second == best => Some(Bin::Ge),
                    Bin::Le if second == best => Some(Bin::Gt),
                    _ => None,
                };
                if let (true, Some(op)) = (fine, op) {
                    let x = if first == best { second } else { first };
                    code.splice(k..k + 4, [Inst::Bin(op, c, a, b, at), Inst::If(c, vec![Inst::Copy(best, x)], vec![])]);
                }
            }
        }
        match &mut code[k] {
            Inst::If(_, x, y) => {
                plain_choices(x, regs, writes, reads);
                plain_choices(y, regs, writes, reads);
            }
            Inst::Loop(x, _) => plain_choices(x, regs, writes, reads),
            _ => {}
        }
        k += 1;
    }
}
/// The registers that a loop only raises to a larger number, `if (x > best) best = x`, or only lowers, and then true.
/// The order of the rounds doesn't matter for them, nor does it if several cores begin with the same number.
fn extremes(f: &Func, code: &[Inst], i: R, writes: &[u32], reads: &[u32]) -> Vec<(R, bool)> {
    fn find(f: &Func, code: &[Inst], all: &mut Vec<(R, bool)>) {
        for (k, inst) in code.iter().enumerate() {
            match inst {
                Inst::If(test, yes, no) => {
                    // Nothing can come between the comparison and the copy, or it might compare something else.
                    if let (Some(Inst::Bin(op, c, a, b, _)), [Inst::Copy(best, x)], []) = (k.checked_sub(1).map(|k| &code[k]), &yes[..], &no[..]) {
                        let larger = match op {
                            Bin::Gt | Bin::Ge => Some(a),
                            Bin::Lt | Bin::Le => Some(b),
                            _ => None,
                        };
                        if c == test && f.reads[*c as usize] == 1 && a != b && !f.regs[*best as usize] && [(a, b), (b, a)].contains(&(x, best)) {
                            all.extend(larger.map(|l| (*best, l == best)));
                        }
                    }
                    find(f, yes, all);
                    find(f, no, all);
                }
                Inst::Loop(x, _) => find(f, x, all),
                _ => {}
            }
        }
    }
    let mut all = vec![];
    find(f, code, &mut all);
    let found = all.clone();
    // Nothing else may read or write it, and it goes only one way.
    all.retain(|&(r, lower)| {
        let n = found.iter().filter(|&&x| x == (r, lower)).count() as u32;
        r != i && n == writes[r as usize] && n == reads[r as usize]
    });
    all.sort_unstable();
    all.dedup();
    all
}

struct Work {
    /// The registers that the loop only adds to.
    sums: Vec<R>,
    /// Those that hold the largest number so far, or the smallest.
    extremes: Vec<(R, bool)>,
    /// Each sum increases by at most one per round, so check before writing.
    counts: bool,
    /// Pairs of lists that must be distinct at loop entry.
    apart: Vec<(R, R)>,
    /// Whether the rounds make lists, each core in its own heap.
    alone: bool,
}

/// Checks that the rounds of a loop don't depend on each other.
fn independent(f: &Func, code: &[Inst], l: &Counted, plain: &Plain, groups: &Groups, made: &HashMap<R, R>) -> Option<Work> {
    let lists = !is_plain(code, plain, true);
    if lists && !keeps_to_lists(code, plain) {
        return None;
    }
    let changed = written(code);
    let (mut writes, mut reads) = (vec![0; f.regs.len()], vec![0; f.regs.len()]);
    count(code, &mut writes, &mut reads);
    // `t = sum + x; sum = t`, and nothing else reads the sum.
    let mut sums = changed.clone();
    sums.retain(|&s| {
        let mut adds = 0;
        each(code, &mut |i| {
            if let Inst::Copy(sum, t) = i {
                let adds_to = matches!(f.defs.get(t), Some(Inst::Bin(Bin::Add | Bin::AddFast, _, a, b, _)) if (*a == s) != (*b == s));
                adds += (*sum == s && adds_to && f.reads[*t as usize] == 1) as u32;
            }
        });
        s != l.i && adds > 0 && adds == writes[s as usize] && adds == reads[s as usize]
    });
    let extremes = extremes(f, code, l.i, &writes, &reads);
    // Everything else has to be new in each round, and not needed after the loop.
    let shared = |r: R| r != l.i && !sums.contains(&r) && !extremes.iter().any(|e| e.0 == r);
    if changed.iter().any(|&r| shared(r) && f.reads[r as usize] != reads[r as usize]) {
        return None;
    }
    let changed: HashSet<R> = changed.into_iter().filter(|&r| shared(r)).collect();
    if !new_each_round(code, &changed, &mut HashSet::new()) {
        return None;
    }
    if lists {
        // The results are sums, which can start over. So nothing that a round does is seen before all of them are done.
        let all: HashSet<R> = written(code).into_iter().collect();
        let fine = (!sums.is_empty() || !extremes.is_empty()) && alone(f, code, &all);
        return fine.then_some(Work { sums, extremes, counts: false, apart: vec![], alone: true });
    }
    // Each list that changes may only be used at the place that belongs to the round.
    let mut stores = vec![];
    let mut loads = vec![];
    let mut has_calls = false;
    each(code, &mut |i| match i {
        Inst::Store(at, ..) => stores.push(*at),
        Inst::Load(_, at, _) => loads.push(*at),
        Inst::Call(..) | Inst::Given(..) => has_calls = true,
        _ => {}
    });
    // Only one increment per counter, and never inside another loop.
    // A conditional increment is fine. The caller can bound it by the
    // trip count before the first store, so no failure needs a replay.
    fn increments(f: &Func, code: &[Inst], sums: &[R], nested: bool) -> bool {
        code.iter().all(|i| match i {
            Inst::Copy(s, t) if sums.contains(s) => !nested && next(f, *s, *t),
            Inst::If(_, x, y) => increments(f, x, sums, nested) && increments(f, y, sums, nested),
            Inst::Loop(x, _) => increments(f, x, sums, true),
            _ => true,
        })
    }
    let counts = !sums.is_empty() && extremes.is_empty() && sums.iter().all(|&s| writes[s as usize] == 1) && increments(f, code, &sums, false);
    let mut apart = vec![];
    if stores.is_empty() {
        return (!sums.is_empty() || !extremes.is_empty()).then_some(Work { sums, extremes, counts, apart, alone: false });
    }
    // The same for a largest number.
    if !extremes.is_empty() {
        return None;
    }
    // An unbounded sum may have to start over, which it can't after a change.
    if !sums.is_empty() && !counts {
        return None;
    }
    let group = |list: R| {
        made.get(&list).map_or((false, groups.group[list as usize]), |&m| (true, m))
    };
    // One from before the loop could belong to another round.
    let place = |at: &R| match f.defs.get(at) {
        Some(Inst::Item(_, list, i, ..) | Inst::KnownItem(_, list, i, _)) => Some((*list, *i)),
        _ => None,
    };
    // How far from `i` an index is, if that's the same in each round.
    #[derive(PartialEq, Clone, Copy)]
    enum Base { Int(i64), Reg(R), Row(R) }
    let base = |mut r: R| {
        for _ in 0..4 {
            if r == l.i {
                return Some(Base::Int(0));
            }
            if writes[r as usize] == 0 {
                return None;
            }
            match f.defs.get(&r) {
                Some(Inst::Copy(_, a)) => r = *a,
                // Somewhere in the row that belongs to this round.
                Some(Inst::Bin(Bin::AddWrap, _, row, _, _)) if f.rows.get(row) == Some(&l.i) => return Some(Base::Row(*row)),
                Some(Inst::Bin(Bin::AddFast | Bin::Add | Bin::AddWrap, _, a, b, _)) => {
                    let other = if *a == l.i { *b } else if *b == l.i { *a } else { return None };
                    return f.int(other).map(Base::Int).or((writes[other as usize] == 0).then_some(Base::Reg(other)));
                }
                _ => return None,
            }
        }
        None
    };
    let mut bases = HashMap::new();
    for at in &stores {
        let (list, i) = place(at)?;
        // Each round has one of its own, if it is this loop that gets it. The rounds of one inside all share it.
        if f.fresh.contains(&list) && writes[list as usize] > 0 && writes[*at as usize] > 0 {
            continue;
        }
        let g = group(list);
        let b = base(i).filter(|_| writes[*at as usize] > 0)?;
        let (index, writer) = bases.entry(g).or_insert((b, Some(list)));
        if *index != b || has_calls && !g.0 && groups.inside.contains(&g.1) {
            return None;
        }
        if *writer != Some(list) {
            *writer = None;
        }
    }
    for at in &loads {
        let (list, i) = place(at)?;
        if f.fresh.contains(&list) && writes[list as usize] > 0 && writes[*at as usize] > 0 {
            continue;
        }
        let Some(&(index, writer)) = bases.get(&group(list)) else { continue };
        if writes[*at as usize] == 0 {
            return None;
        }
        if base(i) != Some(index) {
            // A saved frame and the next frame may have been the same list
            // before unique ran. Compare their actual addresses once, after
            // detaching. Both must stay fixed for the entire loop.
            let writer = writer?;
            if writer == list || writes[list as usize] != 0 || writes[writer as usize] != 0 {
                return None;
            }
            if !apart.contains(&(list, writer)) {
                if apart.len() == 8 {
                    return None;
                }
                apart.push((list, writer));
            }
        }
    }
    let mut passes = false;
    each(code, &mut |i| {
        if let Inst::Call(_, _, args, _) | Inst::Runtime(_, _, args, _) = i {
            passes |= args.iter().any(|&a| bases.contains_key(&group(a)) || f.fresh.contains(&a));
        }
    });
    (!passes).then_some(Work { sums, extremes, counts, apart, alone: false })
}
/// Whether each round writes the registers in `changed` before it reads them.
fn new_each_round(code: &[Inst], changed: &HashSet<R>, known: &mut HashSet<R>) -> bool {
    for i in code {
        let mut fine = true;
        registers(&mut shallow(i), &mut |r, w| fine &= w || !changed.contains(r) || known.contains(r));
        registers(&mut shallow(i), &mut |r, w| {
            if w {
                known.insert(*r);
            }
        });
        fine = fine
            && match i {
                Inst::If(_, x, y) => {
                    let (mut a, mut b) = (known.clone(), known.clone());
                    let fine = new_each_round(x, changed, &mut a) && new_each_round(y, changed, &mut b);
                    let leaves = |c: &[Inst]| matches!(c.last(), Some(Inst::Break | Inst::Continue | Inst::Return(_)));
                    *known = match (leaves(x), leaves(y)) {
                        (true, _) => b,
                        (_, true) => a,
                        _ => a.intersection(&b).copied().collect(),
                    };
                    fine
                }
                Inst::Loop(x, _) => new_each_round(x, changed, &mut known.clone()),
                _ => true,
            };
        if !fine {
            return false;
        }
    }
    true
}

struct Vectors {
    cell: Cell,
    ops: Vec<Packed>,
    /// Lists that still need a bounds check before the first vector.
    check: Vec<R>,
}

/// The independence check already ruled out loop-carried values and aliases
/// between rounds. Require every address here to be a consecutive, checked
/// number slot. Even when two lists coincide, lanes touch distinct items.
/// Reject calls, branches and anything that could fail before the last lane.
fn packed(f: &Func, code: &[Inst], l: &Counted, changed: &HashSet<R>) -> Option<Vectors> {
    let cell = code.iter().find_map(|i| if let Inst::Store(_, s, _) = i { Some(s.cell) } else { None })?;
    if !matches!(cell, Cell::Float | Cell::Single) {
        return None;
    }
    let single = cell == Cell::Single;
    // As in single::body, narrow an operation only with already rounded
    // inputs. A parameter with no other definition comes in rounded too.
    let rounded = |r: R| match f.defs.get(&r) {
        Some(Inst::Float(_, n)) => *n == *n as f32 as f64,
        Some(Inst::Load(_, _, Spot { cell: Cell::Single, .. }) | Inst::Un(Un::Round | Un::ToSingle, ..)) => true,
        None => f.writes[r as usize] == 1,
        _ => false,
    };
    let mut ops = vec![];
    let mut lists = HashMap::new();
    let mut values = HashMap::new();
    let mut arithmetic = false;
    let mut check = vec![];
    let input = |r, values: &mut HashMap<R, usize>, ops: &mut Vec<Packed>| {
        if let Some(&k) = values.get(&r) {
            return Some(k);
        }
        if changed.contains(&r) || single && !rounded(r) {
            return None;
        }
        let k = ops.len();
        values.insert(r, k);
        ops.push(Packed::Splat(r));
        Some(k)
    };
    let mut body = code[l.at + 2..].iter();
    while let Some(inst) = body.next() {
        let (r, op) = match *inst {
            Inst::KnownItem(at, list, i, size) | Inst::Item(at, list, i, size, _)
                if i == l.i && size == cell.size() && !changed.contains(&list) => {
                if matches!(inst, Inst::Item(..)) && !check.contains(&list) {
                    check.push(list);
                }
                lists.insert(at, list);
                continue;
            }
            Inst::Load(r, at, s) if s.cell == cell && s.from == 0 => (r, Packed::Load(*lists.get(&at)?)),
            Inst::Float(r, n) if n.is_finite() && (!single || n == n as f32 as f64) => (r, Packed::Number(n)),
            Inst::Bin(op @ (Bin::FAdd | Bin::FSub | Bin::FMul | Bin::FDiv), r, a, b, loc) => {
                let loc = if loc != 0 { loc } else { f.origins.get(r as usize).copied().unwrap_or(0) };
                let a = input(a, &mut values, &mut ops)?;
                let b = input(b, &mut values, &mut ops)?;
                let r = if single {
                    let &Inst::Un(Un::Round, out, raw) = body.next()? else { return None };
                    if raw != r {
                        return None;
                    }
                    out
                } else { r };
                arithmetic = true;
                (r, Packed::Bin(op, a, b, loc))
            }
            Inst::Store(at, s, v) if s.cell == cell && s.from == 0 => {
                let k = input(v, &mut values, &mut ops)?;
                ops.push(Packed::Store(*lists.get(&at)?, k));
                continue;
            }
            Inst::Int(..) | Inst::Bin(Bin::AddFast, ..) => continue,
            Inst::Copy(r, _) if r == l.i => continue,
            _ => return None,
        };
        values.insert(r, ops.len());
        ops.push(op);
    }
    arithmetic.then_some(Vectors { cell, ops, check })
}

/// The tests share every loop that can be shared, however short it is.
fn enough_rounds(cost: u64) -> i64 {
    if std::env::var_os("SHARE_ALL").is_some() { 0 } else { (ENOUGH / cost).max(1) as i64 }
}
/// Writes a loop as a function that does some of its rounds, and calls that. `body` is what those do, if it isn't the same code.
#[allow(clippy::too_many_arguments)]
fn chunk(f: &mut Func, original: Vec<Inst>, body: Option<Vec<Inst>>, location: Option<u32>, l: &Counted, work: &Work, id: usize, plain: &Plain, out: &mut Vec<Inst>) -> Body {
    let code = &original[..];
    let sums = &work.sums;
    let results = !sums.is_empty() || !work.extremes.is_empty();
    let end = limit(f, code, l, out);
    // The function gets the address of its arguments, and which rounds to do.
    let (args_at, from, to) = (0, 1, 2);
    let mut regs = vec![false; 3];
    let mut names: HashMap<R, R> = HashMap::new();
    let mut inner = vec![];
    let mut args = vec![];
    let mut body = body.unwrap_or_else(|| code.to_vec());
    let changed: HashSet<R> = written(&body).into_iter().collect();
    let slot = |k: usize, float: bool| Spot { list: u32::MAX - 1, from: 8 * k as u32, cell: if float { Cell::Float } else { Cell::Int } };
    if let Inst::Bin(_, _, _, b, _) = &mut body[l.at] {
        *b = R::MAX;
    }
    names.insert(R::MAX, to);
    rename(&mut body, &mut |r, _| {
        if let Some(&n) = names.get(r) {
            *r = n;
            return;
        }
        let float = f.regs[*r as usize];
        regs.push(float);
        let n = regs.len() as R - 1;
        names.insert(*r, n);
        if *r == l.i {
            inner.push(Inst::Copy(n, from));
        } else if sums.contains(r) {
            inner.push(Inst::Int(n, 0));
        } else if work.extremes.iter().any(|e| e.0 == *r) {
            args.push(*r);
            inner.push(Inst::Load(n, args_at, slot(args.len() - 1, false)));
        } else if !changed.contains(r) {
            inner.push(match f.defs.get(r) {
                Some(Inst::Int(_, x)) => Inst::Int(n, *x),
                Some(Inst::Float(_, x)) => Inst::Float(n, *x),
                Some(Inst::Table(_, i, k)) => Inst::Table(n, *i, *k),
                Some(Inst::Text(_, x)) => Inst::Text(n, x.clone()),
                Some(Inst::Desc(_, x)) => Inst::Desc(n, *x),
                _ => {
                    args.push(*r);
                    Inst::Load(n, args_at, slot(args.len() - 1, float))
                }
            });
        }
        *r = n;
    });
    // Next to each sum there is another of how large its parts are, to find overflow.
    let totals: Vec<(R, R)> = sums.iter().filter(|_| !work.counts).map(|s| {
        regs.push(true);
        let total = regs.len() as R - 1;
        inner.push(Inst::Float(total, 0.0));
        (names[s], total)
    }).collect();
    if !totals.is_empty() {
        body = measure(body, &totals, &mut regs);
    }
    let mut bounds = vec![];
    if !results && work.apart.is_empty() {
        if let Some(Vectors { cell, ops, check }) = packed(f, code, l, &changed) {
            bounds = check;
            let mut wide = Inst::Wide { i: l.i, end: R::MAX, cell, ops };
            registers(&mut wide, &mut |r, _| *r = names[r]);
            inner.push(wide);
        }
    }
    inner.push(Inst::Loop(body, None));
    if work.counts {
        for (k, s) in sums.iter().enumerate() {
            inner.push(Inst::Store(args_at, slot(args.len() + k, false), names[s]));
        }
    }
    for (k, &(sum, total)) in totals.iter().enumerate() {
        inner.push(Inst::Store(args_at, slot(args.len() + 2 * k, false), sum));
        inner.push(Inst::Store(args_at, slot(args.len() + 2 * k + 1, true), total));
    }
    // The place of the other number says which of two results counts.
    for (k, &(r, lowest)) in work.extremes.iter().enumerate() {
        regs.push(true);
        let kind = regs.len() as R - 1;
        let at = args.len() + 2 * (sums.len() + k);
        inner.extend([
            Inst::Store(args_at, slot(at, false), names[&r]),
            Inst::Float(kind, if lowest { LOWEST } else { LARGEST }),
            Inst::Store(args_at, slot(at + 1, true), kind),
        ]);
    }
    inner.push(Inst::Return(vec![]));

    let mut origins = vec![];
    if !f.origins.is_empty() {
        origins.resize(regs.len(), 0);
        for (old, new) in names {
            origins[new as usize] = f.origins.get(old as usize).copied().unwrap_or(0);
        }
    }
    let worker = Body { regs, origins, single: vec![], params: 3, returns: vec![], code: inner };
    let rounds = f.reg(false);
    let enough = f.reg(false);
    let mut many = f.reg(false);
    out.extend([
        // Counts above i64::MAX also take the serial path. The workers use signed counts.
        Inst::Bin(Bin::Distance, rounds, end, l.i, 0),
        Inst::Int(enough, enough_rounds(cost(code, plain))),
        Inst::Bin(Bin::Gt, many, rounds, enough, 0),
    ]);
    if !results && work.apart.is_empty() {
        // No replay or alias fallback. A short loop can call the very same
        // function on the current thread, including its packed arithmetic.
        let runs = f.reg(false);
        out.push(Inst::Bin(Bin::Lt, runs, l.i, end, 0));
        let call = Inst::Cores { f: id, args, from: l.i, to: end, outs: vec![], counts: false, alone: false, tree: false, parallel: Some(many) };
        let run = vec![call, Inst::Copy(l.i, end)];
        if bounds.is_empty() {
            out.push(Inst::If(runs, run, vec![]));
            return worker;
        }
        // For example, positions and velocities may have different lengths.
        // Guard both paths once. On failure leave the index untouched so the
        // original loop reports the first bad access on its original line.
        let (zero, mut fits) = (f.reg(false), f.reg(false));
        out.extend([Inst::Int(zero, 0), Inst::Bin(Bin::Ge, fits, l.i, zero, 0)]);
        for list in bounds {
            let [len, long, both] = [0; 3].map(|_| f.reg(false));
            out.extend([Inst::Len(len, list), Inst::Bin(Bin::Le, long, end, len, 0), Inst::Bin(Bin::And, both, fits, long, 0)]);
            fits = both;
        }
        out.push(Inst::If(runs, vec![Inst::If(fits, run, vec![Inst::Loop(original, location)])], vec![]));
        return worker;
    }
    let done = f.reg(false);
    out.push(Inst::Int(done, 0));
    for &(a, b) in &work.apart {
        let (apart, both) = (f.reg(false), f.reg(false));
        out.extend([Inst::Bin(Bin::Ne, apart, a, b, 0), Inst::Bin(Bin::And, both, many, apart, 0)]);
        many = both;
    }
    if work.counts {
        let (max, limit) = (f.reg(false), f.reg(false));
        // Counts above i64::MAX already fail the signed test above.
        // Subtraction must still be defined for that case.
        out.extend([Inst::Int(max, i64::MAX), Inst::Bin(Bin::SubWrap, limit, max, rounds, 0)]);
        for &s in sums {
            let (fits, both) = (f.reg(false), f.reg(false));
            out.extend([Inst::Bin(Bin::Le, fits, s, limit, 0), Inst::Bin(Bin::And, both, many, fits, 0)]);
            many = both;
        }
    }
    let mut outs = vec![];
    for _ in sums {
        outs.push(f.reg(false));
        if !work.counts {
            outs.push(f.reg(true));
        }
    }
    for _ in &work.extremes {
        outs.extend([f.reg(false), f.reg(true)]);
    }
    let mut shared = vec![Inst::Cores { f: id, args, from: l.i, to: end, outs: outs.clone(), counts: work.counts, alone: work.alone, tree: false, parallel: None }];
    // The sums only count if none of them could have overflowed on the way.
    let mut fine = f.reg(false);
    shared.push(Inst::Int(fine, 1));
    let yes = f.reg(false);
    let mut commit = vec![Inst::Copy(l.i, end), Inst::Int(yes, 1), Inst::Copy(done, yes)];
    for (&s, slots) in sums.iter().zip(outs.chunks(if work.counts { 1 } else { 2 })) {
        let new = f.reg(false);
        commit.extend([Inst::Bin(Bin::AddFast, new, s, slots[0], 0), Inst::Copy(s, new)]);
        if work.counts {
            continue;
        }
        let total = slots[1];
        let [a, b, all, most] = [0; 4].map(|_| f.reg(true));
        let (small, both) = (f.reg(false), f.reg(false));
        shared.extend([
            Inst::Un(Un::ToFloat, a, s),
            Inst::Un(Un::FAbs, b, a),
            Inst::Bin(Bin::FAdd, all, b, total, 0),
            Inst::Float(most, SAFE),
            Inst::Bin(Bin::FLt, small, all, most, 0),
            Inst::Bin(Bin::And, both, fine, small, 0),
        ]);
        fine = both;
    }
    for (&(r, _), slots) in work.extremes.iter().zip(outs[if work.counts { 1 } else { 2 } * sums.len()..].chunks(2)) {
        // A loop that has to start over gives back something very large here.
        let (zero, known, both) = (f.reg(true), f.reg(false), f.reg(false));
        shared.extend([Inst::Float(zero, 0.0), Inst::Bin(Bin::FLt, known, slots[1], zero, 0), Inst::Bin(Bin::And, both, fine, known, 0)]);
        fine = both;
        commit.push(Inst::Copy(r, slots[0]));
    }
    shared.push(Inst::If(fine, commit, vec![]));
    out.push(Inst::If(many, shared, vec![]));
    out.push(Inst::If(done, vec![], vec![Inst::Loop(original, location)]));
    worker
}
pub(super) fn rename(code: &mut [Inst], f: &mut impl FnMut(&mut R, bool)) {
    for i in code {
        registers(i, f);
        match i {
            Inst::If(_, x, y) => {
                rename(x, f);
                rename(y, f);
            }
            Inst::Loop(x, _) => rename(x, f),
            _ => {}
        }
    }
}
/// Adds the size of each number that is added to a sum, and makes those additions unchecked.
fn measure(code: Vec<Inst>, totals: &[(R, R)], regs: &mut Vec<bool>) -> Vec<Inst> {
    let mut out = Vec::with_capacity(code.len());
    for i in code {
        match i {
            Inst::Bin(Bin::Add | Bin::AddFast, r, a, b, loc) if totals.iter().any(|t| t.0 == a || t.0 == b) => {
                let &(sum, total) = totals.iter().find(|t| t.0 == a || t.0 == b).unwrap();
                let part = if a == sum { b } else { a };
                let mut new = || {
                    regs.push(true);
                    regs.len() as R - 1
                };
                let (x, y, z) = (new(), new(), new());
                out.extend([
                    Inst::Un(Un::ToFloat, x, part),
                    Inst::Un(Un::FAbs, y, x),
                    Inst::Bin(Bin::FAdd, z, total, y, 0),
                    Inst::Copy(total, z),
                    Inst::Bin(Bin::AddFast, r, a, b, loc),
                ]);
            }
            Inst::If(c, x, y) => {
                let x = measure(x, totals, regs);
                out.push(Inst::If(c, x, measure(y, totals, regs)));
            }
            Inst::Loop(x, at) => out.push(Inst::Loop(measure(x, totals, regs), at)),
            i => out.push(i),
        }
    }
    out
}

/// A single loop over a borrowed window, starting at zero. Its limit
/// must be the window length, not a computed bound.
pub(crate) fn window(b: &Body, code: &[Inst]) -> Option<(R, R, impl Fn(R) -> bool)> {
    let f = Func::new(b.regs.clone(), b.params, &b.code);
    let l = moves_early(&f, code)?;
    if l.at != 0 || !matches!(f.defs.get(&l.limit), Some(Inst::Copy(_, 4))) { return None }
    let mut zero = false;
    for inst in &b.code {
        if matches!(inst, Inst::Loop(..)) { break }
        match inst {
            Inst::Copy(r, from) if *r == l.i => zero = f.int(*from) == Some(0),
            Inst::Int(r, n) if *r == l.i => zero = *n == 0,
            _ => {}
        }
    }
    if !zero || f.writes[l.i as usize] != 2 { return None }
    // Only a field of an immutable, already checked row, with exactly
    // one definition and one consumer in the entire rule, may move.
    let movable = move |r: R| {
        f.reads[r as usize] == 1 && matches!(f.defs.get(&r), Some(Inst::Load(_, addr, _))
            if matches!(f.defs.get(addr), Some(Inst::Row(..))))
    };
    Some((l.i, l.limit, movable))
}
