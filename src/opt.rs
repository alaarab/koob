//! Makes a program faster before either backend sees it, so tests, `run`, executables and
//! games in the browser all gain. It never changes what a program does, and that includes
//! where and why it fails.
//!
//! Small functions are first copied into their callers. Then one walk over each function
//! gives every value a number, such that two registers with the same number hold the same
//! value. That finds work that was already done. The walk also knows the range of each Int,
//! and which lists nothing else holds, which makes many checks unnecessary.
use crate::check::{Cell, Program};
use crate::{cores, single, small};
use crate::ir::{Bin, Body, Inst, Locs, Site, Spot, Un, NO_CALL, R};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;

#[path = "field_ranges.rs"]
mod fields;
#[path = "halves.rs"]
mod halves;
#[path = "neighbors.rs"]
mod neighbors;
#[path = "short.rs"]
mod short;
#[path = "words.rs"]
mod words;

/// The number of a value.
type V = u32;
type Range = (i64, i64);
const ANY: Range = (i64::MIN, i64::MAX);
/// No list or text is longer than this.
const LONGEST: i64 = 1 << 48;
/// Any length.
const LENGTH: Range = (0, LONGEST);

/// The runtime's number for overflow and division by zero.
const ARITHMETIC: i64 = 2;

/// How many instructions a function may have to be copied into its callers.
const SMALL: usize = 60;
/// Functions of the library for what hardly ever happens. A copy of them would only make
/// their callers too large to be copied themselves.
const RARE: [&str; 1] = ["Math.scaled"];
/// How many instructions or registers a function may grow to by that.
const LARGE: usize = 6000;

/// Runtime functions whose result depends on nothing but their arguments.
pub const SAME_AGAIN: [&str; 20] = [
    "sin", "cos", "atan2", "exp", "ln", "pow", "noise", "to_int", "text_eq", "text_cmp", "is_int", "parse_int_or", "is_float", "hash_int",
    "hash_float", "hash_text", "empty_list", "find_int", "find_text", "slice_eq",
];
/// The ones that can copy the items of a list, so that two lists hold what is in them. The list's
/// description is their second argument.
const COPIES: [&str; 7] = ["unique", "push", "insert", "reverse", "append", "extend", "slice_list"];
/// The ones that can go if nothing needs their result, besides those.
const NO_EFFECT: [&str; 4] = ["list_eq", "rows_eq", "hash_list", "last"];

/// Optimizes all of a program's functions, and leaves out the ones that no code calls any
/// more. `needed` says which have to stay.
pub fn program(p: &Program, locs: &mut Locs, funcs: &[usize], bodies: Vec<Body>, tests: &mut [Body], needed: impl Fn(usize) -> bool, share: bool) -> (Vec<Body>, Vec<usize>) {
    let (mut bodies, funcs) = all(p, locs, funcs, bodies, tests, needed, share, None, |_, _| false, share);
    // Only native executables get a second version of a relative window.
    // Live code expands short loops directly while emitting instructions.
    if share && std::env::var_os("SKIP_OPTIMIZER").is_none() {
        bodies.iter_mut().for_each(neighbors::relative);
        bodies.iter_mut().for_each(halves::constants);
        let all: usize = bodies.iter().map(|b| size(&b.code)).sum();
        let mut left = (10 * SMALL).max(all / 8);
        bodies.iter_mut().for_each(|b| short::lists(b, &mut left));
    }
    (bodies, funcs)
}

pub fn with_memo(
    p: &Program, locs: &mut Locs, funcs: &[usize], bodies: Vec<Body>, tests: &mut [Body],
    needed: impl Fn(usize) -> bool, share: bool, memo: Option<&HashSet<usize>>, separate: impl Fn(usize, &Body) -> bool,
) -> (Vec<Body>, Vec<usize>) {
    all(p, locs, funcs, bodies, tests, needed, share, memo, separate, false)
}

/// With `deep`, the whole program is known and may take longer to build.
#[allow(clippy::too_many_arguments)]
fn all(
    p: &Program, locs: &mut Locs, funcs: &[usize], bodies: Vec<Body>, tests: &mut [Body],
    needed: impl Fn(usize) -> bool, share: bool, memo: Option<&HashSet<usize>>, separate: impl Fn(usize, &Body) -> bool, deep: bool,
) -> (Vec<Body>, Vec<usize>) {
    // The tests compare each random program with what it does without this.
    if std::env::var_os("SKIP_OPTIMIZER").is_some() {
        return (bodies, funcs.to_vec());
    }
    let mut small = vec![false; bodies.len()];
    let at: HashMap<usize, usize> = funcs.iter().enumerate().map(|(k, &i)| (i, k)).collect();
    let mut bodies: Vec<Option<Body>> = bodies.into_iter().map(Some).collect();
    let mut done: Vec<Option<Body>> = bodies.iter().map(|_| None).collect();
    let mut in_order = vec![];
    let (mut known, mut found) = (Known::default(), Map::default());
    let firsts = firsts(p, funcs, &at, &bodies);
    // What a function calls comes before it, except in a circle.
    for start in 0..bodies.len() {
        let mut todo = vec![(start, false)];
        while let Some((k, ready)) = todo.pop() {
            if ready {
                let mut b = bodies[k].take().unwrap();
                // A long sequence of independent calls would put many rules into
                // one large entry point. Changing any one would compile them all again.
                // Keep inlining in loops and in scripts, where each call costs a step.
                if !(share && needed(funcs[k]) && many_calls(&b.code)) {
                    inline(&mut b, locs, &|f| at.get(&f).filter(|&&k| small[k]).and_then(|&k| done[k].as_ref()));
                }
                let mut f = body_with(p, &mut b, deep.then_some(&known), &[]);
                if let Some(r) = f.returned.take().filter(|r| r.iter().all(|r| r.0 <= r.1)) {
                    known.returns.insert(funcs[k], r);
                }
                found.insert(k, f);
                // A call passing and returning a whole record can cost more
                // than the handler. Only standalone programs get the extra
                // allowance. In an embedded script every remaining call
                // consumes a step, so both backends keep the usual limit.
                let slots = if share && b.returns.len() > 2 { b.params + b.returns.len() } else { 0 };
                small[k] = !(b.rule() && separate(funcs[k], &b)) && !RARE.contains(&&*p.names.get(p.funcs[funcs[k]].1.name))
                    && size(&b.code) <= SMALL + slots.min(SMALL / 2);
                done[k] = Some(b);
                in_order.push(k);
            } else if bodies[k].is_some() && !todo.contains(&(k, true)) {
                // A circle always starts at the same function, whoever calls it first. Which calls stay counts as steps.
                if let Some(&first) = firsts.get(&k).filter(|&&f| f != k && bodies[f].is_some() && !todo.contains(&(f, true))) {
                    todo.extend([(k, false), (first, false)]);
                    continue;
                }
                todo.push((k, true));
                calls(&bodies[k].as_ref().unwrap().code, &mut |f| todo.extend(at.get(&f).map(|&k| (k, false))));
            }
        }
    }
    let mut keep = HashSet::new();
    let mut todo: Vec<usize> = funcs.iter().copied().filter(|&i| needed(i)).collect();
    for t in tests.iter_mut() {
        inline(t, locs, &|f| at.get(&f).filter(|&&k| small[k]).and_then(|&k| done[k].as_ref()));
        body(p, t);
        calls(&t.code, &mut |f| todo.push(f));
    }
    while let Some(f) = todo.pop() {
        if keep.insert(f) {
            calls(&done[at[&f]].as_ref().unwrap().code, &mut |f| todo.push(f));
        }
    }
    // Loops change last, because the walk above doesn't know the instructions this adds.
    let order: Vec<usize> = in_order.iter().copied().filter(|&k| keep.contains(&funcs[k])).collect();
    if deep && tests.is_empty() {
        from_callers(p, funcs, &order, &mut done, &needed, &known, found);
    }
    let plain = if share { cores::plain(order.iter().map(|&k| (funcs[k], done[k].as_ref().unwrap()))) } else { Default::default() };
    let first = p.funcs.len();
    let mut chunks = vec![];
    // How much code all copies of recursions may add. Clang makes more of each one, so a program with many would
    // take long to build. The functions always come in the same order here, so the same ones get their share.
    let all: usize = order.iter().map(|&k| size(&done[k].as_ref().unwrap().code)).sum();
    let mut left = SMALL.max(all / 8);
    let mut trees = HashMap::new();
    if share {
        for &k in &order {
            let b = done[k].as_ref().unwrap();
            // Rounded numbers need more than the slots of a call.
            if !(p.single && b.regs.contains(&true)) {
                trees.extend(cores::tree::find(funcs[k], b, &plain).map(|t| (funcs[k], t)));
            }
        }
    }
    for &k in &order {
        let b = done[k].as_mut().unwrap();
        if !trees.is_empty() {
            cores::tree::calls(b, funcs[k], &mut trees, first, &mut chunks);
        }
        if share {
            inline_self(b, funcs[k], locs, &mut left);
        }
        skip_misses(&mut b.code);
        cores::body(b, &plain, share.then_some(first), &mut chunks);
    }
    for t in tests.iter_mut() {
        skip_misses(&mut t.code);
        cores::body(t, &plain, share.then_some(first), &mut chunks);
    }
    let own = |name: &str| funcs.iter().position(|&f| p.funcs[f].0 == 0 && p.names.plain(p.funcs[f].1.name) == name);
    if let (Some(list), Some(word), Some(end)) = (own("words"), own("Text.word"), own("Text.word_end")) {
        let (word, end) = (done[word].clone().unwrap(), done[end].clone().unwrap());
        let w = words::Words { list: funcs[list], word: &word, end: &end };
        order.iter().for_each(|&k| words::body(done[k].as_mut().unwrap(), &w));
        tests.iter_mut().for_each(|t| words::body(t, &w));
    }
    let mut called = HashMap::new();
    for &k in &order {
        let mut all = HashSet::new();
        calls(&done[k].as_ref().unwrap().code, &mut |f| { all.insert(f); });
        called.insert(funcs[k], all);
    }
    let (again, mut reads) = (small::recursive(&called), small::Reads::new());
    for &k in &order {
        let b = done[k].as_mut().unwrap();
        let own = small::reads(b, &reads);
        if !again.contains(&funcs[k]) {
            small::body(p, b, &reads);
            filter_prefixes(p, b);
        }
        // The page keeps these arguments until the next render, even if the component only reads them.
        if !memo.is_some_and(|m| m.contains(&funcs[k])) {
            reads.insert(funcs[k], own);
        }
    }
    for t in tests.iter_mut() {
        small::body(p, t, &reads);
        filter_prefixes(p, t);
    }
    // Shared rounds can make lists too, see `cores::alone`.
    for b in &mut chunks {
        let mut lists = false;
        each(&b.code, &mut |i| lists |= matches!(i, Inst::Runtime(_, "list", ..)));
        if lists {
            small::body(p, b, &reads);
            filter_prefixes(p, b);
        }
    }
    if p.single {
        single::program(done.iter_mut().flatten().chain(tests), first, &mut chunks);
    }
    if std::env::var_os("SHOW_CODE").is_some() {
        for (b, i) in done.iter().zip(funcs) {
            eprintln!("f{i} {:#?}", b.as_ref().unwrap().code);
        }
        for (k, b) in chunks.iter().enumerate() {
            eprintln!("f{} {:#?}", first + k, b.code);
        }
    }
    let kept = done.into_iter().map(Option::unwrap).zip(funcs.iter().copied()).filter(|(_, i)| keep.contains(i));
    kept.chain(chunks.into_iter().zip(first..)).unzip()
}

/// For each function in a circle of calls, the one that calls that circle most often, and of equal ones the one whose name comes first.
/// Its small helpers are then copied into it, and not the other way round. Few edits change that, so the others stay compiled.
fn firsts(p: &Program, funcs: &[usize], at: &HashMap<usize, usize>, bodies: &[Option<Body>]) -> HashMap<usize, usize> {
    let calls: Vec<Vec<usize>> = bodies.iter().map(|b| {
        let mut all = vec![];
        calls(&b.as_ref().unwrap().code, &mut |f| all.extend(at.get(&f)));
        all.sort_unstable();
        all.dedup();
        all
    }).collect();
    // Tarjan's way to find them, without recursion: a long chain of calls must not need a deep stack.
    const NEW: usize = usize::MAX;
    let (mut number, mut low) = (vec![NEW; calls.len()], vec![NEW; calls.len()]);
    let (mut open, mut is_open, mut count) = (vec![], vec![false; calls.len()], 0);
    let mut firsts = HashMap::new();
    for start in 0..calls.len() {
        let mut walk = if number[start] == NEW { vec![(start, 0)] } else { vec![] };
        while let Some(&mut (k, ref mut next)) = walk.last_mut() {
            if *next == 0 {
                (number[k], low[k]) = (count, count);
                count += 1;
                open.push(k);
                is_open[k] = true;
            }
            if let Some(&to) = calls[k].get(*next) {
                *next += 1;
                if number[to] == NEW {
                    walk.push((to, 0));
                } else if is_open[to] {
                    low[k] = low[k].min(number[to]);
                }
                continue;
            }
            walk.pop();
            if let Some(&(up, _)) = walk.last() {
                low[up] = low[up].min(low[k]);
            }
            if low[k] == number[k] {
                let circle = open.split_off(open.iter().rposition(|&o| o == k).unwrap());
                circle.iter().for_each(|&c| is_open[c] = false);
                if circle.len() > 1 {
                    let members: HashSet<usize> = circle.iter().copied().collect();
                    let first = *circle.iter().min_by_key(|&&c| {
                        let mut inside = 0;
                        self::calls(&bodies[c].as_ref().unwrap().code, &mut |f| inside += at.get(&f).is_some_and(|k| members.contains(k)) as usize);
                        (Reverse(inside), p.names.get(p.funcs[funcs[c]].1.name), c)
                    }).unwrap();
                    firsts.extend(circle.iter().map(|&c| (c, first)));
                }
            }
        }
    }
    firsts
}

/// After small lists have chosen their storage, a filter can be writing to its
/// input. Scan the unchanged prefix without stores. The ordinary loop handles
/// shared storage, the suffix after the first hole and the final failed test.
fn filter_prefixes(p: &Program, b: &mut Body) {
    fn block(p: &Program, code: &mut Vec<Inst>, regs: &mut Vec<bool>) {
        let len = code.len();
        for k in (0..len).rev() {
            match &mut code[k] {
                Inst::If(_, x, y) => {
                    block(p, x, regs);
                    block(p, y, regs);
                }
                Inst::Loop(x, _) => block(p, x, regs),
                Inst::Runtime(_, "cut", ..) if k >= 8 && k + 2 < len => {
                    if let Some(scan) = prefix(p, &code[k - 8..=k + 2], regs) {
                        code.splice(k - 5..=k + 1, scan);
                    }
                }
                _ => {}
            }
        }
    }
    block(p, &mut b.code, &mut b.regs);
    b.new_origins();
}

fn prefix(p: &Program, code: &[Inst], regs: &mut Vec<bool>) -> Option<Vec<Inst>> {
    use Inst::*;
    use crate::ir::Bin as Op;
    let [Load(source, row, field), Len(n, xs), Desc(d, l), Runtime(Some(out), "reuse", args, _), Int(one, 1),
        Copy(i, start), Copy(kept, from), Loop(body, line), Runtime(Some(result), "cut", cut, _),
        Runtime(None, "release", old, _), Store(dest, slot, value)] = code else { return None };
    if (source, row, field, result) != (xs, dest, slot, value) || old != &[*xs] { return None; }
    if p.types.slots(p.types.item(*l)).iter().any(|s| s.is_ref()) { return None; }
    if start != from || args != &[*xs, *d] || cut != &[*out, *kept] { return None; }
    let [Bin(Op::Lt, more, index, len, _), If(test, yes, no), KnownItem(item, list, at, stride), rest @ ..,
        Bin(Op::Add, sum, k, keep, _), Copy(to, value),
        Bin(Op::AddFast, next, prev, by, _), Copy(done, end)] = body.as_slice() else { return None };
    if (more, index, len, list, at) != (test, i, n, xs, i) || !yes.is_empty() || !matches!(&no[..], [Break])
        || (sum, k, to, next, prev, by, done) != (value, kept, kept, end, i, one, i) { return None; }
    let split = rest.iter().position(|op| matches!(op, KnownItem(..)))?;
    let (read, write) = rest.split_at(split);
    let [KnownItem(dest, target, pos, width), stores @ ..] = write else { return None };
    if (target, pos, width) != (out, kept, stride) || stores.is_empty() || read.len() > 16 { return None; }
    // Only a straight-line predicate, and a copy of those very same fields.
    if !read.iter().all(|op| match op {
        Load(_, ptr, spot) => ptr == item && spot.cell != Cell::Single,
        Int(..) | Float(..) | Bin(..) | Un(..) => true,
        _ => false,
    }) || !stores.iter().all(|op| matches!(op, Store(ptr, spot, r) if ptr == dest &&
        read.iter().any(|op| matches!(op, Load(v, _, s) if v == r && s == spot)))) {
        return None;
    }
    // A unique plain list can always be reused. Until the first rejection
    // kept == i, so its increment is also bounded by the length. On a miss
    // advance only i. On success the scan already paid for the final test.
    let count = regs.len() as R;
    let alone = count + 1;
    regs.extend([false, false]);
    let mut scan = body[..3 + split].to_vec();
    scan.push(If(*keep, vec![], vec![Break]));
    let advance = &body[body.len() - 2..];
    scan.extend_from_slice(advance);
    let unique = vec![Loop(scan, *line), Copy(*kept, *i), If(*more, advance.to_vec(), vec![])];
    let compact = vec![code[3].clone(), code[7].clone(), code[8].clone(), code[9].clone()];
    // Obj.count is its first word. A list loaded from a field has a header.
    Some(vec![code[4].clone(), code[5].clone(), code[6].clone(),
        Load(count, *xs, Spot { list: u32::MAX, from: 0, cell: Cell::Int }),
        Bin(Op::Eq, alone, count, *one, NO_CALL),
        If(alone, unique, vec![Int(*more, 1)]),
        If(*more, compact, vec![Copy(*result, *xs)])])
}

/// After inlining, a branch that returns the initial bound of a strict
/// minimum or maximum cannot improve it. An unordered comparison cannot
/// update the bound either, and the two zeros tie. Leave every operation up
/// to the return in place, including the calculation of the candidate.
fn skip_misses(code: &mut [Inst]) {
    for k in 0..code.len() {
        let (before, rest) = code.split_at_mut(k);
        match &mut rest[0] {
            Inst::If(_, x, y) => {
                skip_misses(x);
                skip_misses(y);
            }
            Inst::Loop(body, _) => {
                skip_misses(body);
                thread_miss(before, body);
            }
            _ => {}
        }
    }
}

fn thread_miss(before: &[Inst], body: &mut [Inst]) {
    // Only duplicate a short loop increment. Copy any overflow check
    // with it, at the same source location.
    let Some(k) = body.iter().rposition(|i| matches!(i, Inst::If(..))) else { return };
    let (code, tail) = body.split_at_mut(k + 1);
    if tail.len() > 3 || !tail.iter().all(|i| matches!(i, Inst::Int(..) | Inst::Copy(..) | Inst::Bin(..))) { return; }
    let [.., Inst::If(..), Inst::Bin(Bin::FLt | Bin::FGt, test, candidate, best, _), Inst::If(c, yes, no)] = &*code else { return };
    if test != c || !no.is_empty() || !matches!(yes.first(), Some(Inst::Copy(to, from)) if to == best && from == candidate) { return; }
    let (best, candidate, test) = (*best, *candidate, *test);
    // Find the initializer through straight-line code. The bound still
    // has to be the same on entry and throughout the loop.
    let Some(at) = before.iter().rposition(|i| matches!(i, Inst::Copy(r, _) if *r == best)) else { return };
    let Inst::Copy(_, bound) = before[at] else { unreachable!() };
    if !before[at + 1..].iter().all(|i| matches!(i,
        Inst::Int(r, _) | Inst::Float(r, _) | Inst::Copy(r, _) | Inst::Len(r, _) if *r != best && *r != bound)) { return; }
    let (mut writes, mut fixed) = (0, true);
    let mut check = |i: &Inst| {
        registers(&mut cores::shallow(i), &mut |r, write| {
            writes += (write && *r == best) as u32;
            fixed &= !write || *r != bound;
        });
    };
    each(code, &mut check);
    each(tail, &mut check);
    if writes != 1 || !fixed { return; }

    // Only the last branch of each arm flows directly into the comparison.
    fn route(code: &mut Vec<Inst>, value: R, bound: R, test: R, tail: &[Inst]) {
        match code.last_mut() {
            Some(Inst::Copy(r, a)) if (*r, *a) == (value, bound) => {
                code.push(Inst::Int(test, 0));
                code.extend_from_slice(tail);
                code.push(Inst::Continue);
            }
            Some(Inst::If(_, a, b)) => {
                route(a, value, bound, test, tail);
                route(b, value, bound, test, tail);
            }
            _ => {}
        }
    }
    let Inst::If(_, a, b) = &mut code[k - 2] else { unreachable!() };
    route(a, candidate, bound, test, tail);
    route(b, candidate, bound, test, tail);
}

fn body(p: &Program, b: &mut Body) {
    body_with(p, b, None, &[]);
}
/// `given` has the numbers that the parameters can be, if all callers are known.
fn body_with(p: &Program, b: &mut Body, known: Option<&Known>, given: &[Range]) -> Found {
    let code = std::mem::take(&mut b.code);
    let (params, size) = (b.params, size(&code));
    let start = |regs: Vec<bool>| {
        let mut o = Opt::new(p, regs, params);
        for (r, &range) in given.iter().enumerate() {
            let v = o.get(r as R);
            o.range[v as usize] = range;
        }
        if known.is_some() {
            (o.known, o.left) = (known, 8 * size);
        }
        o
    };
    let mut o = start(std::mem::take(&mut b.regs));
    o.fields = fields::infer(&code, o.regs.len(), b.params, given);
    if known.is_some() {
        let (regs, left) = (o.regs.clone(), o.left);
        b.code = o.block(code.clone());
        // Nothing is known about the numbers of a parameter that the caller didn't tell.
        o.seen.resize(o.regs.len(), NEVER);
        for r in 0..b.params {
            join(&mut o.seen[r], given.get(r).copied().unwrap_or(ANY));
        }
        let mut fields = std::mem::take(&mut o.fields);
        if fields::steps(&mut fields, &code, &o.seen, b.params) {
            o = start(regs);
            (o.fields, o.left) = (fields, left);
            b.code = o.block(code);
        }
    } else {
        b.code = o.block(code);
    }
    b.regs = o.regs;
    b.new_origins();
    remove_unused(b);
    o.found
}

/// Goes from the callers to what they call, and tells each function which numbers it is called with.
fn from_callers(p: &Program, funcs: &[usize], order: &[usize], done: &mut [Option<Body>], needed: impl Fn(usize) -> bool, known: &Known, mut found: Map<usize, Found>) {
    // How many functions that call this one are still to come. In a circle that never gets to zero.
    let mut callers: Map<usize, usize> = Map::default();
    let called = |b: &Body| {
        let mut all = vec![];
        calls(&b.code, &mut |f| all.push(f));
        all.sort_unstable();
        all.dedup();
        all
    };
    for &k in order {
        called(done[k].as_ref().unwrap()).into_iter().for_each(|f| *callers.entry(f).or_default() += 1);
    }
    let mut given: Map<usize, Vec<Range>> = Map::default();
    for &k in order.iter().rev() {
        let (f, b) = (funcs[k], done[k].as_mut().unwrap());
        // The same ones as before, even if nothing calls them any more.
        let calls = called(b);
        let all = given.remove(&f).filter(|_| !needed(f) && callers.get(&f) == Some(&0));
        // Nothing calls it with these numbers if the code that does can't be reached.
        if let Some(all) = all.filter(|g| g.len() == b.params && g.iter().all(|g| g.0 <= g.1) && g.iter().any(|&g| g != ANY)) {
            let now = body_with(p, b, Some(known), &all);
            found.insert(k, now);
        }
        for (f, now) in found.remove(&k).unwrap_or_default().given {
            join_all(given.entry(f).or_insert_with(|| vec![NEVER; now.len()]), now);
        }
        for f in calls {
            *callers.get_mut(&f).unwrap() -= 1;
        }
    }
}

// ---- Walking over instructions ----

/// Calls `f` with each instruction, also those inside others.
pub fn each(code: &[Inst], f: &mut impl FnMut(&Inst)) {
    for i in code {
        f(i);
        match i {
            Inst::If(_, x, y) => {
                each(x, f);
                each(y, f);
            }
            Inst::Loop(x, _) => each(x, f),
            _ => {}
        }
    }
}
fn calls(code: &[Inst], f: &mut impl FnMut(usize)) {
    each(code, &mut |i| {
        if let Inst::Call(_, g, ..) = i {
            f(*g);
        }
    });
}
pub fn recursive(body: &Body, i: usize) -> bool {
    let mut found = false;
    calls(&body.code, &mut |f| found |= f == i);
    found
}

/// Whether the code calls another function of the program.
pub fn has_calls(code: &[Inst]) -> bool {
    let mut any = false;
    calls(code, &mut |_| any = true);
    any
}
pub fn size(code: &[Inst]) -> usize {
    let mut n = 0;
    each(code, &mut |_| n += 1);
    n
}
/// Calls `f` with each register of an instruction, and whether it is written. Those of the
/// instructions inside it don't count. Visit all reads before any writes,
/// so Early can record each write as it visits it.
pub fn registers(i: &mut Inst, f: &mut impl FnMut(&mut R, bool)) {
    match i {
        Inst::Int(r, _) | Inst::Float(r, _) | Inst::Text(r, _) | Inst::Table(r, ..) | Inst::Desc(r, _) | Inst::Stack { r, .. } => f(r, true),
        Inst::Copy(r, a) | Inst::Un(_, r, a) | Inst::Load(r, a, _) | Inst::Len(r, a) => {
            f(a, false);
            f(r, true);
        }
        Inst::Bin(_, r, a, b, _) | Inst::Item(r, a, b, ..) | Inst::KnownItem(r, a, b, _) => {
            f(a, false);
            f(b, false);
            f(r, true);
        }
        Inst::Row(r, data, index, len, ..) => {
            f(data, false);
            f(index, false);
            f(len, false);
            f(r, true);
        }
        Inst::Store(a, _, b) => {
            f(a, false);
            f(b, false);
        }
        Inst::Call(outs, _, args, _) | Inst::Given(outs, _, args, _) => {
            args.iter_mut().for_each(|r| f(r, false));
            outs.iter_mut().for_each(|r| f(r, true));
        }
        Inst::Runtime(out, _, args, _) => {
            args.iter_mut().for_each(|r| f(r, false));
            out.iter_mut().for_each(|r| f(r, true));
        }
        Inst::Cores { args, from, to, outs, parallel, .. } => {
            if let Some(r) = parallel { f(r, false); }
            args.iter_mut().chain([from, to]).for_each(|r| f(r, false));
            outs.iter_mut().for_each(|r| f(r, true));
        }
        Inst::Wide { i, end, ops, .. } => {
            use crate::ir::Packed::*;
            let mut from = *i;
            f(&mut from, false);
            f(i, true);
            f(end, false);
            for op in ops {
                if let Load(r) | Splat(r) | Store(r, _) = op {
                    f(r, false);
                }
            }
        }
        Inst::Rounds(a, b) => {
            f(a, false);
            f(b, false);
        }
        Inst::Until(r, a, b) => {
            f(a, false);
            f(b, false);
            f(r, true);
        }
        Inst::Spent(a, b, ..) => [a, b].into_iter().for_each(|r| f(r, false)),
        Inst::Borrow(r) => f(r, true),
        Inst::Settle(r) => f(r, false),
        Inst::If(c, ..) => f(c, false),
        Inst::Return(v) => v.iter_mut().for_each(|r| f(r, false)),
        Inst::Loop(..) | Inst::Break | Inst::Continue => {}
    }
}
/// Whether the code never gets to its end.
fn leaves(code: &[Inst]) -> bool {
    match code.last() {
        Some(Inst::Return(_) | Inst::Break | Inst::Continue) => true,
        Some(Inst::If(_, x, y)) => leaves(x) && leaves(y),
        _ => false,
    }
}

// ---- Copying functions into their callers ----

fn many_calls(code: &[Inst]) -> bool {
    const MANY: usize = 64;
    if code.len() < MANY || code.iter().any(|i| matches!(i, Inst::Loop(..) | Inst::If(..))) {
        return false;
    }
    let mut seen = HashSet::new();
    code.iter().any(|i| matches!(i, Inst::Call(_, f, ..) if seen.insert(*f) && seen.len() >= MANY))
}

/// Copy one level of small branching recursions. Do this after inlining in callers so
/// they don't grow with it, and never in scripts, where each call counts as a step.
/// `left` is how many instructions the program may still grow by.
fn inline_self(b: &mut Body, f: usize, locs: &mut Locs, left: &mut usize) {
    let mut n = 0;
    calls(&b.code, &mut |g| n += usize::from(g == f));
    if n < 2 {
        return;
    }
    let mut total = size(&b.code);
    // Limit the added code to two small functions. Each copy uses its own registers.
    if total > SMALL || n * total > (2 * SMALL).min(*left) {
        return;
    }
    let room = (2 * SMALL).min(*left) - n * total;
    *left -= n * total;
    let mut regs = b.regs.clone();
    let mut origins = b.origins.clone();
    let code = inline_block(b.code.clone(), &mut regs, &mut origins, &mut total, locs, &|g| (g == f).then_some(&*b));
    b.regs = regs;
    b.origins = origins;
    b.code = code;
    // Charge the comparison and branch at each remaining site to the same budget.
    if let Some((op, bound)) = base_case(b) {
        let mut cost = 0;
        calls(&b.code, &mut |g| cost += 4 * usize::from(g == f));
        if cost <= room {
            *left -= cost;
            guard_calls(&mut b.code, f, op, bound);
        }
    }
}

/// A comparison with a constant followed by returning the argument needs no call frame.
fn base_case(b: &Body) -> Option<(Bin, i64)> {
    let [Inst::Int(k, bound), Inst::Bin(op, c, 0, by, _), Inst::If(test, yes, _), Inst::Return(result)] = b.code.as_slice() else { return None };
    if b.params != 1 || *k == 0 || *c == 0 || k != by || c != test || !matches!(op, Bin::Lt | Bin::Le | Bin::Gt | Bin::Ge | Bin::Eq | Bin::Ne) {
        return None;
    }
    matches!(yes.as_slice(), [Inst::Copy(r, 0)] if result.as_slice() == [*r]).then_some((*op, *bound))
}

fn guard_calls(code: &mut Vec<Inst>, f: usize, op: Bin, bound: i64) {
    for mut i in std::mem::take(code) {
        match &mut i {
            Inst::If(_, x, y) => {
                guard_calls(x, f, op, bound);
                guard_calls(y, f, op, bound);
            }
            Inst::Loop(x, _) => guard_calls(x, f, op, bound),
            Inst::Call(out, g, args, _) if *g == f && out.len() == 1 && args.len() == 1 => {
                let (r, a) = (out[0], args[0]);
                // The destination is free until the call writes its answer.
                if r != a {
                    code.push(Inst::Int(r, bound));
                    code.push(Inst::Bin(op, r, a, r, NO_CALL));
                    code.push(Inst::If(r, vec![Inst::Copy(r, a)], vec![i]));
                    continue;
                }
            }
            _ => {}
        }
        code.push(i);
    }
}

fn inline<'b>(b: &mut Body, locs: &mut Locs, find: &impl Fn(usize) -> Option<&'b Body>) {
    let mut has_calls = false;
    calls(&b.code, &mut |f| has_calls |= find(f).is_some());
    if has_calls {
        let mut total = size(&b.code);
        let code = std::mem::take(&mut b.code);
        b.code = inline_block(code, &mut b.regs, &mut b.origins, &mut total, locs, find);
    }
}
fn inline_block<'b>(code: Vec<Inst>, regs: &mut Vec<bool>, origins: &mut Vec<u32>, total: &mut usize, locs: &mut Locs, find: &impl Fn(usize) -> Option<&'b Body>) -> Vec<Inst> {
    let mut out = Vec::with_capacity(code.len());
    for i in code {
        match i {
            Inst::If(c, x, y) => {
                let x = inline_block(x, regs, origins, total, locs, find);
                out.push(Inst::If(c, x, inline_block(y, regs, origins, total, locs, find)));
            }
            Inst::Loop(x, at) => out.push(Inst::Loop(inline_block(x, regs, origins, total, locs, find), at)),
            Inst::Call(outs, f, args, site) => {
                let copy = find(f).filter(|g| {
                    *total + size(&g.code) <= LARGE && regs.len() + g.regs.len() <= LARGE
                });
                let first = regs.len() as R;
                let Some(mut code) = copy.and_then(|g| without_return(&g.code, &outs, first)) else {
                    out.push(Inst::Call(outs, f, args, site));
                    continue;
                };
                for call in way(site, locs) {
                    inside(&mut code, call, locs, &mut (NO_CALL, NO_CALL));
                }
                *total += size(&code);
                let g = copy.unwrap();
                if !g.origins.is_empty() {
                    origins.resize(regs.len(), 0);
                    origins.extend(&g.origins);
                }
                regs.extend(&g.regs);
                out.extend(args.iter().enumerate().map(|(k, &a)| Inst::Copy(first + k as R, a)));
                out.extend(code);
            }
            i => out.push(i),
        }
    }
    out
}
/// The calls that lead to a copy, from the innermost one. A call in a function that is copied into itself can already be
/// a copy, from another function that it calls. Each call then goes around the copy by itself, so that the
/// call of a `Site::Inside` is never a copy.
fn way(site: u32, locs: &Locs) -> Vec<u32> {
    let (mut calls, mut at) = (vec![], site);
    if let Some(all) = &locs.1 {
        while let Some(&Site::Inside(inner, call)) = all.sites.get(at as usize) {
            calls.push(call);
            at = inner;
        }
    }
    if at != NO_CALL {
        calls.push(at);
    }
    calls.reverse();
    calls
}
/// Each copy gets its own locations. A runtime call still passes the original
/// line as an integer, which the optimizer can share with other constants. `last` is a location and its
/// copy, because much of what comes after each other is on one line.
fn inside(code: &mut [Inst], site: u32, locs: &mut Locs, last: &mut (u32, u32)) {
    for i in code {
        match i {
            Inst::If(_, x, y) => {
                inside(x, site, locs, last);
                inside(y, site, locs, last);
            }
            Inst::Loop(x, _) => inside(x, site, locs, last),
            Inst::Runtime(_, _, _, at) if *at == NO_CALL => *at = site,
            Inst::Bin(Bin::Add | Bin::Sub | Bin::Mul | Bin::Div | Bin::Rem, _, _, _, at)
            | Inst::Item(_, _, _, _, at) | Inst::Call(_, _, _, at) | Inst::Runtime(_, _, _, at) => {
                if last.0 != *at {
                    *last = (*at, locs.add(locs.0[*at as usize], Site::Inside(*at, site)));
                }
                *at = last.1;
            }
            _ => {}
        }
    }
}

/// The code with its registers moved up by `first`, and with the results in `outs` instead of
/// returned. `None` if it returns from inside a loop.
fn without_return(code: &[Inst], outs: &[R], first: R) -> Option<Vec<Inst>> {
    let mut out = Vec::with_capacity(code.len() + outs.len());
    for (k, i) in code.iter().enumerate() {
        match i {
            Inst::Return(v) => {
                // The results can't be among the function's own registers, so the order is free.
                out.extend(outs.iter().zip(v).map(|(&a, &b)| Inst::Copy(a, b + first)));
                return Some(out);
            }
            Inst::If(c, x, y) => {
                let mut returns = false;
                each(x, &mut |i| returns |= matches!(i, Inst::Return(_)));
                each(y, &mut |i| returns |= matches!(i, Inst::Return(_)));
                if !returns {
                    out.push(Inst::If(c + first, without_return(x, outs, first)?, without_return(y, outs, first)?));
                    continue;
                }
                // What follows goes into the branch that gets there.
                let rest = &code[k + 1..];
                let (x, y) = match (leaves(x), leaves(y)) {
                    (true, true) => (x.clone(), y.clone()),
                    (true, false) => (x.clone(), [y, rest].concat()),
                    (false, true) => ([x, rest].concat(), y.clone()),
                    (false, false) => return None,
                };
                out.push(Inst::If(c + first, without_return(&x, outs, first)?, without_return(&y, outs, first)?));
                return Some(out);
            }
            Inst::Loop(x, at) => {
                let mut returns = false;
                each(x, &mut |i| returns |= matches!(i, Inst::Return(_)));
                if returns {
                    return None;
                }
                out.push(Inst::Loop(without_return(x, outs, first)?, *at));
            }
            i => {
                let mut i = i.clone();
                registers(&mut i, &mut |r, _| *r += first);
                out.push(i);
            }
        }
    }
    Some(out)
}

// ---- Leaving out what nothing needs ----

pub fn remove_unused(b: &mut Body) {
    let mut uses = vec![0u32; b.regs.len()];
    count(&mut b.code, &mut uses);
    // What something computes is never a list or a text, and a register never holds both.
    let mut numbers = b.regs.clone();
    each(&b.code, &mut |i| if let Inst::Bin(_, r, ..) | Inst::Un(_, r, _) | Inst::Len(r, _) = i { numbers[*r as usize] = true });
    while sweep(&mut b.code, &mut uses, &numbers) {}

    // Callers copy the whole register table. Keep the parameters in order and number the
    // rest as we see them, including unused results of calls that have to stay.
    let mut regs = b.regs[..b.params].to_vec();
    let mut origins: Vec<u32> = b.origins.iter().take(b.params).copied().collect();
    let mut names = uses;
    names.fill(NOWHERE);
    cores::rename(&mut b.code, &mut |r, _| {
        let k = *r as usize;
        if k >= b.params {
            if names[k] == NOWHERE {
                names[k] = regs.len() as R;
                regs.push(b.regs[k]);
                origins.extend(b.origins.get(k));
            }
            *r = names[k];
        }
    });
    b.regs = regs;
    b.origins = origins;
}

#[test]
fn inlining_keeps_only_live_registers() {
    let mut project = crate::project::Project::open("", false);
    project.add("identity", "function identity(x: int): int { return x }");
    project.checked(|p| {
        let identity = || Body { params: 1, regs: vec![false], origins: vec![], single: vec![], returns: vec![false], code: vec![Inst::Return(vec![0])] };
        let mut previous = identity();
        for _ in 0..25 {
            let mut next = identity();
            next.regs.extend([false, false]);
            next.code = vec![Inst::Call(vec![1], 0, vec![0], NO_CALL), Inst::Call(vec![2], 0, vec![1], NO_CALL), Inst::Return(vec![2])];
            inline(&mut next, &mut Locs::default(), &|_| Some(&previous));
            body(p, &mut next);
            assert_eq!(next.regs.len(), 1);
            assert!(!has_calls(&next.code));
            previous = next;
        }
        let mut caller = identity();
        caller.regs.resize(LARGE, false);
        caller.code.insert(0, Inst::Call(vec![1], 0, vec![0], NO_CALL));
        inline(&mut caller, &mut Locs::default(), &|_| Some(&previous));
        assert!(has_calls(&caller.code));
    }).unwrap();
}
fn count(code: &mut [Inst], uses: &mut [u32]) {
    for i in code {
        registers(i, &mut |r, written| uses[*r as usize] += !written as u32);
        match i {
            Inst::If(_, x, y) => {
                count(x, uses);
                count(y, uses);
            }
            Inst::Loop(x, _) => count(x, uses),
            _ => {}
        }
    }
}
/// Goes backwards, so one round finds most chains.
/// Whether a loop or a branch only reads and computes, apart from storing numbers. Then nobody else can give back what `held` holds
/// or see how many hold it. Leaving the code around it would need another release.
fn borrows(code: &[Inst], held: R, numbers: &[bool], in_loop: bool) -> bool {
    code.iter().all(|i| match i {
        Inst::Int(r, _) | Inst::Float(r, _) | Inst::Text(r, _) | Inst::Table(r, ..) | Inst::Desc(r, _) | Inst::Copy(r, _) | Inst::Un(_, r, _)
        | Inst::Load(r, ..) | Inst::Len(r, _) | Inst::Bin(_, r, ..) | Inst::Item(r, ..) | Inst::KnownItem(r, ..) => *r != held,
        Inst::Store(_, _, x) => numbers[*x as usize],
        Inst::If(_, x, y) => borrows(x, held, numbers, in_loop) && borrows(y, held, numbers, in_loop),
        Inst::Loop(x, _) => borrows(x, held, numbers, true),
        Inst::Break | Inst::Continue => in_loop,
        _ => false,
    })
}
fn sweep(code: &mut Vec<Inst>, uses: &mut [u32], numbers: &[bool]) -> bool {
    let mut gone = vec![false; code.len()];
    let mut any = false;
    let mut release = None;
    for (k, i) in code.iter_mut().enumerate().rev() {
        if let Inst::If(_, x, y) = i {
            any |= sweep(x, uses, numbers);
            any |= sweep(y, uses, numbers);
        } else if let Inst::Loop(x, _) = i {
            any |= sweep(x, uses, numbers);
        }
        // A temporary that only reads an item can borrow it. Match the
        // same unchanged register in one run of reads. A call or a stored
        // list might change who owns it or observe its count.
        match i {
            Inst::Runtime(None, "release", args, _) => release = Some((args[0], k)),
            Inst::Runtime(None, "retain", args, _) => {
                if let Some((r, at)) = release.take() {
                    if r == args[0] {
                        uses[r as usize] -= 2;
                        gone[k] = true;
                        gone[at] = true;
                        any = true;
                        continue;
                    }
                }
            }
            Inst::Int(r, _) | Inst::Float(r, _) | Inst::Text(r, _) | Inst::Desc(r, _) | Inst::Copy(r, _) | Inst::Un(_, r, _)
            | Inst::Load(r, ..) | Inst::Len(r, _) | Inst::Bin(_, r, ..) | Inst::Item(r, ..) | Inst::KnownItem(r, ..) => {
                if release.is_some_and(|(held, _)| held == *r) {
                    release = None;
                }
            }
            Inst::If(..) | Inst::Loop(..) | Inst::Store(..) => {
                if release.is_some_and(|(held, _)| !borrows(std::slice::from_ref(i), held, numbers, false)) {
                    release = None;
                }
            }
            _ => release = None,
        }
        let unused = match i {
            Inst::If(_, x, y) => x.is_empty() && y.is_empty(),
            Inst::Copy(a, b) if a == b => true,
            Inst::Bin(Bin::Add | Bin::Sub | Bin::Mul | Bin::Div | Bin::Rem, ..) | Inst::Item(..) => false,
            Inst::Runtime(Some(r), name, _, _) => uses[*r as usize] == 0 && (SAME_AGAIN.contains(name) || NO_EFFECT.contains(name)),
            Inst::Int(r, _) | Inst::Float(r, _) | Inst::Text(r, _) | Inst::Table(r, ..) | Inst::Desc(r, _) | Inst::Copy(r, _) | Inst::Un(_, r, _)
            | Inst::Load(r, ..) | Inst::Len(r, _) | Inst::Bin(_, r, ..) | Inst::KnownItem(r, ..) => uses[*r as usize] == 0,
            _ => false,
        };
        if unused {
            registers(i, &mut |r, written| uses[*r as usize] -= !written as u32);
            gone[k] = true;
            any = true;
        }
    }
    let mut k = 0;
    code.retain(|_| {
        k += 1;
        !gone[k - 1]
    });
    any
}

// ---- Values and what is known about them ----

/// A quick hash for small keys.
#[derive(Default)]
struct Mix(u64);
impl Hasher for Mix {
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 29
    }
    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|&b| self.write_u64(b as u64));
    }
    fn write_u32(&mut self, x: u32) {
        self.write_u64(x as u64);
    }
    fn write_usize(&mut self, x: usize) {
        self.write_u64(x as u64);
    }
    fn write_u64(&mut self, x: u64) {
        self.0 = (self.0.rotate_left(5) ^ x).wrapping_mul(0x9e3779b97f4a7c15);
    }
}
type Map<K, T> = HashMap<K, T, BuildHasherDefault<Mix>>;

/// How a value is made. The same way always gives the same value.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Key {
    Int(i64),
    Float(u64),
    Text(Rc<str>),
    Table(usize, usize),
    Desc(u32),
    Bin(Bin, V, V),
    Un(Un, V),
    Len(V),
    Item(V, V, u32),
    /// The last part is the state of memory.
    Load(V, Spot, u32),
    Runtime(&'static str, Vec<V>),
}

/// What a truth value says about others.
#[derive(Clone, Copy)]
enum Says {
    Nothing,
    Not(V),
    Compare(Bin, V, V),
    Both(V, V),
    Either(V, V),
}

enum Fact {
    Range(V, Range),
    Less(V, V),
    Unique(V),
}

struct Opt<'p, 'a> {
    p: &'p Program<'a>,
    regs: Vec<bool>,
    /// The value in each register.
    now: Vec<V>,
    /// Which registers changed since the outermost branch began, with what they held.
    changed: Vec<(R, V)>,
    made: Map<Key, V>,
    // For each value: a register that may still hold it, its range, and what it says.
    holder: Vec<R>,
    range: Vec<Range>,
    says: Vec<Says>,
    /// For the description of a list type.
    descs: Map<V, u32>,
    /// Pairs where the first is known to be less than the second.
    less: HashSet<(V, V), BuildHasherDefault<Mix>>,
    /// Lists that only one register holds.
    mine: HashSet<V, BuildHasherDefault<Mix>>,
    /// Lists that only one item of another list holds, as long as `shares` is still the same.
    unique: Map<V, u32>,
    shares: u32,
    /// What to forget at the end of a branch.
    facts: Vec<Fact>,
    /// A number for the state of each spot. A write changes it, and what was read before is
    /// not what a read finds afterwards.
    memory: Map<Spot, u32>,
    states: u32,
    fields: fields::Fields,
    /// What is known about other functions. Only a build of an executable takes the time for it.
    known: Option<&'p Known>,
    /// All numbers that each register got since the loop around it began.
    seen: Vec<Range>,
    /// How many instructions may still be looked at a second time.
    left: usize,
    found: Found,
}

/// The numbers that functions return, as far as they have been looked at.
#[derive(Default)]
struct Known {
    returns: Map<usize, Vec<Range>>,
}
/// The numbers that a function gives to others, and those that it returns.
#[derive(Clone, Default)]
struct Found {
    given: Map<usize, Vec<Range>>,
    returned: Option<Vec<Range>>,
}
const NEVER: Range = (i64::MAX, i64::MIN);
fn join(a: &mut Range, b: Range) {
    *a = (a.0.min(b.0), a.1.max(b.1));
}
fn join_all(a: &mut [Range], b: impl IntoIterator<Item = Range>) {
    a.iter_mut().zip(b).for_each(|(a, b)| join(a, b));
}

/// What a register gets inside a loop.
#[derive(Clone, Copy)]
enum Def {
    Int(i64),
    Desc(u32),
    Copy(R),
    Add(R, R),
    Sub(R, R),
    /// Whether the first is less than the second, or less than or equal to it.
    Less(R, R, bool),
    Len,
    Unique(R),
    Push(R),
    Remove(R),
    Load,
    Other,
    /// What it held before the loop, or nothing yet.
    Before,
}
fn in_loop(defs: &[Def]) -> impl Iterator<Item = &Def> {
    defs.iter().filter(|d| !matches!(d, Def::Before))
}

const NOWHERE: R = R::MAX;

impl<'p, 'a> Opt<'p, 'a> {
    fn new(p: &'p Program<'a>, regs: Vec<bool>, params: usize) -> Self {
        let mut o = Opt {
            p, now: vec![0; regs.len()], regs, changed: vec![], made: Map::default(), holder: vec![], range: vec![], says: vec![],
            descs: Map::default(), less: HashSet::default(),
            mine: HashSet::default(), unique: Map::default(), shares: 0,
            facts: vec![], memory: Map::default(), states: 0, fields: fields::Fields::default(),
            known: None, seen: vec![], left: 0, found: Found::default(),
        };
        // The first value stands for a register that holds nothing yet.
        o.value();
        for r in 0..params as R {
            let v = o.value();
            o.put(r, v);
        }
        o
    }

    fn value(&mut self) -> V {
        self.holder.push(NOWHERE);
        self.range.push(ANY);
        self.says.push(Says::Nothing);
        self.holder.len() as V - 1
    }
    fn reg(&mut self, float: bool) -> R {
        self.regs.push(float);
        self.now.push(0);
        self.regs.len() as R - 1
    }
    fn set(&mut self, r: R, v: V) {
        if self.known.is_some() {
            if self.seen.len() <= r as usize {
                self.seen.resize(self.regs.len(), NEVER);
            }
            join(&mut self.seen[r as usize], self.range[v as usize]);
        }
        self.put(r, v);
    }
    /// The same, where nothing is written: after a branch, or on the way into a loop.
    fn put(&mut self, r: R, v: V) {
        let old = self.now[r as usize];
        if old != v {
            self.changed.push((r, old));
            self.now[r as usize] = v;
        }
        if v != 0 && self.held(v).is_none() {
            self.holder[v as usize] = r;
        }
    }
    fn held(&self, v: V) -> Option<R> {
        let r = self.holder[v as usize];
        (r != NOWHERE && self.now[r as usize] == v).then_some(r)
    }
    fn get(&self, r: R) -> V {
        self.now[r as usize]
    }
    /// The best register to read a value from.
    fn best(&self, r: R) -> R {
        self.held(self.get(r)).unwrap_or(r)
    }
    /// The number of a value that is made in this way.
    fn number(&mut self, k: Key) -> V {
        if let Some(&v) = self.made.get(&k) {
            return v;
        }
        let v = self.value();
        self.made.insert(k, v);
        v
    }

    // ---- Facts ----

    fn narrow(&mut self, v: V, low: i64, high: i64) {
        let old = self.range[v as usize];
        let new = (old.0.max(low), old.1.min(high));
        // Code that can't be reached may contradict itself.
        if new != old && new.0 <= new.1 {
            self.facts.push(Fact::Range(v, old));
            self.range[v as usize] = new;
        }
    }
    fn known(&self, v: V) -> Option<i64> {
        let (a, b) = self.range[v as usize];
        (a == b).then_some(a)
    }
    fn add_less(&mut self, a: V, b: V) {
        if self.less.insert((a, b)) {
            self.facts.push(Fact::Less(a, b));
        }
        let ((low, _), (_, high)) = (self.range[a as usize], self.range[b as usize]);
        self.narrow(a, i64::MIN, high.saturating_sub(1));
        self.narrow(b, low.saturating_add(1), i64::MAX);
    }
    fn is_less(&self, a: V, b: V) -> bool {
        self.less.contains(&(a, b)) || self.range[a as usize].1 < self.range[b as usize].0
    }
    fn is_unique(&self, v: V) -> bool {
        self.mine.contains(&v) || self.unique.get(&v) == Some(&self.shares)
    }
    fn make_unique(&mut self, v: V) {
        if self.mine.insert(v) {
            self.facts.push(Fact::Unique(v));
        }
    }
    /// Learns from a condition that turned out to be true or false.
    fn assume(&mut self, v: V, yes: bool) {
        // A named condition may be used by both sides of many later conditions.
        // Follow each implication once per assumption, in left-to-right order.
        let mut todo = vec![(v, yes)];
        let mut seen = HashSet::<_, BuildHasherDefault<Mix>>::default();
        while let Some((v, yes)) = todo.pop() {
            if !seen.insert((v, yes)) {
                continue;
            }
            self.narrow(v, yes as i64, yes as i64);
            match (self.says[v as usize], yes) {
                (Says::Compare(op, a, b), _) => self.assume_comparison(op, a, b, yes),
                (Says::Not(a), _) => todo.push((a, !yes)),
                (Says::Both(a, b), true) | (Says::Either(a, b), false) => todo.extend([(b, yes), (a, yes)]),
                _ => {}
            }
        }
    }
    fn assume_comparison(&mut self, op: Bin, a: V, b: V, yes: bool) {
        let ((al, ah), (bl, bh)) = (self.range[a as usize], self.range[b as usize]);
        match (op, yes) {
            (Bin::Lt, true) | (Bin::Ge, false) => self.add_less(a, b),
            (Bin::Gt, true) | (Bin::Le, false) => self.add_less(b, a),
            (Bin::Le, true) | (Bin::Gt, false) => {
                self.narrow(a, i64::MIN, bh);
                self.narrow(b, al, i64::MAX);
            }
            (Bin::Ge, true) | (Bin::Lt, false) => {
                self.narrow(a, bl, i64::MAX);
                self.narrow(b, i64::MIN, ah);
            }
            (Bin::Eq, true) | (Bin::Ne, false) => {
                self.narrow(a, bl, bh);
                self.narrow(b, al, ah);
            }
            (Bin::Ne, true) | (Bin::Eq, false) => {
                // Only an end of a range can go.
                for (x, y) in [(a, b), (b, a)] {
                    if let Some(n) = self.known(y) {
                        let (l, h) = self.range[x as usize];
                        self.narrow(x, l.saturating_add((l == n) as i64), h.saturating_sub((h == n) as i64));
                    }
                }
            }
            _ => {}
        }
    }
    fn forget_from(&mut self, n: usize) {
        for f in self.facts.drain(n..).rev() {
            match f {
                Fact::Range(v, old) => self.range[v as usize] = old,
                Fact::Less(a, b) => drop(self.less.remove(&(a, b))),
                Fact::Unique(v) => {
                    self.mine.remove(&v);
                    self.unique.remove(&v);
                }
            }
        }
    }
    fn state(&self, s: Spot) -> u32 {
        self.memory.get(&s).copied().unwrap_or(0)
    }
    fn write_spot(&mut self, s: Spot) -> u32 {
        self.states += 1;
        self.memory.insert(s, self.states);
        self.states
    }

    // ---- Code ----

    fn block(&mut self, code: Vec<Inst>) -> Vec<Inst> {
        let mut out = Vec::with_capacity(code.len());
        for i in code {
            self.inst(i, &mut out);
            if leaves(&out) {
                break;
            }
        }
        out
    }
    /// Makes sure that `r` holds the value `v`, which `make` computes if no register has it.
    fn give(&mut self, out: &mut Vec<Inst>, r: R, v: V, make: Inst) {
        if let Some(from) = self.held(v) {
            if from != r {
                out.push(Inst::Copy(r, from));
            }
        } else if let (Some(n), false) = (self.known(v), self.regs[r as usize]) {
            out.push(Inst::Int(r, n));
        } else {
            out.push(make);
        }
        self.set(r, v);
    }
    fn inst(&mut self, i: Inst, out: &mut Vec<Inst>) {
        match i {
            Inst::Int(r, n) => {
                let v = self.int(n);
                self.give(out, r, v, i);
            }
            Inst::Float(r, n) => {
                let v = self.number(Key::Float(n.to_bits()));
                self.give(out, r, v, i);
            }
            Inst::Table(r, index, slot) => {
                let v = self.number(Key::Table(index, slot));
                // Its length never changes, so loops over it have a known number of rounds.
                let tables = &self.p.tables;
                if tables.ready && self.p.types.slots(tables.types[index].get().unwrap())[slot].is_ref() {
                    let n = self.int(tables.objects[tables.values[index][slot] as usize].len as i64);
                    self.made.insert(Key::Len(v), n);
                }
                self.give(out, r, v, i);
            }
            Inst::Text(r, ref s) => {
                let v = self.number(Key::Text(s.clone()));
                self.give(out, r, v, i);
            }
            Inst::Desc(r, l) => {
                let v = self.number(Key::Desc(l));
                self.descs.insert(v, l);
                self.give(out, r, v, i);
            }
            Inst::Copy(r, a) => {
                let v = self.get(a);
                if self.get(r) != v || v == 0 {
                    out.push(Inst::Copy(r, self.best(a)));
                    self.set(r, v);
                }
            }
            Inst::Bin(op, r, a, b, loc) => self.bin(out, op, r, a, b, loc),
            Inst::Un(op, r, a) => {
                let (a, x) = (self.best(a), self.get(a));
                let v = self.number(Key::Un(op, x));
                if op == Un::Not {
                    self.says[v as usize] = Says::Not(x);
                    let k = self.known(x).map(|n| 1 - n);
                    self.narrow(v, k.unwrap_or(0), k.unwrap_or(1));
                } else if op.gives_int() {
                    let ((low, high), known) = (self.range[x as usize], self.known(x));
                    let some = low > 0 || high < 0;
                    let (from, to) = match op {
                        Un::LowestBit => known.map_or((0, 64 - some as i64), |n| (n.trailing_zeros() as i64, n.trailing_zeros() as i64)),
                        Un::HighestBit => {
                            let at = |n: i64| 63 - n.leading_zeros() as i64;
                            // Of numbers that aren't negative, a larger one never has a lower highest bit.
                            if low >= 0 { (at(low), at(high)) } else { (known.map_or(some as i64 - 1, at), 63) }
                        }
                        _ => known.map_or((some as i64, 64), |n| (n.count_ones() as i64, n.count_ones() as i64)),
                    };
                    self.narrow(v, from, to);
                }
                self.give(out, r, v, Inst::Un(op, r, a));
            }
            Inst::Len(r, a) => {
                let v = self.len(self.get(a));
                self.give(out, r, v, Inst::Len(r, self.best(a)));
            }
            Inst::Row(..) => unreachable!("borrowed addresses are introduced after optimization"),
            Inst::Item(r, l, i, n, loc) => {
                let (list, index) = (self.get(l), self.get(i));
                let v = self.number(Key::Item(list, index, n));
                let len = self.len(list);
                let sure = self.range[index as usize].0 >= 0 && self.is_less(index, len);
                let (l, i) = (self.best(l), self.best(i));
                self.give(out, r, v, if sure { Inst::KnownItem(r, l, i, n) } else { Inst::Item(r, l, i, n, loc) });
                self.narrow(index, 0, LONGEST);
                self.add_less(index, len);
            }
            Inst::KnownItem(r, l, i, n) => {
                let v = self.number(Key::Item(self.get(l), self.get(i), n));
                self.give(out, r, v, Inst::KnownItem(r, self.best(l), self.best(i), n));
            }
            Inst::Load(r, a, s) => {
                let state = self.state(s);
                let v = self.number(Key::Load(self.get(a), s, state));
                if s.cell == Cell::Byte {
                    self.narrow(v, 0, 255);
                } else if let Some((low, high)) = self.fields.get(a, s) {
                    self.narrow(v, low, high);
                }
                self.give(out, r, v, Inst::Load(r, self.best(a), s));
            }
            Inst::Store(a, s, r) => {
                let (at, v) = (self.get(a), self.get(r));
                let state = self.state(s);
                // Nothing changes if the same value is there already.
                if self.made.get(&Key::Load(at, s, state)) == Some(&v) {
                    return;
                }
                out.push(Inst::Store(self.best(a), s, self.best(r)));
                let state = self.write_spot(s);
                self.made.insert(Key::Load(at, s, state), v);
                // From now on the item holds the list.
                if self.mine.remove(&v) {
                    self.unique.insert(v, self.shares);
                }
            }
            Inst::Call(outs, f, args, site) => {
                // What a function returns can be, or contain, what it was given.
                if self.returns_refs(f) {
                    self.shares += 1;
                    for &a in &args {
                        self.mine.remove(&self.get(a));
                    }
                }
                let mut known = None;
                if let Some(k) = self.known {
                    let now: Vec<Range> = args.iter().map(|&a| self.range[self.get(a) as usize]).collect();
                    join_all(self.found.given.entry(f).or_insert_with(|| vec![NEVER; now.len()]), now);
                    known = k.returns.get(&f).filter(|k| k.len() == outs.len());
                }
                let args = args.into_iter().map(|a| self.best(a)).collect();
                for (k, &r) in outs.iter().enumerate() {
                    let v = self.value();
                    self.range[v as usize] = known.map_or(ANY, |n| n[k]);
                    self.set(r, v);
                }
                out.push(Inst::Call(outs, f, args, site));
            }
            Inst::Runtime(r, name, args, site) => self.runtime(out, r, name, args, site),
            Inst::If(c, x, y) => self.branch(out, c, x, y),
            Inst::Loop(code, at) => self.repeat(out, code, at),
            Inst::Break | Inst::Continue => out.push(i),
            Inst::Given(outs, f, args, site) => {
                let args = args.into_iter().map(|a| self.best(a)).collect();
                for &r in &outs {
                    let v = self.value();
                    self.set(r, v);
                }
                out.push(Inst::Given(outs, f, args, site));
            }
            // These come after this walk.
            Inst::Cores { .. } | Inst::Wide { .. } | Inst::Rounds(..) | Inst::Until(..) | Inst::Spent(..) | Inst::Borrow(..) | Inst::Settle(..) | Inst::Stack { .. } => unreachable!(),
            Inst::Return(v) => {
                if self.known.is_some() {
                    let now: Vec<Range> = v.iter().map(|&r| self.range[self.get(r) as usize]).collect();
                    join_all(self.found.returned.get_or_insert_with(|| vec![NEVER; now.len()]), now);
                }
                out.push(Inst::Return(v.into_iter().map(|r| self.best(r)).collect()));
            }
        }
    }
    fn int(&mut self, n: i64) -> V {
        let v = self.number(Key::Int(n));
        self.range[v as usize] = (n, n);
        v
    }
    fn len(&mut self, list: V) -> V {
        let v = self.number(Key::Len(list));
        let (a, b) = self.range[v as usize];
        // This is always true, so nothing has to forget it.
        self.range[v as usize] = (a.max(0), b.min(LONGEST));
        v
    }

    fn bin(&mut self, out: &mut Vec<Inst>, op: Bin, r: R, a: R, b: R, loc: u32) {
        let (x, y) = (self.get(a), self.get(b));
        let (a, b) = (self.best(a), self.best(b));
        if self.regs[a as usize] {
            let v = self.number(Key::Bin(op, x, y));
            if !self.regs[r as usize] {
                self.narrow(v, 0, 1);
            }
            return self.give(out, r, v, Inst::Bin(op, r, a, b, loc));
        }
        let ((al, ah), (bl, bh)) = (self.range[x as usize], self.range[y as usize]);
        // An earlier look found out that this one can't fail. What it gives is still worth knowing.
        let (op, sure) = match op {
            Bin::AddFast => (Bin::Add, true),
            Bin::SubFast => (Bin::Sub, true),
            Bin::MulFast => (Bin::Mul, true),
            Bin::DivFast => (Bin::Div, true),
            Bin::RemFast => (Bin::Rem, true),
            op => (op, false),
        };
        if matches!(op, Bin::Eq | Bin::Ne | Bin::Lt | Bin::Le | Bin::Gt | Bin::Ge) {
            let less = |a: V, b: V| self.is_less(a, b);
            // Whether a < b and whether a == b, if that is known.
            let lt = if less(x, y) { Some(true) } else if x == y || less(y, x) || al >= bh { Some(false) } else { None };
            let gt = if less(y, x) { Some(true) } else if x == y || less(x, y) || ah <= bl { Some(false) } else { None };
            let eq = if x == y || al == ah && (al, ah) == (bl, bh) { Some(true) } else if lt == Some(true) || gt == Some(true) { Some(false) } else { None };
            let answer = match op {
                Bin::Eq => eq,
                Bin::Ne => eq.map(|e| !e),
                Bin::Lt => lt,
                Bin::Ge => lt.map(|l| !l),
                Bin::Gt => gt,
                _ => gt.map(|g| !g),
            };
            if let Some(yes) = answer {
                let v = self.int(yes as i64);
                return self.give(out, r, v, Inst::Int(r, yes as i64));
            }
            let v = self.number(Key::Bin(op, x, y));
            self.says[v as usize] = Says::Compare(op, x, y);
            self.narrow(v, 0, 1);
            return self.give(out, r, v, Inst::Bin(op, r, a, b, loc));
        }
        // The smallest and the largest result, if every one fits.
        let wide = |f: fn(i128, i128) -> i128| {
            let all = [f(al as i128, bl as i128), f(al as i128, bh as i128), f(ah as i128, bl as i128), f(ah as i128, bh as i128)];
            let (low, high) = (*all.iter().min().unwrap(), *all.iter().max().unwrap());
            (low >= i64::MIN as i128 && high <= i64::MAX as i128).then_some((low as i64, high as i64))
        };
        // Neither backend should have to find out that something always fails.
        let checked = [i64::checked_add, i64::checked_sub, i64::checked_mul, i64::checked_div, i64::checked_rem];
        let by_zero = matches!(op, Bin::Div | Bin::Rem) && (bl, bh) == (0, 0);
        if !sure && (by_zero || al == ah && bl == bh && checked.get(op as usize).is_some_and(|f| f(al, bl).is_none())) {
            let (code, at) = (self.reg(false), self.reg(false));
            out.push(Inst::Int(code, ARITHMETIC));
            out.push(Inst::Int(at, loc as i64));
            out.push(Inst::Runtime(None, "fail", vec![code, at], loc));
        }
        let small = |low: i128, high: i128| (low.max(i64::MIN as i128) as i64, high.min(i64::MAX as i128) as i64);
        let same = |s: &mut Self, out: &mut Vec<Inst>, a: R, v: V| s.give(out, r, v, Inst::Copy(r, a));
        let (key, fast, range) = match op {
            Bin::Add if (al, ah) == (0, 0) => return same(self, out, b, y),
            Bin::Add | Bin::Sub if (bl, bh) == (0, 0) => return same(self, out, a, x),
            Bin::Mul | Bin::Div if (bl, bh) == (1, 1) => return same(self, out, a, x),
            Bin::Mul if (al, ah) == (1, 1) => return same(self, out, b, y),
            Bin::Add => match wide(|a, b| a + b) {
                Some(range) => (Bin::Add, Bin::AddFast, range),
                None => (Bin::Add, Bin::Add, small(al as i128 + bl as i128, ah as i128 + bh as i128)),
            },
            Bin::Sub => match wide(|a, b| a - b) {
                Some(range) => (Bin::Sub, Bin::SubFast, range),
                // A smaller number that isn't negative can always be taken away.
                None if bl >= 0 && self.is_less(y, x) => (Bin::Sub, Bin::SubFast, (1, ah)),
                None => (Bin::Sub, Bin::Sub, small(al as i128 - bh as i128, ah as i128 - bl as i128)),
            },
            Bin::Mul => match wide(|a, b| a * b) {
                Some(range) => (Bin::Mul, Bin::MulFast, range),
                None => (Bin::Mul, Bin::Mul, if al >= 0 && bl >= 0 { (al.saturating_mul(bl), i64::MAX) } else { ANY }),
            },
            Bin::Div | Bin::Rem => {
                let safe = sure || (bl > 0 || bh < 0) && (al > i64::MIN || bl > -1 || bh < -1);
                let range = match op {
                    Bin::Div if bl > 0 => wide(|a, b| a / b.max(1)).map(|(l, h)| if al >= 0 { (l.max(0), h) } else { (l, h) }).unwrap_or(ANY),
                    Bin::Rem if bl >= 0 && bh > 0 => (if al >= 0 { 0 } else { al.max(-(bh - 1)) }, if ah <= 0 { 0 } else { ah.min(bh - 1) }),
                    _ => ANY,
                };
                let power = (bl == bh && bl > 1 && bl.count_ones() == 1 && al >= 0).then_some(bl);
                if let (Some(n), true) = (power, op == Bin::Div && ah < i64::MAX || op == Bin::Rem) {
                    // Not negative, and divided by a power of two.
                    let v = self.number(Key::Bin(op, x, y));
                    self.narrow(v, range.0, range.1);
                    if self.held(v).is_none() {
                        let (op, n) = if op == Bin::Rem { (Bin::And, n - 1) } else { (Bin::Right, n.trailing_zeros() as i64) };
                        let (k, by) = (self.reg(false), self.int(n));
                        self.give(out, k, by, Inst::Int(k, n));
                        return self.give(out, r, v, Inst::Bin(op, r, a, k, loc));
                    }
                    return self.give(out, r, v, Inst::Copy(r, a));
                }
                let fast = if op == Bin::Div { Bin::DivFast } else { Bin::RemFast };
                (op, if safe { fast } else { op }, range)
            }
            Bin::AddWrap if (al, ah) == (0, 0) => return same(self, out, b, y),
            Bin::AddWrap | Bin::SubWrap if (bl, bh) == (0, 0) => return same(self, out, a, x),
            Bin::MulWrap if (bl, bh) == (1, 1) => return same(self, out, a, x),
            Bin::MulWrap if (al, ah) == (1, 1) => return same(self, out, b, y),
            Bin::AddWrap | Bin::SubWrap | Bin::MulWrap => {
                let (range, fast, one): (_, _, fn(i64, i64) -> i64) = match op {
                    Bin::AddWrap => (wide(|a, b| a + b), Bin::AddFast, i64::wrapping_add),
                    Bin::SubWrap => (wide(|a, b| a - b), Bin::SubFast, i64::wrapping_sub),
                    _ => (wide(|a, b| a * b), Bin::MulFast, i64::wrapping_mul),
                };
                match range {
                    // Where every result fits, what is known about ordinary sums helps here too.
                    Some(range) => (op, fast, range),
                    None if (al, bl) == (ah, bh) => (op, op, (one(al, bl), one(al, bl))),
                    None => (op, op, ANY),
                }
            }
            Bin::And if (bl, bh) == (-1, -1) || al >= 0 && bl == bh && bl.count_ones() == bl.trailing_ones() && ah <= bl => return same(self, out, a, x),
            Bin::Or | Bin::Xor | Bin::Left | Bin::Right if (bl, bh) == (0, 0) => return same(self, out, a, x),
            Bin::Or | Bin::Xor if (al, ah) == (0, 0) => return same(self, out, b, y),
            Bin::And | Bin::Or | Bin::Xor | Bin::Left | Bin::Right => {
                // All of the bits that a number up to `n` can have.
                let bits = |n: i64| if n == 0 { 0 } else { i64::MAX >> (n.leading_zeros() - 1) };
                let one = |f: fn(i64, i64) -> i64| Some((f(al, bl), f(al, bl)));
                let range = match op {
                    Bin::And if (al, bl) == (ah, bh) => one(|a, b| a & b),
                    Bin::Or if (al, bl) == (ah, bh) => one(|a, b| a | b),
                    Bin::Xor if (al, bl) == (ah, bh) => one(|a, b| a ^ b),
                    Bin::Left if (al, bl) == (ah, bh) => one(|a, b| a << (b & 63)),
                    Bin::And if al >= 0 && bl >= 0 => Some((0, ah.min(bh))),
                    Bin::And if al >= 0 => Some((0, ah)),
                    Bin::And if bl >= 0 => Some((0, bh)),
                    Bin::Or if al >= 0 && bl >= 0 => Some((al.max(bl), bits(ah | bh))),
                    Bin::Xor if al >= 0 && bl >= 0 => Some((0, bits(ah | bh))),
                    Bin::Left if al >= 0 && bl >= 0 && bh < ah.leading_zeros() as i64 => Some((al << bl, ah << bh)),
                    Bin::Right if bl >= 0 && bh <= 63 => Some((if al >= 0 { al >> bh } else { al >> bl }, if ah >= 0 { ah >> bl } else { ah >> bh })),
                    _ => None,
                };
                (op, op, range.unwrap_or(ANY))
            }
            op => (op, op, ANY),
        };
        let (k1, k2) = if matches!(key, Bin::Add | Bin::Mul | Bin::AddWrap | Bin::MulWrap | Bin::And | Bin::Or | Bin::Xor) && x > y { (y, x) } else { (x, y) };
        let fast = match fast {
            Bin::Add if sure => Bin::AddFast,
            Bin::Sub if sure => Bin::SubFast,
            Bin::Mul if sure => Bin::MulFast,
            fast => fast,
        };
        let v = self.number(Key::Bin(key, k1, k2));
        self.narrow(v, range.0, range.1);
        if self.held(v).is_none() && matches!(fast, Bin::Add | Bin::Sub | Bin::Mul | Bin::Div | Bin::Rem) {
            // It can fail, so it has to run even if only one result is possible.
            out.push(Inst::Bin(fast, r, a, b, loc));
            self.set(r, v);
        } else {
            self.give(out, r, v, Inst::Bin(fast, r, a, b, loc));
        }
        // A sum with something positive is more than the other part.
        if key == Bin::Add {
            for (small, by) in [(x, bl), (y, al)] {
                if by > 0 {
                    self.add_less(small, v);
                }
            }
        }
        if key == Bin::Sub && bl > 0 {
            self.add_less(v, x);
        }
        // A remainder by a length is below that length. If it was zero,
        // the checked remainder above already failed. The lower bound
        // still depends on the sign of the dividend.
        if key == Bin::Rem && bl >= 0 && bh > 0 {
            self.add_less(v, y);
        }
    }

    fn runtime(&mut self, out: &mut Vec<Inst>, r: Option<R>, name: &'static str, args: Vec<R>, site: u32) {
        let vals: Vec<V> = args.iter().map(|&a| self.get(a)).collect();
        let args: Vec<R> = args.iter().map(|&a| self.best(a)).collect();
        if name == "unique" && self.is_unique(vals[0]) {
            let r = r.unwrap();
            return self.inst(Inst::Copy(r, args[0]), out);
        }
        if let (Some(r), true) = (r, SAME_AGAIN.contains(&name)) {
            let v = self.number(Key::Runtime(name, vals));
            if matches!(name, "text_eq" | "slice_eq" | "is_int" | "is_float") {
                self.narrow(v, 0, 1);
            }
            return self.give(out, r, v, Inst::Runtime(Some(r), name, args, site));
        }
        out.push(Inst::Runtime(r, name, args.clone(), site));
        match name {
            "retain" => {
                self.shares += 1;
                self.mine.remove(&vals[0]);
            }
            _ if COPIES.contains(&name) && self.descs.get(&vals[1]).is_none_or(|&l| self.holds_refs(l)) => self.shares += 1,
            "sort_by" | "sort" => self.shares += 1,
            _ => {}
        }
        let Some(r) = r else { return };
        let v = self.value();
        match name {
            "unique" => {
                let len = self.len(vals[0]);
                self.made.insert(Key::Len(v), len);
                self.make_unique(v);
            }
            "empty_list" => {
                let none = self.int(0);
                self.made.insert(Key::Len(v), none);
            }
            "list" => {
                self.made.insert(Key::Len(v), vals[1]);
                self.make_unique(v);
            }
            "reuse" => {
                let len = self.len(vals[0]);
                self.made.insert(Key::Len(v), len);
                self.make_unique(v);
            }
            "shorten" => {
                self.made.insert(Key::Len(v), vals[1]);
                self.make_unique(v);
            }
            "push" => {
                // Exactly one item more than before.
                let before = self.len(vals[0]);
                let (least, most) = self.range[before as usize];
                let len = self.len(v);
                self.range[len as usize] = ((least + 1).min(LONGEST), (most + 1).min(LONGEST));
                self.make_unique(v);
            }
            "insert" | "remove" | "cut" => self.make_unique(v),
            "last" => self.narrow(v, -1, LONGEST),
            _ => {}
        }
        self.set(r, v);
    }
    /// Also what it changes for its caller.
    fn returns_refs(&self, f: usize) -> bool {
        let s = &self.p.signatures[f];
        s.refs.iter().map(|&i| s.params[i].1).chain([s.ret]).any(|t| self.p.types.slots(t).iter().any(|s| s.is_ref()))
    }
    fn holds_refs(&self, list: u32) -> bool {
        self.p.types.slots(self.p.types.item(list)).iter().any(|s| s.is_ref())
    }

    // ---- Branches and loops ----

    /// Runs `f` for a part that may not run, and then goes back to before it. Returns the
    /// code, and what the registers in `watch` and memory were at its end.
    fn aside(&mut self, watch: &[R], f: impl FnOnce(&mut Self) -> Vec<Inst>) -> (Vec<Inst>, Vec<(V, Range)>, Map<Spot, u32>) {
        let facts = self.facts.len();
        let before = std::mem::take(&mut self.changed);
        let old = self.memory.clone();
        let code = f(self);
        let last = watch.iter().map(|&r| (self.get(r), self.range[self.get(r) as usize])).collect();
        let memory = std::mem::replace(&mut self.memory, old);
        self.forget_from(facts);
        for (r, v) in std::mem::replace(&mut self.changed, before).into_iter().rev() {
            self.now[r as usize] = v;
        }
        (code, last, memory)
    }
    fn branch(&mut self, out: &mut Vec<Inst>, c: R, x: Vec<Inst>, y: Vec<Inst>) {
        let cond = self.get(c);
        if let Some(n) = self.known(cond) {
            for i in if n != 0 { x } else { y } {
                self.inst(i, out);
                if leaves(out) {
                    break;
                }
            }
            return;
        }
        let c = self.best(c);
        // If one branch leaves, what the other one finds out is still true afterwards.
        if leaves(&x) || leaves(&y) {
            let first = leaves(&x);
            let (gone, stays) = if first { (x, y) } else { (y, x) };
            let (gone, ..) = self.aside(&[], |o| {
                o.assume(cond, first);
                o.block(gone)
            });
            self.assume(cond, !first);
            let stays = self.block(stays);
            out.push(if first { Inst::If(c, gone, stays) } else { Inst::If(c, stays, gone) });
            return;
        }
        let mut watch = written(&x);
        watch.extend(written(&y));
        watch.sort_unstable();
        watch.dedup();
        let (x, xs, mx) = self.aside(&watch, |o| {
            o.assume(cond, true);
            o.block(x)
        });
        let (y, ys, my) = self.aside(&watch, |o| {
            o.assume(cond, false);
            o.block(y)
        });
        out.push(Inst::If(c, x, y));
        for (s, state) in mx.into_iter().chain(my) {
            if self.state(s) != state {
                self.write_spot(s);
            }
        }
        for ((r, (vx, rx)), (vy, ry)) in watch.into_iter().zip(xs).zip(ys) {
            let v = if vx == vy {
                vx
            } else if self.regs[r as usize] || vx == 0 || vy == 0 {
                self.value()
            } else if (rx, ry) == ((1, 1), (0, 0)) {
                cond
            } else {
                let v = self.value();
                self.range[v as usize] = (rx.0.min(ry.0), rx.1.max(ry.1));
                self.says[v as usize] = match (rx, ry) {
                    ((0, 0), (1, 1)) => Says::Not(cond),
                    (_, (0, 0)) if (0, 1) == self.range[v as usize] => Says::Both(cond, vx),
                    ((1, 1), _) if (0, 1) == self.range[v as usize] => Says::Either(cond, vy),
                    _ => Says::Nothing,
                };
                v
            };
            self.put(r, v);
        }
    }

    /// Repeat a side-effect-free loop condition in fresh registers before the loop.
    /// A call or an operation that can fail stays in the loop.
    fn entry(&mut self, out: &mut Vec<Inst>, code: &[Inst]) -> Option<R> {
        let at = code.iter().position(|i| !matches!(i, Inst::Int(..) | Inst::Len(..) | Inst::Copy(..)
            | Inst::Bin(Bin::Lt | Bin::Le | Bin::Gt | Bin::Ge | Bin::Eq | Bin::Ne | Bin::Sub, ..)))?;
        let Inst::If(c, yes, no) = &code[at] else { return None };
        if !yes.is_empty() || !matches!(no[..], [Inst::Break]) {
            return None;
        }
        let mut names = Map::default();
        for mut i in code[..at].iter().cloned() {
            registers(&mut i, &mut |r, written| {
                if written {
                    names.insert(*r, self.reg(self.regs[*r as usize]));
                }
                *r = names.get(r).copied().unwrap_or(*r);
            });
            // A fixed border such as side - 1. Never bring a possible
            // overflow forward past the script's check of its step budget.
            if let Inst::Bin(Bin::Sub, _, a, b, _) = i {
                self.known(self.get(a))?.checked_sub(self.known(self.get(b))?)?;
            }
            self.inst(i, out);
        }
        Some(names.get(c).copied().unwrap_or(*c))
    }

    fn repeat(&mut self, out: &mut Vec<Inst>, code: Vec<Inst>, at: Option<u32>) {
        let watch = written(&code);
        let mut defs: Map<R, Vec<Def>> = Map::default();
        let mut spots: HashSet<Spot, BuildHasherDefault<Mix>> = HashSet::default();
        each(&code, &mut |i| {
            let (r, def) = match *i {
                Inst::Int(r, n) => (r, Def::Int(n)),
                Inst::Desc(r, l) => (r, Def::Desc(l)),
                Inst::Copy(r, a) => (r, Def::Copy(a)),
                Inst::Bin(Bin::Add | Bin::AddFast, r, a, b, _) => (r, Def::Add(a, b)),
                Inst::Bin(Bin::Sub | Bin::SubFast, r, a, b, _) => (r, Def::Sub(a, b)),
                Inst::Bin(Bin::Lt, r, a, b, _) | Inst::Bin(Bin::Gt, r, b, a, _) => (r, Def::Less(a, b, false)),
                Inst::Bin(Bin::Le, r, a, b, _) | Inst::Bin(Bin::Ge, r, b, a, _) => (r, Def::Less(a, b, true)),
                Inst::Len(r, _) => (r, Def::Len),
                Inst::Load(r, ..) => (r, Def::Load),
                Inst::Runtime(Some(r), "unique", ref v, _) => (r, Def::Unique(v[0])),
                Inst::Runtime(Some(r), "push", ref v, _) => (r, Def::Push(v[0])),
                Inst::Runtime(Some(r), "remove" | "shorten", ref v, _) => (r, Def::Remove(v[0])),
                Inst::Store(_, s, _) => {
                    spots.insert(s);
                    return;
                }
                ref i => return registers(&mut cores::shallow(i), &mut |r, w| if w { defs.entry(*r).or_default().push(Def::Other) }),
            };
            defs.entry(r).or_default().push(def);
        });
        // Where a round reads something before it writes it, that can still be from before the loop.
        for r in Early::reads(&code, self.regs.len()) {
            defs.entry(r).and_modify(|d| d.push(Def::Before));
        }

        // A list that is only changed in place stays the same list, once nothing else holds it.
        let mut stable: Vec<R> = vec![];
        let mut shorter = vec![];
        for &r in &watch {
            if self.get(r) == 0 {
                continue;
            }
            let one = |a: R| defs.get(&a).filter(|d| d.len() == 1).map(|d| d[0]);
            let owned = |u| matches!(one(u), Some(Def::Unique(l)) if l == r);
            let same = |d: &Def| matches!(d, Def::Copy(u) if owned(*u));
            let remove = |d: &Def| matches!(d, Def::Copy(t) if matches!(one(*t), Some(Def::Remove(u)) if owned(u)));
            if in_loop(&defs[&r]).all(same) {
                stable.push(r);
            } else if in_loop(&defs[&r]).all(|d| same(d) || remove(d)) && self.shortens(&code, r, &defs) {
                stable.push(r);
                shorter.push(r);
            }
        }
        let shares = self.sharing(&code, &defs, &mut stable);
        // Those that hold other lists come first, since copying one shares what is in it.
        let order = |r: &R| !first_unique(&code, *r).is_some_and(|d| self.desc_of(d, &defs).is_none_or(|l| self.holds_refs(l)));
        stable.sort_by_key(order);
        let mut entry = None;
        let mut guarded = vec![];
        stable.retain(|&r| {
            // Removing an item keeps the list unique, but its length and items can
            // change. Give it a fresh value number on the way in and out of the loop.
            let shrinks = shorter.contains(&r);
            if self.is_unique(self.get(r)) {
                if shrinks {
                    guarded.push(r);
                }
                return !shrinks;
            }
            let Some(d) = first_unique(&code, r).filter(|_| shrinks || always_unique(&code, r)) else { return false };
            let Some(l) = self.desc_of(d, &defs) else { return false };
            let Some(c) = *entry.get_or_insert_with(|| self.entry(out, &code)) else { return false };
            if self.known(self.get(c)) == Some(0) {
                return false;
            }
            let (d, u) = (self.reg(false), self.reg(false));
            self.inst(Inst::Desc(d, l), out);
            let make = vec![Inst::Runtime(Some(u), "unique", vec![r, d], NO_CALL), Inst::Copy(r, u)];
            // Both the untouched and the copied list still have the length
            // that the entry test just read.
            let len = self.len(self.get(r));
            self.branch(out, c, make, vec![]);
            self.made.insert(Key::Len(self.get(r)), len);
            guarded.push(r);
            !shrinks
        });
        let mut outside = vec![];
        let kept: Vec<R> = stable.into_iter().filter(|&r| guarded.contains(&r) || self.is_unique(self.get(r))).collect();
        if shares {
            self.shares += 1;
        }

        for &r in &watch {
            if let Some(n) = self.seen.get_mut(r as usize) {
                outside.push((r, std::mem::replace(n, NEVER)));
            }
        }
        let mut limits = self.limits(&code, &watch, &defs);
        let enter = |o: &mut Self, limits: &[(Range, Range)]| {
            for &s in &spots {
                o.write_spot(s);
            }
            for (&r, &(range, length)) in watch.iter().zip(limits) {
                if !kept.contains(&r) {
                    let v = o.value();
                    o.range[v as usize] = range;
                    o.put(r, v);
                    if length != LENGTH {
                        let n = o.len(v);
                        o.range[n as usize] = length;
                    }
                }
            }
        };
        for again in [false, true] {
            let before = self.known.map(|_| self.found.clone());
            let (new, ..) = self.aside(&[], |o| {
                enter(o, &limits);
                // Only the loop body knows the entry test succeeded.
                for &r in &guarded {
                    o.make_unique(o.get(r));
                }
                o.neighbors(code.clone(), at)
            });
            // All that the first look found out is true, so it can set limits for the second one.
            let size = size(&code);
            if let Some(before) = before.filter(|_| !again && size <= self.left) {
                let better = self.limits(&code, &watch, &defs);
                if better.iter().zip(&limits).any(|(a, b)| a.0.0 > b.0.0 || a.0.1 < b.0.1 || a.1.0 > b.1.0 || a.1.1 < b.1.1) {
                    self.left -= size;
                    self.found = before;
                    for &r in &watch {
                        if let Some(n) = self.seen.get_mut(r as usize) {
                            *n = NEVER;
                        }
                    }
                    limits = better;
                    continue;
                }
            }
            out.extend(new);
            break;
        }
        for (r, n) in outside {
            join(&mut self.seen[r as usize], n);
        }
        // A loop that ends has added something in each round that it had to do.
        let least: Vec<i64> = watch.iter().zip(&limits).map(|(&r, l)| self.added_items(&code, r, l.1, &defs)).collect();
        enter(self, &limits);
        for (&r, least) in watch.iter().zip(least).filter(|l| l.1 > 0 && !kept.contains(l.0)) {
            let n = self.len(self.get(r)) as usize;
            self.range[n].0 = self.range[n].0.max(least).min(self.range[n].1);
        }
    }
    /// The numbers that each of these registers can have when a round begins, and how long a list in it can be.
    fn limits(&self, code: &[Inst], watch: &[R], defs: &Map<R, Vec<Def>>) -> Vec<(Range, Range)> {
        let rounds = self.rounds(code, defs);
        let mut nested = Map::default();
        if rounds.is_some() {
            self.nested_writes(code, 1, defs, &mut nested);
        }
        watch.iter().map(|&r| {
            if self.regs[r as usize] {
                return (ANY, LENGTH);
            }
            let times = rounds.and_then(|n| n.checked_mul(nested.get(&r).copied().unwrap_or(1)));
            (self.bounds(r, defs, times), self.lengths(r, defs, times).unwrap_or(LENGTH))
        }).collect()
    }
    /// How long the list in `r` is at least and at most when a round begins, if a loop only adds items to it.
    fn lengths(&self, r: R, defs: &Map<R, Vec<Def>>, times: Option<i128>) -> Option<Range> {
        let &before = self.made.get(&Key::Len(self.get(r))).filter(|_| self.known.is_some())?;
        let (mut pushes, mut removes) = (0, false);
        for d in in_loop(&defs[&r]) {
            let Def::Copy(mut a) = *d else { return None };
            for depth in 0.. {
                if a == r {
                    break;
                }
                let Some(&[Def::Copy(b) | Def::Unique(b) | Def::Push(b) | Def::Remove(b)]) = defs.get(&a).map(|d| &d[..]) else { return None };
                pushes += matches!(defs[&a][0], Def::Push(_)) as i128;
                removes |= matches!(defs[&a][0], Def::Remove(_));
                a = b;
                if depth == 8 {
                    return None;
                }
            }
        }
        let before = self.range[before as usize];
        // What is added can be added to what the list was before, if something kept that.
        let least = if removes { 0 } else { before.0.max(0) };
        let most = times.and_then(|n| n.checked_mul(pushes)?.checked_add(before.1 as i128)).map_or(LONGEST, |n| n.min(LONGEST as i128) as i64);
        Some((least, most))
    }
    /// How long the list in `r` is at least after the loop, or 0. `length` is what it can be when a round begins.
    fn added_items(&self, code: &[Inst], r: R, length: Range, defs: &Map<R, Vec<Def>>) -> i64 {
        if self.regs[r as usize] || length == LENGTH {
            return 0;
        }
        let Some(&before) = self.made.get(&Key::Len(self.get(r))) else { return 0 };
        let Some(items @ 1..) = self.grows(after_condition(code), r, defs) else { return 0 };
        // What its counter starts from is still known here.
        let rounds = self.rounds_at_least(code, |i| (self.get(i) != 0).then(|| self.range[self.get(i) as usize].1), defs);
        let all = rounds.saturating_mul(items).saturating_add(self.range[before as usize].0.max(0) as i128);
        all.min(length.1 as i128) as i64
    }
    /// How many items the code adds at least to the list in `r` on every way to its end, or None if the list can also lose some.
    fn grows(&self, code: &[Inst], r: R, defs: &Map<R, Vec<Def>>) -> Option<i128> {
        // How many items more than the list a copy of it has, and the most that a number can be that is set right here.
        let (mut copies, mut numbers) = (Map::<R, i128>::default(), Map::<R, i64>::default());
        // After something that can go to the next round or leave, nothing is sure to happen.
        let (mut all, mut sure) = (0i128, true);
        for i in code {
            let (to, from, more) = match *i {
                Inst::Copy(x, y) => {
                    let n = numbers.get(&y).copied().or_else(|| defs.get(&y).is_none().then(|| self.range[self.get(y) as usize].1).filter(|_| self.get(y) != 0));
                    match n {
                        Some(n) => numbers.insert(x, n),
                        None => numbers.remove(&x),
                    };
                    (x, y, 0)
                }
                Inst::Runtime(Some(x), "unique", ref v, _) => (x, v[0], 0),
                Inst::Runtime(Some(x), "push", ref v, _) => (x, v[0], 1),
                ref i => {
                    let inside = match i {
                        Inst::If(_, x, y) => {
                            let (a, b) = (self.grows(x, r, defs)?, self.grows(y, r, defs)?);
                            if leaves_round(x) || leaves_round(y) {
                                sure = false;
                            }
                            a.min(b)
                        }
                        Inst::Loop(x, _) => self.grows(after_condition(x), r, defs)?.saturating_mul(self.rounds_at_least(x, |i| numbers.get(&i).copied(), defs)),
                        Inst::Break | Inst::Continue => {
                            sure = false;
                            0
                        }
                        _ => 0,
                    };
                    let nested = matches!(i, Inst::If(..) | Inst::Loop(..));
                    let mut writes = vec![];
                    if nested {
                        writes = written(std::slice::from_ref(i));
                    } else {
                        registers(&mut cores::shallow(i), &mut |x, w| if w { writes.push(*x) });
                    }
                    for x in writes {
                        if x == r {
                            if !nested {
                                return None;
                            }
                            copies.clear();
                        }
                        copies.remove(&x);
                        numbers.remove(&x);
                    }
                    if let Inst::Int(x, n) = *i {
                        numbers.insert(x, n);
                    }
                    if sure {
                        all = all.saturating_add(inside);
                    }
                    continue;
                }
            };
            if !matches!(i, Inst::Copy(..)) {
                numbers.remove(&to);
            }
            let n = if from == r { Some(more) } else { copies.get(&from).map(|n| n + more) };
            if to == r {
                // Anything else can be shorter, such as what the list was some time ago.
                let n = n?;
                if sure {
                    all = all.saturating_add(n);
                }
                copies.clear();
            } else if let Some(n) = n {
                copies.insert(to, n);
            } else {
                copies.remove(&to);
            }
        }
        Some(all)
    }
    /// How many rounds the loop does at least before its condition ends it, as nothing else can. `first` says the most that a counter can start from.
    fn rounds_at_least(&self, code: &[Inst], first: impl Fn(R) -> Option<i64>, defs: &Map<R, Vec<Def>>) -> i128 {
        self.sure_rounds(code, first, defs).unwrap_or(0)
    }
    /// Whether each round works out anew what `added` follows from `a` to `i`. What is from before the loop can be from a much larger `i`.
    fn steps_in(&self, code: &[Inst], a: R, i: R, defs: &Map<R, Vec<Def>>, depth: u32) -> bool {
        a == i || depth < 8 && writes_to(code, a) && match defs.get(&a).map(|d| &d[..]) {
            Some(&[Def::Copy(b) | Def::Sub(b, _)]) => self.steps_in(code, b, i, defs, depth + 1),
            Some(&[Def::Add(x, y)]) => self.steps_in(code, if self.added(x, i, defs, depth + 1).is_some() { x } else { y }, i, defs, depth + 1),
            _ => false,
        }
    }
    fn sure_rounds(&self, code: &[Inst], first: impl Fn(R) -> Option<i64>, defs: &Map<R, Vec<Def>>) -> Option<i128> {
        let start = code.iter().position(|i| !matches!(i, Inst::Int(..) | Inst::Len(..) | Inst::Bin(..)))?;
        let Inst::If(c, yes, no) = &code[start] else { return None };
        let Some(&[Def::Less(i, end, equal)]) = defs.get(c).map(|d| &d[..]) else { return None };
        if !yes.is_empty() || !matches!(no[..], [Inst::Break]) || !writes_to(&code[..start], *c) || code[start + 1..].iter().any(breaks) {
            return None;
        }
        // The lowest that it can ever be, also if the loop changes it.
        let end = match defs.get(&end).map(|d| &d[..]) {
            None if self.get(end) != 0 => self.range[self.get(end) as usize].0,
            Some(_) if let Some(n) = self.all_numbers(end, defs) => n.0,
            Some(&[Def::Int(n)]) => n,
            _ => return None,
        };
        // At most one step in each round, and none in a loop inside of it.
        let mut step = None;
        let mut writes = 0;
        each(code, &mut |x| registers(&mut cores::shallow(x), &mut |r, w| writes += (w && *r == i) as u32));
        outside_loops(code, &mut |x| if let Inst::Copy(r, a) = x { if *r == i { step = Some(*a) } });
        let step = step.filter(|&a| writes == 1 && self.steps_in(code, a, i, defs, 0))?;
        let most = self.added(step, i, defs, 0)?.1.max(1);
        let way = end as i128 + equal as i128 - first(i)? as i128;
        Some(if way > 0 { (way + most - 1) / most } else { 0 })
    }
    /// How often a write can happen per round of the outer loop, for those in loops inside of it.
    fn nested_writes(&self, code: &[Inst], times: i128, defs: &Map<R, Vec<Def>>, nested: &mut Map<R, i128>) {
        for i in code {
            match i {
                Inst::Loop(x, _) => {
                    let times = self.known.and_then(|_| self.rounds(x, defs)).and_then(|n| n.checked_mul(times)).unwrap_or(i128::MAX);
                    // The loop around this one can write to the same register, so one that never runs counts as well.
                    let times = times.max(1);
                    for r in written(x) {
                        let n = nested.entry(r).or_insert(0);
                        *n = times.max(*n);
                    }
                    self.nested_writes(x, times, defs, nested);
                }
                Inst::If(_, x, y) => {
                    self.nested_writes(x, times, defs, nested);
                    self.nested_writes(y, times, defs, nested);
                }
                _ => {}
            }
        }
    }
    /// A loop that updates or removes a plain item on every round. Only the
    /// entry test can break out, and nothing in the loop can keep a copy.
    fn shortens(&self, code: &[Inst], r: R, defs: &Map<R, Vec<Def>>) -> bool {
        let (mut exits, mut plain) = (0, true);
        each(code, &mut |i| match i {
            Inst::Break => exits += 1,
            Inst::Runtime(_, "unique", v, _) => plain &= self.desc_of(v[1], defs).is_some_and(|l| !self.holds_refs(l)),
            Inst::Runtime(_, "remove" | "shorten" | "last", ..) => {}
            Inst::Store(_, s, _) => plain &= !self.holds_refs(s.list),
            Inst::Runtime(..) | Inst::Given(..) | Inst::Call(..) | Inst::Loop(..) | Inst::Continue | Inst::Return(_) => plain = false,
            _ => {}
        });
        plain && exits == 1 && (always_unique(code, r) || code.iter().any(|i| {
            matches!(i, Inst::If(_, a, b) if always_unique(a, r) && always_unique(b, r))
        }))
    }
    fn desc_of(&self, d: R, defs: &Map<R, Vec<Def>>) -> Option<u32> {
        match defs.get(&d).map(|d| &d[..]) {
            Some(&[Def::Desc(l)]) => Some(l),
            Some(_) => None,
            None => self.descs.get(&self.get(d)).copied(),
        }
    }
    /// Forgets that lists are unique if a loop shares them, and takes them out of `stable`.
    /// Returns whether it could share a list that is an item of another one.
    fn sharing(&mut self, code: &[Inst], defs: &Map<R, Vec<Def>>, stable: &mut Vec<R>) -> bool {
        let mut shares = false;
        let mut held = vec![];
        each(code, &mut |i| match i {
            Inst::Runtime(_, "retain", v, _) => {
                shares = true;
                held.push(v[0]);
            }
            Inst::Runtime(_, "sort_by" | "sort", _, _) => shares = true,
            Inst::Runtime(_, name, v, _) if COPIES.contains(name) => {
                shares |= !stable.contains(&v[0]) && self.desc_of(v[1], defs).is_none_or(|l| self.holds_refs(l));
            }
            Inst::Call(_, f, args, _) if self.returns_refs(*f) => {
                shares = true;
                held.extend(args);
            }
            Inst::Store(_, _, r) if !self.regs[*r as usize] => held.push(*r),
            _ => {}
        });
        for mut r in held {
            // Follow copies to where the value comes from.
            for _ in 0..16 {
                match defs.get(&r).map(|d| &d[..]) {
                    Some(&[Def::Copy(a) | Def::Unique(a)]) => r = a,
                    _ => break,
                }
            }
            if !matches!(defs.get(&r).map(|d| &d[..]), Some([Def::Load])) {
                stable.retain(|&s| s != r);
                self.mine.remove(&self.get(r));
            }
        }
        shares
    }
    /// All numbers that the loop writes to `r`, if it was looked at before and nothing from before the loop is read.
    fn all_numbers(&self, r: R, defs: &Map<R, Vec<Def>>) -> Option<Range> {
        let &n = self.seen.get(r as usize).filter(|n| n.0 <= n.1)?;
        (!defs.get(&r)?.iter().any(|d| matches!(d, Def::Before))).then_some(n)
    }
    /// What is added to `r` to get `a`, in a loop.
    fn added(&self, a: R, r: R, defs: &Map<R, Vec<Def>>, depth: u32) -> Option<(i128, i128)> {
        // The smallest and the largest number that a register can add.
        fn step(o: &Opt, r: R, defs: &Map<R, Vec<Def>>, depth: u32) -> (i128, i128) {
            let (low, high) = match defs.get(&r).map(|d| &d[..]) {
                Some(_) if let Some(n) = o.all_numbers(r, defs) => n,
                None => o.range[o.get(r) as usize],
                Some(&[Def::Int(n)]) => (n, n),
                Some(&[Def::Copy(a)]) if depth < 8 => return step(o, a, defs, depth + 1),
                _ => ANY,
            };
            (low as i128, high as i128)
        }
        if a == r {
            return Some((0, 0));
        }
        if depth == 8 {
            return None;
        }
        let more = |x: R, by: (i128, i128)| self.added(x, r, defs, depth + 1).map(|(l, h)| (l + by.0, h + by.1));
        match defs.get(&a).map(|d| &d[..]) {
            Some(&[Def::Copy(b)]) => more(b, (0, 0)),
            Some(&[Def::Add(x, y)]) => more(x, step(self, y, defs, 0)).or_else(|| more(y, step(self, x, defs, 0))),
            Some(&[Def::Sub(x, y)]) => {
                let (l, h) = step(self, y, defs, 0);
                more(x, (-h, -l))
            }
            _ => None,
        }
    }
    /// How many rounds a loop can start at most: each one begins with `if (i < end)`, and each one that ends adds to `i`.
    fn rounds(&self, code: &[Inst], defs: &Map<R, Vec<Def>>) -> Option<i128> {
        // The condition runs once more when it fails. A Copy here can write
        // back a ref argument, so only allow computations of temporaries.
        let start = code.iter().position(|i| !matches!(i, Inst::Int(..) | Inst::Len(..) | Inst::Bin(..)))?;
        let Inst::If(c, yes, no) = &code[start] else { return None };
        let Some(&[Def::Less(i, end, equal)]) = defs.get(c).map(|d| &d[..]) else { return None };
        // `defs` can be those of a loop around this one, and a condition from out there is never asked again.
        if !yes.is_empty() || !matches!(no[..], [Inst::Break]) || !writes_to(&code[..start], *c) {
            return None;
        }
        let end = match defs.get(&end).map(|d| &d[..]) {
            None => self.range[self.get(end) as usize].1,
            Some(_) if let Some(n) = self.all_numbers(end, defs) => n.1,
            Some(&[Def::Int(n)]) => n,
            Some(&[Def::Len]) => LONGEST,
            _ => return None,
        };
        // Only one place in the loop changes `i`, or a second one could take back what the first added.
        let mut writes = 0;
        each(code, &mut |x| registers(&mut cores::shallow(x), &mut |r, w| writes += (w && *r == i) as u32));
        if writes != 1 {
            return None;
        }
        // Where it starts. A loop in this one can start many times, each time from what another place wrote.
        let defs_of_i = defs.get(&i)?;
        let mut first = if self.get(i) != 0 { self.range[self.get(i) as usize].0 } else { i64::MAX };
        if in_loop(defs_of_i).count() == 1 {
            if self.get(i) == 0 {
                return None;
            }
        } else {
            if self.get(i) == 0 && defs_of_i.iter().any(|d| matches!(d, Def::Before)) {
                return None;
            }
            for d in in_loop(defs_of_i) {
                first = first.min(match *d {
                    Def::Int(n) => n,
                    Def::Copy(a) if self.added(a, i, defs, 0).is_some_and(|a| a.0 >= 0) => continue,
                    Def::Copy(a) => match (defs.get(&a).map(|d| &d[..]), self.all_numbers(a, defs)) {
                        (None, _) => self.range[self.get(a) as usize].0,
                        (_, Some(n)) => n.0,
                        (Some(&[Def::Int(n)]), _) => n,
                        _ => return None,
                    },
                    _ => return None,
                });
            }
        }
        // It has to run in each round that ends, and start from what `i` is in that round.
        for x in &code[start + 1..] {
            match x {
                Inst::Copy(r, a) if *r == i && made_in(code, *a, i, defs, 0) && self.added(*a, i, defs, 0).is_some_and(|a| a.0 >= 1) => {
                    return Some((end as i128 + equal as i128 - first as i128).max(0));
                }
                x if continues(x) => return None,
                _ => {}
            }
        }
        None
    }
    /// Each write outside nested loops runs at most once per round. Include
    /// zero for skipped writes and sum each direction separately, so even a
    /// partial round (break, continue or an untaken branch) is covered.
    fn bounds(&self, r: R, defs: &Map<R, Vec<Def>>, rounds: Option<i128>) -> Range {
        let (low, high) = if self.get(r) == 0 { return ANY } else { self.range[self.get(r) as usize] };
        let (mut down, mut up) = (0i128, 0i128);
        for d in in_loop(&defs[&r]) {
            let Def::Copy(a) = *d else { return ANY };
            let Some((l, h)) = self.added(a, r, defs, 0) else { return ANY };
            down += l.min(0);
            up += h.max(0);
        }
        let mut range = (if down == 0 { low } else { i64::MIN }, if up == 0 { high } else { i64::MAX });
        if let Some(rounds) = rounds {
            let down = down.saturating_mul(rounds);
            let up = up.saturating_mul(rounds);
            // Several cores each start from 0, so what is added has to fit by itself too.
            let most = i64::MAX as i128 / 2;
            if down >= -most && low as i128 + down > i64::MIN as i128 {
                range.0 = range.0.max((low as i128 + down) as i64);
            }
            if up <= most && high as i128 + up < i64::MAX as i128 {
                range.1 = range.1.min((high as i128 + up) as i64);
            }
        }
        range
    }
}

/// Whether the code can leave the loop that it is in before its condition does. What leaves the function never gets to what comes after the loop.
fn breaks(i: &Inst) -> bool {
    match i {
        Inst::Break => true,
        Inst::If(_, x, y) => x.iter().chain(y).any(breaks),
        _ => false,
    }
}
/// What a round does once the condition of its loop is true. Only such rounds are counted.
fn after_condition(code: &[Inst]) -> &[Inst] {
    match code.iter().position(|i| !matches!(i, Inst::Int(..) | Inst::Len(..) | Inst::Bin(..))) {
        Some(at) if matches!(&code[at], Inst::If(_, yes, no) if yes.is_empty() && matches!(no[..], [Inst::Break])) => &code[at + 1..],
        _ => code,
    }
}
fn leaves_round(code: &[Inst]) -> bool {
    code.iter().any(|i| breaks(i) || continues(i))
}
/// Calls `f` with each instruction that a round of the loop runs at most once.
fn outside_loops(code: &[Inst], f: &mut impl FnMut(&Inst)) {
    for i in code {
        f(i);
        if let Inst::If(_, x, y) = i {
            outside_loops(x, f);
            outside_loops(y, f);
        }
    }
}
/// Whether the code, or what is nested in it, writes to `r`.
pub(crate) fn writes_to(code: &[Inst], r: R) -> bool {
    let mut found = false;
    each(code, &mut |i| registers(&mut cores::shallow(i), &mut |x, write| found |= write && *x == r));
    found
}
/// Whether the loop works out `a` from `i` in each round anew.
fn made_in(code: &[Inst], a: R, i: R, defs: &Map<R, Vec<Def>>, depth: u32) -> bool {
    a == i || depth < 8 && writes_to(code, a) && match defs.get(&a).map(|d| &d[..]) {
        Some(&[Def::Copy(b) | Def::Sub(b, _)]) => made_in(code, b, i, defs, depth + 1),
        // Either of them can be what is added.
        Some(&[Def::Add(x, y)]) => made_in(code, x, i, defs, depth + 1) || made_in(code, y, i, defs, depth + 1),
        _ => false,
    }
}
/// Whether the code can go to the next round of the loop that it is in.
fn continues(i: &Inst) -> bool {
    match i {
        Inst::Continue => true,
        Inst::If(_, x, y) => x.iter().chain(y).any(continues),
        _ => false,
    }
}
/// Finds what a round of a loop can read before it writes it.
struct Early {
    /// What has been written for sure, also in order.
    done: Vec<bool>,
    order: Vec<R>,
    early: HashSet<R>,
}
impl Early {
    fn reads(code: &[Inst], regs: usize) -> HashSet<R> {
        let mut e = Early { done: vec![false; regs], order: vec![], early: HashSet::new() };
        e.block(code);
        e.early
    }
    fn write(&mut self, r: R) {
        if !std::mem::replace(&mut self.done[r as usize], true) {
            self.order.push(r);
        }
    }
    /// Goes through code that may not run. Returns what it writes, or nothing if it leaves.
    fn aside(&mut self, code: &[Inst]) -> Option<Vec<R>> {
        let from = self.order.len();
        let leaves = self.block(code);
        let new = self.order.split_off(from);
        new.iter().for_each(|&r| self.done[r as usize] = false);
        (!leaves).then_some(new)
    }
    /// Returns whether the code always leaves the round.
    fn block(&mut self, code: &[Inst]) -> bool {
        for i in code {
            registers(&mut cores::shallow(i), &mut |r, w| {
                if w {
                    self.write(*r);
                } else if !self.done[*r as usize] {
                    self.early.insert(*r);
                }
            });
            match i {
                Inst::If(_, x, y) => match (self.aside(x), self.aside(y)) {
                    (None, None) => return true,
                    (Some(x), None) | (None, Some(x)) => x.into_iter().for_each(|r| self.write(r)),
                    (Some(x), Some(y)) => {
                        let y: HashSet<R> = y.into_iter().collect();
                        x.into_iter().filter(|r| y.contains(r)).for_each(|r| self.write(r));
                    }
                },
                Inst::Loop(x, _) => drop(self.aside(x)),
                Inst::Break | Inst::Continue | Inst::Return(_) => return true,
                _ => {}
            }
        }
        false
    }
}

/// The registers that the code writes.
pub fn written(code: &[Inst]) -> Vec<R> {
    let mut v = vec![];
    each(code, &mut |i| match i {
        Inst::Int(r, _) | Inst::Float(r, _) | Inst::Text(r, _) | Inst::Table(r, ..) | Inst::Desc(r, _) | Inst::Copy(r, _) | Inst::Un(_, r, _) | Inst::Load(r, ..)
        | Inst::Len(r, _) | Inst::Bin(_, r, ..) | Inst::Item(r, ..) | Inst::Row(r, ..) | Inst::KnownItem(r, ..) | Inst::Runtime(Some(r), ..) | Inst::Stack { r, .. } => v.push(*r),
        Inst::Call(outs, ..) | Inst::Given(outs, ..) => v.extend(outs),
        Inst::Wide { i, .. } => v.push(*i),
        _ => {}
    });
    v.sort_unstable();
    v.dedup();
    v
}
/// The register with the description of the list that is made unique in `r`.
fn first_unique(code: &[Inst], r: R) -> Option<R> {
    let mut found = None;
    each(code, &mut |i| match i {
        Inst::Runtime(_, "unique", v, _) if v[0] == r && found.is_none() => found = Some(v[1]),
        _ => {}
    });
    found
}
/// An inner loop might never start, even if the outer loop does.
fn always_unique(code: &[Inst], r: R) -> bool {
    code.iter().any(|i| match i {
        Inst::Runtime(_, "unique", v, _) => v[0] == r,
        // A unit may move or respawn. Either way, it gets written.
        Inst::If(_, x, y) => always_unique(x, r) && always_unique(y, r),
        _ => false,
    })
}

#[test]
fn recursion_borrows_the_input_of_a_match() {
    let mut project = crate::project::Project::open("", false);
    project.add("tree", "enum Tree { Leaf(int), Fork(Tree, Tree) }
        function totalTree(t: Tree): int { return match (t) { Leaf(n) => n, Fork(a, b) => totalTree(a) + totalTree(b) } }");
    project.checked(|p| {
        let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == "totalTree").unwrap();
        let b = crate::ir::Lower::func(p, &mut Default::default(), i);
        each(&b.code, &mut |i| assert!(!matches!(i, Inst::Runtime(_, "retain" | "release", ..))));
    }).unwrap();
}

#[test]
fn recursion_inlines_one_level_only_outside_a_script() {
    let mut project = crate::project::Project::open("", false);
    project.add("count", "function countPaths(n: int): int { return n < 2 ? n : countPaths(n - 1) + countPaths(n - 2) }");
    project.checked(|p| {
        let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == "countPaths").unwrap();
        for (share, expected) in [(false, 2), (true, 4)] {
            let b = crate::ir::Lower::func(p, &mut Default::default(), i);
            let (bodies, _) = program(p, &mut Default::default(), &[i], vec![b], &mut [], |_| true, share);
            let mut n = 0;
            calls(&bodies[0].code, &mut |_| n += 1);
            assert_eq!(n, expected);
        }
    }).unwrap();
}

#[test]
fn only_a_filter_copying_its_own_plain_items_skips_the_prefix() {
    let mut project = crate::project::Project::open("", false);
    project.add("prefix", "
        type Point = { tag: boolean, x: int, y: int }
        type Group = { ps: Point[] }
        function keep(ref rows: Group[], n: int) {
            for (const r of rows) r.ps = r.ps.filter(p => p.y > n)
        }
        function captured(ref rows: Group[]) {
            for (const r of rows) r.ps = r.ps.filter(p => p.y > r.ps[0].y)
        }
        function elsewhere(ref rows: Group[], n: int) {
            for (const r of rows) rows[0].ps = r.ps.filter(p => p.y > n)
        }
        function nested(ref xs: int[][]) { xs = xs.filter(x => x.length > 1) }");
    project.checked(|p| {
        for name in ["keep", "captured", "elsewhere", "nested"] {
            let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == name).unwrap();
            let b = crate::ir::Lower::func(p, &mut Default::default(), i);
            let (bs, _) = program(p, &mut Default::default(), &[i], vec![b], &mut [], |_| true, false);
            let mut loops = 0;
            each(&bs[0].code, &mut |i| loops += matches!(i, Inst::Loop(..)) as usize);
            assert_eq!(loops, match name { "keep" => 3, "nested" => 1, _ => 2 }, "{name}");
        }
    }).unwrap();
}

#[test]
fn only_a_fixed_bound_can_skip_a_strict_update() {
    let mut project = crate::project::Project::open("", false);
    project.add("bound", "
        function score(x: number, bound: number): number {
            if (x < 0.0) return bound
            return x + 1.0
        }
        function minimum(xs: number[], bound: number): number {
            let best = bound
            for (const x of xs) {
                const v = score(x, bound)
                if (v < best) best = v
            }
            return best
        }
        function ties(xs: number[], bound: number): number {
            let best = bound
            for (const x of xs) {
                const v = score(x, bound)
                if (v <= best) best = v
            }
            return best
        }
        function reset(xs: number[], bound: number): number {
            let best = bound
            for (const x of xs) {
                if (x < -10.0) best = 100.0
                const v = score(x, bound)
                if (v < best) best = v
            }
            return best
        }");
    project.checked(|p| {
        let names = ["score", "minimum", "ties", "reset"];
        let funcs: Vec<_> = names.iter().map(|name| p.funcs.iter().position(|f| p.names.get(f.1.name) == *name).unwrap()).collect();
        let bodies = funcs.iter().map(|&i| crate::ir::Lower::func(p, &mut Default::default(), i)).collect();
        let (bs, _) = program(p, &mut Default::default(), &funcs, bodies, &mut [], |_| true, false);
        for (b, name) in bs.iter().zip(names).skip(1) {
            let mut skips = false;
            each(&b.code, &mut |i| skips |= matches!(i, Inst::Continue));
            assert_eq!(skips, name == "minimum", "{name}: {:?}", b.code);
        }
    }).unwrap();
}

#[test]
fn many_recursions_share_a_limit() {
    let mut project = crate::project::Project::open("", false);
    let code: String = (0..100).map(|i| format!("function count{i}(n: int): int {{ return n < 2 ? n : count{i}(n - 1) + count{i}(n - 2) }}\n")).collect();
    project.add("count", &code);
    project.checked(|p| {
        let funcs: Vec<usize> = (0..p.funcs.len()).filter(|&i| p.names.get(p.funcs[i].1.name).starts_with("count")).collect();
        let sizes = |share| {
            let bodies = funcs.iter().map(|&i| crate::ir::Lower::func(p, &mut Default::default(), i)).collect();
            program(p, &mut Default::default(), &funcs, bodies, &mut [], |_| true, share).0.iter().map(|b| size(&b.code)).collect::<Vec<_>>()
        };
        let (without, with) = (sizes(false), sizes(true));
        assert_eq!(with.len(), 100);
        let all = |v: &[usize]| v.iter().sum::<usize>();
        assert!(all(&with) > all(&without) && all(&with) <= all(&without) * 5 / 4, "{} from {}", all(&with), all(&without));
        // The same functions get their share each time.
        assert_eq!(with, sizes(true));
    }).unwrap();
}

#[test]
fn only_nonnegative_wrapped_indices_are_in_bounds() {
    let mut project = crate::project::Project::open("", false);
    project.add("wrap", "function atOffset(xs: int[], i: int): int { return xs[i % xs.length] }
        function atTick(xs: int[], i: int): int { return xs[Math.max(i, 0) % xs.length] }");
    project.checked(|p| {
        for (name, checked) in [("atOffset", true), ("atTick", false)] {
            let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == name).unwrap();
            let mut b = crate::ir::Lower::func(p, &mut Default::default(), i);
            body(p, &mut b);
            assert!(b.code.iter().any(|i| matches!(i, Inst::Bin(Bin::Rem, ..))));
            assert_eq!(b.code.iter().any(|i| matches!(i, Inst::Item(..))), checked);
            assert_eq!(b.code.iter().any(|i| matches!(i, Inst::KnownItem(..))), !checked);
        }
    }).unwrap();
}

#[test]
fn reading_a_row_borrows_it_until_a_change() {
    let mut project = crate::project::Project::open("", false);
    project.add("rows", "function readRow(rows: int[][]): int {
        const row = rows[0]
        return row.length + row[0]
    }
    function changeRow(ref rows: int[][]): int {
        const row = rows[0]
        rows[0][0] = 1
        return row.length + row[0]
    }");
    project.checked(|p| {
        for (name, keep) in [("readRow", false), ("changeRow", true)] {
            let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == name).unwrap();
            let mut b = crate::ir::Lower::func(p, &mut Default::default(), i);
            body(p, &mut b);
            assert_eq!(b.code.iter().any(|i| matches!(i, Inst::Runtime(_, "retain", ..))), keep);
        }
    }).unwrap();
}

#[test]
fn one_check_for_a_loop_that_shortens_a_list() {
    let mut project = crate::project::Project::open("", false);
    project.add("update", "type Unit = { x: int, hp: int }
        function update(ref units: Unit[]) {
            let i = 0
            while (i < units.length) {
                let u = units[i]
                if (u.hp <= 0) {
                    const tail = units.pop()
                    if (i < units.length) units[i] = tail
                } else {
                    u.x++
                    units[i] = u
                    i++
                }
            }
        }");
    project.checked(|p| {
        let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == "update").unwrap();
        let mut b = crate::ir::Lower::func(p, &mut Default::default(), i);
        body(p, &mut b);
        let mut checks = 0;
        each(&b.code, &mut |i| checks += matches!(i, Inst::Runtime(_, "unique", ..)) as u32);
        assert_eq!(checks, 1);
        let code = b.code.iter().find_map(|i| if let Inst::Loop(code, _) = i { Some(code) } else { None }).unwrap();
        each(code, &mut |i| assert!(!matches!(i, Inst::Runtime(_, "unique", ..))));
    }).unwrap();
}

#[test]
fn field_updates_read_the_length_once() {
    let mut project = crate::project::Project::open("", false);
    project.add("movement", "type Unit = { x: number, vx: number }
        function moveAll(ref units: Unit[]) {
            for (const u of units) u.x += u.vx
        }");
    project.checked(|p| {
        let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == "moveAll").unwrap();
        let mut b = crate::ir::Lower::func(p, &mut Default::default(), i);
        body(p, &mut b);
        let mut lengths = 0;
        each(&b.code, &mut |i| lengths += matches!(i, Inst::Len(..)) as u32);
        assert_eq!(lengths, 1);
    }).unwrap();
}

#[test]
fn updating_the_interior_checks_ownership_before_the_loop() {
    let mut project = crate::project::Project::open("", false);
    project.add("border", "function border(ref to: int[], cells: int[]) {
        const side = 16
        for (let i = 1; i < side - 1; i++) to[i] = cells[i-1] + cells[i+1]
    }");
    project.checked(|p| {
        let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == "border").unwrap();
        let mut b = crate::ir::Lower::func(p, &mut Default::default(), i);
        body(p, &mut b);
        let code = b.code.iter().find_map(|i| if let Inst::Loop(code, _) = i { Some(code) } else { None }).unwrap();
        each(code, &mut |i| assert!(!matches!(i, Inst::Runtime(_, "unique", ..)), "{i:?}"));
    }).unwrap();
}

#[test]
fn pop_without_references_needs_no_general_removal() {
    let mut project = crate::project::Project::open("", false);
    project.add("pop", "
        type Point = { x: int, y: number }
        function take(ref xs: Point[]): Point { return xs.pop() }
        function discard(ref xs: int[]) { xs.pop() }
        function nested(ref xs: int[][]): int[] { return xs.pop() }");
    project.checked(|p| {
        for (name, plain) in [("take", true), ("discard", true), ("nested", false)] {
            let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == name).unwrap();
            let mut b = crate::ir::Lower::func(p, &mut Default::default(), i);
            body(p, &mut b);
            let mut general = false;
            each(&b.code, &mut |i| general |= matches!(i, Inst::Runtime(_, "last" | "remove", ..)));
            assert_eq!(general, !plain, "{name}: {:?}", b.code);
        }
    }).unwrap();
}

/// How many sums a whole program still checks.
#[cfg(test)]
fn checked_sums(source: &str) -> usize {
    checked(source, |i| matches!(i, Inst::Bin(Bin::Add | Bin::Sub | Bin::Mul, ..)))
}
#[cfg(test)]
fn checked(source: &str, counts: impl Fn(&Inst) -> bool) -> usize {
    let mut project = crate::project::Project::open("", false);
    project.add("sums", source);
    let mut found = 0;
    project.checked(|p| {
        let funcs: Vec<usize> = (0..p.funcs.len()).collect();
        let bodies = funcs.iter().map(|&i| crate::ir::Lower::func(p, &mut Default::default(), i)).collect();
        let main = |i: usize| p.names.get(p.funcs[i].1.name) == "main";
        let (bodies, _) = program(p, &mut Default::default(), &funcs, bodies, &mut [], main, true);
        for b in &bodies {
            each(&b.code, &mut |i| found += counts(i) as usize);
        }
    }).unwrap();
    found
}
#[test]
fn a_sum_needs_no_check_when_all_callers_are_known() {
    let source = "function rule(seed: int): int {
            let next = seed
            let total = 0
            for (let i = 0; i < 1000; i++) {
                next += i % 7
                if (next % 3 == 0) total += next % 11
                if (next % 5 == 1) total -= next % 13
                if (next % 7 == 2) total += next % 17
                if (next % 9 == 4) total -= next % 19
            }
            return total + next
        }
        function main(): int {
            let all = 0
            for (let i = 0; i < 50; i++) all = Math.max(all, rule(i))
            return Math.max(all, rule(LAST))
        }";
    let of = |last: &str| checked_sums(&source.replace("LAST", last));
    assert_eq!(of("7"), 0);
    // One caller that can give any number is enough to need them again.
    assert!(of("9223372036854775800") > 0);
}
/// Reading an item is checked unless the list is sure to be that long.
#[test]
fn a_place_needs_no_check_in_a_list_that_was_filled() {
    let of = |fill: &str, side: &str| checked(&format!("function main(): int {{
            let grid: int[] = []
            {fill}
            let all = 0
            for (let t = 0; t < 50; t++) {{
                grid[t * 7 % {side}] = t
                all += grid[t * 31 % {side}]
            }}
            return all
        }}"), |i| matches!(i, Inst::Item(..)));
    let row = "for (let x = 0; x < 200; x++) grid.push(x)";
    assert_eq!(of(row, "200"), 0);
    assert!(of(row, "201") > 0);
    let field = "for (let y = 0; y < 20; y++) for (let x = 0; x < 10; x++) { if (x == y) grid.push(1)\nelse grid.push(0) }";
    assert_eq!(of(field, "200"), 0);
    assert!(of(field, "201") > 0);
    assert_eq!(of("for (let x = 0; x < 200; x += 2) { grid.push(x)\ngrid.push(x) }", "200"), 0);
    let pushed = "grid.push(1)\n".repeat(20);
    assert_eq!(of(&pushed, "20"), 0);
    assert!(of(&pushed, "21") > 0);
    assert_eq!(of(&format!("{pushed}for (let x = 0; x < 180; x++) grid.push(x)\n"), "200"), 0);
    assert!(of(&format!("{pushed}for (let x = 0; x < 180; x++) grid.push(x)\ngrid.pop()"), "200") > 0);
    for fewer in [
        "for (let x = 0; x < 200; x++) if (x != 7) grid.push(x)",
        "for (let x = 0; x < 200; x++) { if (x == 7) continue\ngrid.push(x) }",
        "for (let x = 0; x < 200; x++) { if (x == 7) break\ngrid.push(x) }",
        "for (let x = 0; x < 200; x++) { grid.push(x)\nif (x == 7) break }",
        "let x = 0\nwhile (x < 200) { x++\nif (x == 7) continue\ngrid.push(x) }",
        "for (let x = 0; x < 200; x++) grid.push(x)\nfor (let x = 0; x < 2; x++) { grid.push(x)\nif (x >= 0) grid.pop()\nif (x >= 0) grid.pop() }",
        "for (let x = 0; x < 200; x++) { if (x == 7) x++\ngrid.push(x) }",
        "for (let x = 0; x < 200; x++) { grid.push(x)\nif (x == 7) grid = [] }",
        "for (let x = 0; x < 200; x++) { grid.push(x)\nif (x == 7) grid.pop() }",
        "let old = grid\nfor (let x = 0; x < 200; x++) { grid.push(x)\nif (x == 7) grid = old }",
        "let x = 0\nfor (let y = 0; y < 20; y++) { if (y == 0) x = 0\nwhile (x < 10) { grid.push(x)\nx++ } }",
        "let x = 300\nfor (let y = 0; y < 20; y++) { const next = x + 1\nx = 0\nwhile (x < 10) { grid.push(x)\nx = next } }",
        "let n = 200\nfor (let x = 0; x < n; x++) { grid.push(x)\nn -= 1 }",
    ] {
        assert!(of(fewer, "200") > 0, "{fewer}");
    }
}
#[test]
fn a_field_needs_no_check_when_the_steps_are_few() {
    let of = |rounds: &str, by: &str| checked_sums(&format!("type Unit = {{ hp: int, at: int }}
        function main(): int {{
            let units: Unit[] = []
            for (let i = 0; i < 20; i++) units.push({{ hp: 100, at: i }})
            for (let t = 0; t < {rounds}; t++) {{
                for (const u of units) {{
                    u.hp -= {by}
                    if (u.hp < 0) u.hp = 100
                }}
            }}
            return units[3].hp
        }}"));
    assert_eq!(of("1000", "1 + t % 5"), 0);
    assert!(of("1000", "1 + t % 5 * 1000000000000000000") > 0);
    assert!(of("units.length * 1000000000000000", "1 + t % 500") > 0);
}
