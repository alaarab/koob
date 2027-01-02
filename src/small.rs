//! Small lists of plain items that never leave their function don't need the heap. They get a
//! place in the function's stack frame, and what reads or writes an item goes straight there.
//!
//! In the frame nothing counts who holds a list. `b = a` copies the items at once if one of the
//! two changes later. A change in place is right as long as no other register that is still
//! needed can have the same list, which `Alive` proves for each one. A list for which any of
//! this isn't sure stays on the heap.
//!
//! A list that grows starts in the frame too, and the runtime moves it to the heap once it is
//! full. So nothing has to know how long it gets.
use crate::check::{Cell, Program};
use crate::cores::shallow;
use crate::ir::{Body, Inst, Spot, NO_CALL, R};
use crate::opt::{each, registers, remove_unused};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The largest list in bytes, the room for one that grows, and the most for all of a function.
const LARGEST: i64 = 512;
const GROWING: i64 = 256;
const FRAME: i64 = 2048;
/// Where a list has its length, and where its items start.
const LEN: u32 = 8;

/// What only looks at its lists.
const READS: [&str; 6] = ["list_eq", "rows_eq", "hash_list", "last", "fits_extend", "fits_lists"];
/// What changes its first list and gives it back, perhaps in another place.
const CHANGES: [&str; 8] = ["unique", "push", "extend", "shorten", "remove", "cut", "append", "insert"];

/// For each function, which parameters it only reads. No other one may get a list from the frame.
pub type Reads = HashMap<usize, Vec<bool>>;

pub fn reads(b: &Body, all: &Reads) -> Vec<bool> {
    let mut only = vec![true; b.params];
    let mut own = |r: &R| if let Some(o) = only.get_mut(*r as usize) { *o = false };
    each(&b.code, &mut |i| uses(i, all, &mut |r, how| if how != Use::Read { own(r) }));
    only
}

#[derive(PartialEq, Clone, Copy)]
enum Use {
    Read,
    /// Its count goes up or down.
    Count,
    /// This gives back the list in its result, changed or not.
    Pass,
    /// It is written here.
    Write,
    Escape,
}
/// How an instruction uses each of its registers, if they hold a list.
fn uses(i: &Inst, all: &Reads, f: &mut impl FnMut(&R, Use)) {
    match i {
        Inst::Copy(r, a) => {
            f(a, Use::Pass);
            f(r, Use::Write);
        }
        Inst::Len(r, a) | Inst::Item(r, a, ..) | Inst::KnownItem(r, a, ..) => {
            f(a, Use::Read);
            f(r, Use::Write);
        }
        Inst::Runtime(out, name, args, _) => {
            for (k, a) in args.iter().enumerate() {
                f(a, match *name {
                    "retain" | "release" => Use::Count,
                    "reuse" if k == 0 => Use::Read,
                    n if READS.contains(&n) || n == "append" && k == 2 => Use::Read,
                    n if CHANGES.contains(&n) && k == 0 => Use::Pass,
                    _ => Use::Escape,
                });
            }
            out.iter().for_each(|r| f(r, Use::Write));
        }
        Inst::Call(outs, g, args, _) => {
            for (k, a) in args.iter().enumerate() {
                let only = all.get(g).is_some_and(|r| r[k]);
                f(a, if only { Use::Read } else { Use::Escape });
            }
            outs.iter().for_each(|r| f(r, Use::Write));
        }
        // The rounds read and write items, and end before the function goes on.
        Inst::Cores { args, from, to, outs, parallel, .. } => {
            args.iter().for_each(|r| f(r, Use::Read));
            [from, to].into_iter().chain(parallel).for_each(|r| f(r, Use::Escape));
            outs.iter().for_each(|r| f(r, Use::Write));
        }
        i => registers(&mut shallow(i), &mut |r, w| f(r, if w { Use::Write } else { Use::Escape })),
    }
}

/// Where a list comes from.
#[derive(Clone, Copy, PartialEq)]
enum From {
    /// A new one, with so many items.
    New(i64),
    /// A copy of the one in this register, which has so many items.
    Copy(R, i64),
}
impl From {
    fn len(self) -> i64 {
        let (From::New(len) | From::Copy(_, len)) = self;
        len
    }
}
struct Site {
    from: From,
    class: usize,
}

/// Registers that can hold the same list.
#[derive(Default)]
struct Class {
    bad: bool,
    sites: Vec<usize>,
    /// The kind of list, and the bytes of an item.
    list: Option<u32>,
    size: i64,
    /// Whether the number of items can change.
    varies: bool,
    /// Whether something reads the description or the length from memory.
    header: bool,
}
impl Class {
    /// How many items its place is for, if it starts with so many.
    fn room(&self, len: i64) -> i64 {
        if self.varies { len.max((GROWING / self.size).max(4)) } else { len }
    }
}

fn find(g: &mut [R], mut r: R) -> R {
    while g[r as usize] != r {
        g[r as usize] = g[g[r as usize] as usize];
        r = g[r as usize];
    }
    r
}

/// Calls `f` with each instruction and its number. The rewriting counts in the same order.
fn numbered<'c>(code: &'c [Inst], n: &mut usize, f: &mut impl FnMut(usize, &'c Inst)) {
    for i in code {
        f(*n, i);
        *n += 1;
        match i {
            Inst::If(_, x, y) => {
                numbered(x, n, f);
                numbered(y, n, f);
            }
            Inst::Loop(x, _) => numbered(x, n, f),
            _ => {}
        }
    }
}

/// `retain(a); b = a` makes `b` another owner. Finds the number of each such copy, and that of its `retain`.
fn owners(code: &[Inst], n: &mut usize, out: &mut HashMap<usize, usize>) {
    let mut held: Vec<(R, usize)> = vec![];
    for i in code {
        let at = *n;
        *n += 1;
        match i {
            Inst::Runtime(None, "retain", args, _) => held.push((args[0], at)),
            Inst::Copy(r, a) => {
                if let Some(k) = held.iter().position(|h| h.0 == *a) {
                    out.insert(at, held.remove(k).1);
                }
                held.retain(|h| h.0 != *r);
            }
            Inst::If(_, x, y) => {
                held.clear();
                owners(x, n, out);
                owners(y, n, out);
            }
            Inst::Loop(x, _) => {
                held.clear();
                owners(x, n, out);
            }
            i => registers(&mut shallow(i), &mut |r, w| if w { held.retain(|h| h.0 != *r) }),
        }
    }
}

pub fn body(p: &Program, b: &mut Body, all: &Reads) {
    let mut any = false;
    each(&b.code, &mut |i| any |= matches!(i, Inst::Runtime(_, "list" | "reuse", ..)));
    if !any {
        return;
    }
    filters(&mut b.code);
    if let Some(plan) = plan(p, b, all) {
        let mut code = Vec::with_capacity(b.code.len() + plan.start.len());
        code.extend(plan.start.iter().cloned());
        let old = std::mem::take(&mut b.code);
        rewrite(old, &plan, &mut b.regs, &mut 0, &mut code);
        b.code = code;
        b.new_origins();
        remove_unused(b);
    }
}

/// In `row.xs = row.xs.filter(...)`, the store through the very same address means the row
/// is already writable. Nothing between the load and the store may see the old items except
/// the filter itself. As it goes forward, it only writes at or behind the item just read.
/// `reuse` still allocates if another owner holds the list or its items contain references.
fn filters(code: &mut [Inst]) {
    for k in 0..code.len() {
        match &mut code[k] {
            Inst::If(_, x, y) => {
                filters(x);
                filters(y);
            }
            Inst::Loop(x, _) => filters(x),
            Inst::Runtime(_, "cut", ..) if k >= 8 => {
                use Inst::*;
                let [Load(xs, row, field), Len(n, a), Desc(d, _), Runtime(Some(out), name @ "list", args, _),
                    Int(_, 1), Copy(i, _), Copy(_, _), Loop(body, _), Runtime(Some(result), _, cut, _),
                    Runtime(None, "release", old, _), Store(to, slot, value), ..] = &mut code[k - 8..] else { continue };
                if row != to || field != slot || result != value || xs != a || old[0] != *xs || args != &[*d, *n] || cut[0] != *out {
                    continue;
                }
                // A predicate that looks up even one other item could read an overwritten value.
                let [Bin(_, _, _, _, _), If(_, yes, no), KnownItem(item, list, index, _), rest @ ..] = body.as_slice() else { continue };
                if list == xs && index == i && yes.is_empty() && matches!(no.as_slice(), [Break]) && rest.iter().all(|op| match op {
                    Load(_, at, _) => at == item,
                    KnownItem(_, list, ..) => list == out,
                    Int(..) | Float(..) | Bin(..) | Un(..) | Copy(..) | Store(..) => true,
                    _ => false,
                }) {
                    *name = "reuse";
                    *args = vec![*xs, *d];
                }
            }
            _ => {}
        }
    }
}

struct Plan {
    /// What comes first in the function: the places.
    start: Vec<Inst>,
    /// For each register, what it is now: a list with a place of its own and so many items,
    /// a list in one of several places, or one that can also be on the heap.
    now: Vec<Option<Now>>,
    /// The instructions that make a list, with its place.
    sites: HashMap<usize, (R, From, u32)>,
    /// A copy of the items takes no count of the list that they come from.
    gone: HashSet<usize>,
    ints: HashMap<R, i64>,
}
#[derive(Clone, Copy)]
enum Now {
    One(R, i64),
    Some,
    Varies,
}

fn plan(p: &Program, b: &mut Body, all: &Reads) -> Option<Plan> {
    let known = Known::new(p, b);
    let mut lists = Lists::new(b);
    lists.follow(b, all, &known);
    lists.measure_copies(&known);
    lists.fit(p);
    if lists.classes.iter().all(|c| c.bad) {
        return None;
    }
    lists.stay_apart(b);
    lists.divide_frame();
    if lists.classes.iter().all(|c| c.bad) {
        return None;
    }
    Some(lists.places(b, known.ints))
}

/// What registers hold that only one instruction writes.
struct Known {
    ints: HashMap<R, i64>,
    descs: HashMap<R, u32>,
    /// The kind of a constant list, and how many items it has.
    tables: HashMap<R, (u32, i64)>,
}
impl Known {
    fn new(p: &Program, b: &Body) -> Known {
        let mut writes = vec![0u32; b.regs.len()];
        writes[..b.params].fill(1);
        each(&b.code, &mut |i| registers(&mut shallow(i), &mut |r, w| writes[*r as usize] += w as u32));
        let once = |r: &R| writes[*r as usize] == 1;
        let mut known = Known { ints: HashMap::new(), descs: HashMap::new(), tables: HashMap::new() };
        each(&b.code, &mut |i| match i {
            Inst::Int(r, k) if once(r) => drop(known.ints.insert(*r, *k)),
            Inst::Desc(r, l) if once(r) => drop(known.descs.insert(*r, *l)),
            Inst::Table(r, i, k) if once(r) && p.tables.ready => {
                let o = &p.tables.objects[p.tables.values[*i][*k] as usize];
                if let Some(l) = o.list {
                    known.tables.insert(*r, (l, o.len as i64));
                }
            }
            _ => {}
        });
        known
    }
}

/// Which registers can hold the same list, if a copy at one of the numbers in `apart` makes another one.
fn group(b: &Body, apart: impl Fn(usize, R) -> bool) -> Vec<R> {
    let mut g: Vec<R> = (0..b.regs.len() as R).collect();
    numbered(&b.code, &mut 0, &mut |at, i| {
        let (a, b) = match i {
            Inst::Copy(r, a) if !apart(at, *a) => (*r, *a),
            Inst::Runtime(Some(r), name, args, _) if CHANGES.contains(name) => (*r, args[0]),
            _ => return,
        };
        let (a, b) = (find(&mut g, a), find(&mut g, b));
        g[a as usize] = b;
    });
    (0..b.regs.len() as R).map(|r| find(&mut g, r)).collect()
}

/// `b = a` where `b` gets items of its own, since one of the two changes.
#[derive(Clone, Copy)]
struct Copied {
    to: R,
    from: R,
    /// The number of the `retain` that isn't needed then.
    retain: usize,
}
/// The lists of a function. Each step after `new` finds out more about them, and marks those that can't be in the frame.
struct Lists {
    classes: Vec<Class>,
    /// The class of each register, or `usize::MAX`.
    class: Vec<usize>,
    /// The instructions that make a list, and those that copy the items of one.
    sites: HashMap<usize, Site>,
    copies: BTreeMap<usize, Copied>,
    /// The classes that an item's address in this register can belong to.
    inside: Vec<Vec<usize>>,
}
impl Lists {
    /// Follows every copy, to see which registers share a list and which of those lists change. In
    /// those, a copy that takes a count copies the items instead, so what it writes is another list.
    fn new(b: &Body) -> Lists {
        let n = b.regs.len();
        let mut retains = HashMap::new();
        owners(&b.code, &mut 0, &mut retains);
        let joined = group(b, |_, _| false);
        let mut changes = vec![false; n];
        each(&b.code, &mut |i| if let Inst::Runtime(_, name, args, _) = i {
            if CHANGES.contains(name) {
                changes[joined[args[0] as usize] as usize] = true;
            }
        });
        let groups = group(b, |at, a| retains.contains_key(&at) && changes[joined[a as usize] as usize]);

        let mut names: HashMap<R, usize> = HashMap::new();
        let mut copies = BTreeMap::new();
        numbered(&b.code, &mut 0, &mut |at, i| {
            let made = match i {
                Inst::Runtime(Some(r), "list" | "reuse", ..) => *r,
                Inst::Copy(r, a) if changes[joined[*a as usize] as usize] => {
                    let Some(&retain) = retains.get(&at) else { return };
                    copies.insert(at, Copied { to: *r, from: *a, retain });
                    *r
                }
                _ => return,
            };
            let next = names.len();
            names.entry(groups[made as usize]).or_insert(next);
        });
        let mut classes: Vec<Class> = names.iter().map(|_| Class::default()).collect();
        let class: Vec<usize> = groups.iter().map(|g| names.get(g).copied().unwrap_or(usize::MAX)).collect();
        class[..b.params].iter().filter(|&&c| c != usize::MAX).for_each(|&c| classes[c].bad = true);
        Lists { classes, class, sites: HashMap::new(), copies, inside: vec![vec![]; n] }
    }
    fn of(&self, r: &R) -> Option<usize> {
        Some(self.class[*r as usize]).filter(|&c| c != usize::MAX)
    }

    /// What makes each list, and what else happens to it. An address of an item belongs to it.
    fn follow(&mut self, b: &Body, all: &Reads, known: &Known) {
        numbered(&b.code, &mut 0, &mut |at, i| {
            uses(i, all, &mut |r, how| if let Some(c) = self.of(r) {
                self.classes[c].bad |= how == Use::Escape;
            });
            match i {
                Inst::Copy(r, a) => if let Some(c) = self.of(r).filter(|_| !self.copies.contains_key(&at)) {
                    self.classes[c].bad |= self.of(a) != Some(c);
                },
                Inst::Item(r, a, ..) | Inst::KnownItem(r, a, ..) => {
                    if let Some(c) = self.of(a) {
                        self.inside[*r as usize].push(c);
                    }
                    if let Some(c) = self.of(r) {
                        self.classes[c].bad = true;
                    }
                }
                Inst::Runtime(out, name, args, _) => self.follow_runtime(at, *out, name, args, known),
                Inst::Call(outs, _, args, _) | Inst::Cores { args, outs, .. } => {
                    args.iter().filter_map(|r| self.of(r)).collect::<Vec<_>>().into_iter().for_each(|c| self.classes[c].header = true);
                    outs.iter().filter_map(|r| self.of(r)).collect::<Vec<_>>().into_iter().for_each(|c| self.classes[c].bad = true);
                }
                i => registers(&mut shallow(i), &mut |r, w| if let (true, Some(c)) = (w, self.of(r)) { self.classes[c].bad = true }),
            }
        });
        // An address may only be used to load or store right there.
        each(&b.code, &mut |i| {
            let mut other = |r: &R| self.inside[*r as usize].iter().for_each(|&c| self.classes[c].bad = true);
            match i {
                Inst::Load(r, ..) => other(r),
                Inst::Store(_, _, r) => other(r),
                Inst::Item(_, l, i, ..) | Inst::KnownItem(_, l, i, _) => [l, i].into_iter().for_each(other),
                i => registers(&mut shallow(i), &mut |r, _| other(r)),
            }
        });
    }
    fn follow_runtime(&mut self, at: usize, out: Option<R>, name: &str, args: &[R], known: &Known) {
        if let Some(c) = out.and_then(|r| self.of(&r)) {
            let made = match name {
                "list" => Some((args[0], known.ints.get(&args[1]).copied())),
                "reuse" => Some((args[1], known.tables.get(&args[0]).map(|t| t.1))),
                _ => None,
            };
            if let Some((d, len)) = made {
                if let (Some(&kind), Some(len)) = (known.descs.get(&d), len) {
                    self.made(at, c, kind, From::New(len));
                } else {
                    self.classes[c].bad = true;
                }
            } else {
                self.classes[c].bad |= !CHANGES.contains(&name);
            }
        }
        for (k, a) in args.iter().enumerate() {
            if let Some(c) = self.of(a) {
                self.classes[c].varies |= k == 0 && CHANGES.contains(&name) && name != "unique";
                self.classes[c].header |= !matches!(name, "unique" | "retain" | "release" | "reuse");
            }
        }
    }
    /// All lists of a class have to be of one kind.
    fn made(&mut self, at: usize, class: usize, kind: u32, from: From) {
        let c = &mut self.classes[class];
        c.bad |= c.list.is_some_and(|l| l != kind);
        c.list = Some(kind);
        self.sites.insert(at, Site { from, class });
    }

    /// How long a copy is. What it copies has to be a constant, or always made anew with the same number of items.
    fn measure_copies(&mut self, known: &Known) {
        let found: Vec<_> = self.copies.iter().map(|(&at, x)| (at, *x, known.tables.get(&x.from).copied().or_else(|| self.always_as_long(x.from)))).collect();
        for (at, x, found) in found {
            let c = self.class[x.to as usize];
            match found {
                Some((kind, len)) => self.made(at, c, kind, From::Copy(x.from, len)),
                None => self.classes[c].bad = true,
            }
        }
    }
    fn always_as_long(&self, r: R) -> Option<(u32, i64)> {
        let k = self.of(&r)?;
        let c = &self.classes[k];
        if c.bad || c.varies || self.copies.values().any(|x| self.class[x.to as usize] == k) {
            return None;
        }
        let mut lens = self.sites.values().filter(|s| s.class == k).map(|s| s.from.len());
        let first = lens.next()?;
        lens.all(|n| n == first).then_some((c.list?, first))
    }

    /// Only plain items, and not too many of them.
    fn fit(&mut self, p: &Program) {
        let mut order: Vec<usize> = self.sites.keys().copied().collect();
        order.sort_unstable();
        for at in order {
            self.classes[self.sites[&at].class].sites.push(at);
        }
        for c in &mut self.classes {
            let Some(l) = c.list.filter(|_| !c.bad) else {
                c.bad = true;
                continue;
            };
            c.size = p.layout(l).size as i64;
            c.bad = c.size == 0 || p.types.slots(p.types.item(l)).iter().any(|s| s.is_ref()) || c.sites.iter().any(|at| {
                let len = self.sites[at].from.len();
                !(0..=LARGEST).contains(&len) || len == 0 && !c.varies || c.room(len) * c.size > LARGEST
            });
        }
    }

    /// Nothing else may still need a list where it changes, or where its place is used again.
    fn stay_apart(&mut self, b: &Body) {
        let bad = self.classes.iter().map(|c| c.bad).collect();
        let varies = self.classes.iter().map(|c| c.varies).collect();
        let mut alive = Alive { class: &self.class, inside: &self.inside, sites: &self.sites, bad, varies, words: b.regs.len().div_ceil(64), check: false, known: HashMap::new() };
        let end = alive.none();
        alive.check = true;
        alive.block(&b.code, 0, end.clone(), &end, &end);
        let bad = alive.bad;
        self.classes.iter_mut().zip(bad).for_each(|(c, bad)| c.bad = bad);
    }

    /// The frame has room for so many. Then a list and its copy are either both in the frame or both on the heap. Only there
    /// `Alive` knows that the first one can change while a register still stands for the copy. A constant never changes.
    fn divide_frame(&mut self) {
        let mut left = FRAME;
        for c in self.classes.iter_mut().filter(|c| !c.bad) {
            let need: i64 = c.sites.iter().map(|at| c.room(self.sites[at].from.len()) * c.size + 48).sum();
            if need > left { c.bad = true } else { left -= need }
        }
        let mut again = true;
        while std::mem::take(&mut again) {
            for x in self.copies.values() {
                let (to, from) = (self.class[x.to as usize], self.class[x.from as usize]);
                if from != usize::MAX && self.classes[to].bad != self.classes[from].bad {
                    (self.classes[to].bad, self.classes[from].bad) = (true, true);
                    again = true;
                }
            }
        }
    }

    /// Gives each list that is left its place.
    fn places(&self, b: &mut Body, ints: HashMap<R, i64>) -> Plan {
        let mut plan = Plan { start: vec![], now: vec![None; self.class.len()], sites: HashMap::new(), gone: HashSet::new(), ints };
        for (k, c) in self.classes.iter().enumerate().filter(|(_, c)| !c.bad) {
            let single = c.sites.len() == 1 && !c.varies;
            let mut now = if c.varies { Now::Varies } else { Now::Some };
            for at in &c.sites {
                let from = self.sites[at].from;
                b.regs.push(false);
                let r = b.regs.len() as R - 1;
                plan.start.push(Inst::Stack { r, list: c.list.unwrap(), room: c.room(from.len()), size: c.size, header: c.header || !single, varies: c.varies });
                if let From::Copy(..) = from {
                    plan.gone.insert(self.copies[at].retain);
                }
                plan.sites.insert(*at, (r, from, c.size as u32));
                if single {
                    now = Now::One(r, from.len());
                }
            }
            plan.now.iter_mut().zip(&self.class).filter(|(_, x)| **x == k).for_each(|(n, _)| *n = Some(now));
        }
        plan
    }
}

// ---- What is still needed ----

/// Goes backwards through the code with the registers that something later reads.
/// `release` is noted apart from those, in a second half. A list in the frame has nothing to give back, but one that can
/// move to the heap may only do so while nobody else holds it, since it starts there with a count of one.
struct Alive<'x> {
    class: &'x [usize],
    /// The classes that an item's address can belong to.
    inside: &'x [Vec<usize>],
    sites: &'x HashMap<usize, Site>,
    bad: Vec<bool>,
    varies: Vec<bool>,
    words: usize,
    /// Off while the end of a loop isn't known yet.
    check: bool,
    /// What each loop needed after it, and then before it. A round of the loop around it only ever adds to the first one,
    /// so the second one goes on from there. Without this, each loop inside of another one would double the work.
    known: HashMap<usize, (Set, Set)>,
}
type Set = Vec<u64>;

impl Alive<'_> {
    fn none(&self) -> Set {
        vec![0; 2 * self.words]
    }
    /// The list in `r` is new or changes here, so nothing else may still need what was there.
    fn alone(&mut self, r: R, after: &Set, moves: bool) {
        let c = self.class[r as usize];
        if !self.check || c == usize::MAX || self.bad[c] {
            return;
        }
        for k in 0..self.words {
            let mut word = after[k] | if moves && self.varies[c] { after[self.words + k] } else { 0 };
            while word != 0 {
                let x = k * 64 + word.trailing_zeros() as usize;
                word &= word - 1;
                if x != r as usize && (self.class[x] == c || self.inside[x].contains(&c)) {
                    self.bad[c] = true;
                    return;
                }
            }
        }
    }
    /// `at` is the number of the first instruction. Returns what is needed before it.
    fn block(&mut self, code: &[Inst], at: usize, mut now: Set, stop: &Set, again: &Set) -> Set {
        let mut numbers = Vec::with_capacity(code.len());
        let mut next = at;
        for i in code {
            numbers.push(next);
            numbered(std::slice::from_ref(i), &mut next, &mut |_, _| {});
        }
        for (i, &at) in code.iter().zip(&numbers).rev() {
            match i {
                Inst::Break => now.clone_from(stop),
                Inst::Continue => now.clone_from(again),
                Inst::Return(_) => now.fill(0),
                Inst::If(_, x, y) => {
                    let mut skip = at + 1;
                    numbered(x, &mut skip, &mut |_, _| {});
                    let other = self.block(y, skip, now.clone(), stop, again);
                    now = self.block(x, at + 1, now, stop, again);
                    now.iter_mut().zip(other).for_each(|(a, b)| *a |= b);
                }
                Inst::Loop(x, _) => {
                    let check = std::mem::replace(&mut self.check, false);
                    // Only what a round needs from the one before can still be missing.
                    let (after, mut start) = self.known.remove(&at).unwrap_or_else(|| (vec![], self.none()));
                    while after != now {
                        let first = self.block(x, at + 1, start.clone(), &now, &start);
                        if first == start {
                            break;
                        }
                        start = first;
                    }
                    self.known.insert(at, (now.clone(), start.clone()));
                    self.check = check;
                    if check {
                        self.block(x, at + 1, start.clone(), &now, &start);
                    }
                    now = start;
                }
                Inst::Copy(r, _) if self.sites.contains_key(&at) => self.alone(*r, &now, false),
                Inst::Runtime(Some(r), _, ..) if self.sites.contains_key(&at) => self.alone(*r, &now, false),
                Inst::Runtime(Some(r), name, ..) if CHANGES.contains(name) => self.alone(*r, &now, *name != "unique"),
                _ => {}
            }
            if let Inst::Runtime(None, name @ ("retain" | "release"), args, _) = i {
                if *name == "release" {
                    now[self.words + args[0] as usize / 64] |= 1 << (args[0] % 64);
                }
                continue;
            }
            let mut i = shallow(i);
            registers(&mut i, &mut |r, w| if w {
                now[*r as usize / 64] &= !(1 << (*r % 64));
                now[self.words + *r as usize / 64] &= !(1 << (*r % 64));
            });
            registers(&mut i, &mut |r, w| if !w { now[*r as usize / 64] |= 1 << (*r % 64) });
        }
        now
    }
}

// ---- Rewriting ----

fn rewrite(code: Vec<Inst>, plan: &Plan, regs: &mut Vec<bool>, n: &mut usize, out: &mut Vec<Inst>) {
    for mut i in code {
        let at = *n;
        *n += 1;
        if plan.gone.contains(&at) {
            continue;
        }
        let now = |r: &R| plan.now.get(*r as usize).copied().flatten();
        if let Some(&(place, from, size)) = plan.sites.get(&at) {
            let mut to = 0;
            registers(&mut i, &mut |r, w| if w { to = *r });
            let len = match from {
                From::New(len) => len,
                From::Copy(a, len) => {
                    let words = regs.len() as R;
                    regs.push(false);
                    let a = if let Some(Now::One(a, _)) = now(&a) { a } else { a };
                    out.push(Inst::Int(words, (len * size as i64 + 7) / 8));
                    out.push(Inst::Runtime(None, "copy_words", vec![place, a, words], NO_CALL));
                    len
                }
            };
            match now(&to) {
                Some(Now::One(..)) => {}
                Some(Now::Varies) => {
                    let k = regs.len() as R;
                    regs.push(false);
                    out.push(Inst::Int(k, len));
                    out.push(Inst::Store(place, Spot { list: u32::MAX, from: LEN, cell: Cell::Int }, k));
                    out.push(Inst::Copy(to, place));
                }
                _ => out.push(Inst::Copy(to, place)),
            }
            continue;
        }
        match i {
            Inst::If(c, x, y) => {
                let (mut a, mut b) = (Vec::with_capacity(x.len()), Vec::with_capacity(y.len()));
                rewrite(x, plan, regs, n, &mut a);
                rewrite(y, plan, regs, n, &mut b);
                out.push(Inst::If(c, a, b));
                continue;
            }
            Inst::Loop(x, line) => {
                let mut a = Vec::with_capacity(x.len());
                rewrite(x, plan, regs, n, &mut a);
                out.push(Inst::Loop(a, line));
                continue;
            }
            // One that can be on the heap is counted there, and not in the frame.
            Inst::Runtime(None, name @ ("retain" | "release"), ref args, _) if now(&args[0]).is_some() => {
                if let Some(Now::Varies) = now(&args[0]) {
                    out.push(Inst::Runtime(None, if name == "retain" { "keep" } else { "leave" }, args.clone(), NO_CALL));
                }
                continue;
            }
            // The heap can't take over a place in the frame, so the new list gets memory of its own.
            Inst::Runtime(Some(r), "reuse", ref args, site) if now(&args[0]).is_some() => {
                let len = regs.len() as R;
                regs.push(false);
                out.push(match now(&args[0]) {
                    Some(Now::One(_, n)) => Inst::Int(len, n),
                    _ => Inst::Len(len, args[0]),
                });
                i = Inst::Runtime(Some(r), "list", vec![args[1], len], site);
            }
            Inst::Runtime(Some(r), "unique", ref args, _) if now(&args[0]).is_some() => i = Inst::Copy(r, args[0]),
            Inst::Len(r, ref a) => if let Some(Now::One(_, len)) = now(a) { i = Inst::Int(r, len) },
            Inst::Item(r, a, index, size, _) => if let (Some(Now::One(_, len)), Some(k)) = (now(&a), plan.ints.get(&index)) {
                if (0..len).contains(k) {
                    i = Inst::KnownItem(r, a, index, size);
                }
            },
            _ => {}
        }
        registers(&mut i, &mut |r, _| if let Some(Now::One(place, _)) = now(r) { *r = place });
        if !matches!(i, Inst::Copy(a, b) if a == b) {
            out.push(i);
        }
    }
}

/// Which functions could be running more than once at the same time. Their lists stay on the
/// heap, so that a recursion still gets as deep before the stack is full.
pub fn recursive(calls: &HashMap<usize, HashSet<usize>>) -> HashSet<usize> {
    let mut left: HashSet<usize> = calls.keys().copied().collect();
    loop {
        // One that calls nothing that is left can't be in a circle, and neither can one that nothing left calls.
        let called: HashSet<usize> = left.iter().flat_map(|f| &calls[f]).copied().collect();
        let next: HashSet<usize> = left.iter().copied().filter(|f| called.contains(f) && calls[f].iter().any(|g| left.contains(g))).collect();
        if next.len() == left.len() {
            return next;
        }
        left = next;
    }
}
