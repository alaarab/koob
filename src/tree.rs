//! A function that only computes something, and calls itself several times, can be shared between the cores. A worker opens
//! the calls one after the other, so that those they make wait behind them in a row. Once there are a few hundred, the cores do
//! the ones that wait, as rounds of a loop. Then the open ones get their results, from the last one back to the first.
//! If anything fails on the way, the call starts over on one core.
use super::*;

/// How deep the calls may go on a core's stack.
const DEEPEST: i64 = 1000;
/// About how many calls there have to be in all.
const MANY: f64 = 1000.0;
/// How many calls fit in the row. The runtime knows that too.
const ROOM: i64 = 4096;
/// Each place that calls such a function gets a worker of its own.
const PLACES: usize = 4;

/// Which parameter counts down, from where on the function calls nothing, and the least and most that make sharing worth it.
struct Tree {
    depth: R,
    last: i64,
    least: i64,
    body: Body,
    /// What depends on the results of its own calls.
    late: HashSet<R>,
}

/// What the worker does with a call.
#[derive(Clone, Copy, PartialEq)]
enum Part { Open, Close }

/// Calls that stand in a function which isn't the one they call are shared, if that is worth it.
pub fn calls(b: &mut Body, own: usize, trees: &mut HashMap<usize, Trees>, first: usize, chunks: &mut Vec<Body>) {
    let mut code = std::mem::take(&mut b.code);
    replace(&mut code, &mut b.regs, own, trees, first, chunks);
    b.code = code;
    b.new_origins();
}
pub struct Trees(Tree, usize);

fn replace(code: &mut Vec<Inst>, regs: &mut Vec<bool>, own: usize, trees: &mut HashMap<usize, Trees>, first: usize, chunks: &mut Vec<Body>) {
    for i in std::mem::take(code) {
        match i {
            Inst::If(c, mut x, mut y) => {
                replace(&mut x, regs, own, trees, first, chunks);
                replace(&mut y, regs, own, trees, first, chunks);
                code.push(Inst::If(c, x, y));
            }
            Inst::Loop(mut x, at) => {
                replace(&mut x, regs, own, trees, first, chunks);
                code.push(Inst::Loop(x, at));
            }
            Inst::Call(outs, f, args, site) if f != own && outs.len() == 1 => {
                let Some(Trees(t, places)) = trees.get_mut(&f).filter(|t| t.1 < PLACES) else {
                    code.push(Inst::Call(outs, f, args, site));
                    continue;
                };
                *places += 1;
                let id = first + chunks.len();
                chunks.push(worker(t, f, site));
                let mut reg = |float| {
                    regs.push(float);
                    regs.len() as R - 1
                };
                let [least, most, a, b, both, zero, done, got] = [0; 8].map(|_| reg(false));
                let result = reg(t.body.returns[0]);
                let depth = args[t.depth as usize];
                code.extend([
                    Inst::Int(least, t.least),
                    Inst::Int(most, t.last.saturating_add(DEEPEST)),
                    Inst::Bin(Bin::Ge, a, depth, least, 0),
                    Inst::Bin(Bin::Le, b, depth, most, 0),
                    Inst::Bin(Bin::And, both, a, b, 0),
                    Inst::Int(done, 0),
                    Inst::If(both, vec![
                        Inst::Int(zero, 0),
                        Inst::Cores { f: id, args: args.clone(), from: zero, to: zero, outs: vec![result, got], counts: false, alone: false, tree: true, parallel: None },
                        Inst::Copy(done, got),
                    ], vec![]),
                    Inst::If(done, vec![Inst::Copy(outs[0], result)], vec![Inst::Call(outs, f, args, site)]),
                ]);
            }
            i => code.push(i),
        }
    }
}

/// Whether the calls of a function can be shared. `single` numbers have their own kind of worker, which this isn't.
pub fn find(f: usize, b: &Body, plain: &Plain) -> Option<Trees> {
    if b.returns.len() != 1 || b.params == 0 || crate::opt::size(&b.code) > 400 {
        return None;
    }
    let mut fine = true;
    let mut sites = vec![];
    each(&b.code, &mut |i| match i {
        Inst::Call(outs, g, args, _) if *g == f => {
            fine &= outs.len() == 1;
            sites.push((outs[0], args.clone()));
        }
        Inst::Call(_, g, ..) => fine &= plain.get(g).is_some_and(|e| !e.lists),
        Inst::Runtime(_, name, ..) => fine &= PLAIN.contains(name),
        Inst::Int(..) | Inst::Float(..) | Inst::Text(..) | Inst::Table(..) | Inst::Copy(..) | Inst::Bin(..) | Inst::Un(..) | Inst::Load(..)
            | Inst::Len(..) | Inst::Item(..) | Inst::KnownItem(..) | Inst::If(..) | Inst::Loop(..) | Inst::Break | Inst::Continue | Inst::Return(..) => {}
        _ => fine = false,
    });
    if !fine || sites.len() < 2 && !called_in_loop(&b.code, f, false) || returns_in_loop(&b.code, false) {
        return None;
    }
    let k = Func::new(b.regs.clone(), b.params, &b.code);
    // Which calls there are must not depend on what others gave back.
    let mut late: HashSet<R> = sites.iter().map(|s| s.0).collect();
    loop {
        let before = late.len();
        spread(&b.code, false, &mut late);
        if late.len() == before { break; }
    }
    if sites.iter().any(|(_, args)| args.iter().any(|r| late.contains(r))) || !decided_before(&b.code, f, &late) {
        return None;
    }
    // One number gets smaller with each call, and the function calls nothing below a fixed one.
    (0..b.params as R).filter(|&d| !b.regs[d as usize] && k.writes[d as usize] == 1).find_map(|depth| {
        let steps = sites.iter().map(|(_, args)| match k.defs.get(&args[depth as usize])? {
            Inst::Bin(Bin::Sub | Bin::SubFast, _, a, c, _) if *a == depth => k.int(*c).filter(|c| (1..=64).contains(c)),
            Inst::Bin(Bin::Add | Bin::AddFast, _, a, c, _) if *a == depth => k.int(*c).and_then(i64::checked_neg).filter(|c| (1..=64).contains(c)),
            _ => None,
        }).collect::<Option<Vec<i64>>>()?;
        let most = *steps.iter().max()?;
        let last = ends(&k, &b.code, f, depth, most == 1, None)?.1?;
        let wide = sites.len() as f64 * if called_in_loop(&b.code, f, false) { 4.0 } else { 1.0 };
        let levels = (MANY.ln() / wide.ln()).ceil() as i64;
        let least = if std::env::var_os("SHARE_ALL").is_some() { last } else { last.checked_add(levels * most)? };
        Some(Trees(Tree { depth, last, least, body: b.clone(), late: late.clone() }, 0))
    })
}

fn has_call(code: &[Inst], f: usize) -> bool {
    let mut any = false;
    each(code, &mut |i| any |= matches!(i, Inst::Call(_, g, ..) if *g == f));
    any
}
fn called_in_loop(code: &[Inst], f: usize, inside: bool) -> bool {
    code.iter().any(|i| match i {
        Inst::Call(_, g, ..) => inside && *g == f,
        Inst::If(_, x, y) => called_in_loop(x, f, inside) || called_in_loop(y, f, inside),
        Inst::Loop(x, _) => called_in_loop(x, f, true),
        _ => false,
    })
}
fn returns_in_loop(code: &[Inst], inside: bool) -> bool {
    code.iter().any(|i| match i {
        Inst::Return(_) => inside,
        Inst::If(_, x, y) => returns_in_loop(x, inside) || returns_in_loop(y, inside),
        Inst::Loop(x, _) => returns_in_loop(x, true),
        _ => false,
    })
}
fn leaves(code: &[Inst]) -> bool {
    let mut any = false;
    each(code, &mut |i| any |= matches!(i, Inst::Return(_) | Inst::Break | Inst::Continue));
    any
}
/// Adds all registers that depend on those in `late`, also by which way the code goes.
fn spread(code: &[Inst], inside: bool, late: &mut HashSet<R>) {
    for i in code {
        let mut depends = inside;
        registers(&mut shallow(i), &mut |r, w| depends |= !w && late.contains(r));
        match i {
            Inst::If(c, x, y) => {
                let inside = inside || late.contains(c);
                spread(x, inside, late);
                spread(y, inside, late);
            }
            Inst::Loop(x, _) => spread(x, inside, late),
            i if depends => registers(&mut shallow(i), &mut |r, w| if w { late.insert(*r); }),
            _ => {}
        }
    }
}
/// Whether no choice that depends on a result has a call in it, or can skip one.
fn decided_before(code: &[Inst], f: usize, late: &HashSet<R>) -> bool {
    code.iter().all(|i| match i {
        Inst::If(c, x, y) if late.contains(c) => ![x, y].into_iter().any(|x| has_call(x, f) || leaves(x)),
        Inst::If(_, x, y) => decided_before(x, f, late) && decided_before(y, f, late),
        Inst::Loop(x, _) => decided_before(x, f, late),
        _ => true,
    })
}
/// The code without all that depends on a result. An opened call has none yet, and nothing may be worked out from a number that
/// stands for it: that could fail, or never end. Which calls there are doesn't depend on it, see `decided_before`.
fn early(code: &[Inst], f: usize, late: &HashSet<R>) -> Vec<Inst> {
    let mut out = vec![];
    for i in code {
        match i {
            Inst::If(c, ..) if late.contains(c) => {}
            Inst::If(c, x, y) => out.push(Inst::If(*c, early(x, f, late), early(y, f, late))),
            Inst::Loop(x, at) => out.push(Inst::Loop(early(x, f, late), *at)),
            Inst::Call(_, g, ..) if *g == f => out.push(i.clone()),
            Inst::Return(_) => out.push(i.clone()),
            i => {
                let mut depends = false;
                registers(&mut i.clone(), &mut |r, _| depends |= late.contains(r));
                if !depends { out.push(i.clone()); }
            }
        }
    }
    out
}
/// Follows the code to each call, with the lowest number that `depth` can have there. The result has what is known after the code, and the
/// lowest number for all calls in it. Without one for a call there is none at all.
fn ends(k: &Func, code: &[Inst], f: usize, depth: R, by_one: bool, mut low: Option<i64>) -> Option<(Option<i64>, Option<i64>)> {
    let mut all: Option<i64> = None;
    let lower = |a: Option<i64>, b: Option<i64>| match (a, b) { (Some(a), Some(b)) => Some(a.min(b)), (a, b) => a.or(b) };
    for i in code {
        match i {
            Inst::Call(_, g, ..) if *g == f => all = lower(all, Some(low?)),
            Inst::If(c, x, y) => {
                let (yes, no) = match k.defs.get(c) {
                    Some(Inst::Bin(op, _, a, b, _)) if *a == depth => match (op, k.int(*b)) {
                        (Bin::Lt, Some(n)) => (None, Some(n)),
                        (Bin::Le, Some(n)) => (None, n.checked_add(1)),
                        (Bin::Gt, Some(n)) => (n.checked_add(1), None),
                        (Bin::Ge, Some(n)) => (Some(n), None),
                        // Going down by one always meets this number, if it starts above. The caller checks that.
                        (Bin::Eq, Some(n)) if by_one => (None, n.checked_add(1)),
                        (Bin::Ne, Some(n)) if by_one => (n.checked_add(1), None),
                        _ => (None, None),
                    },
                    _ => (None, None),
                };
                let (a, m) = ends(k, x, f, depth, by_one, yes.max(low))?;
                let (b, n) = ends(k, y, f, depth, by_one, no.max(low))?;
                all = lower(all, lower(m, n));
                let gone = |x: &[Inst]| matches!(x.last(), Some(Inst::Return(_)));
                low = match (gone(x), gone(y)) {
                    (true, _) => b,
                    (_, true) => a,
                    _ => if let (Some(a), Some(b)) = (a, b) { Some(a.min(b)) } else { None },
                };
            }
            Inst::Loop(x, _) => all = lower(all, ends(k, x, f, depth, by_one, low)?.1),
            _ => {}
        }
    }
    Some((low, all))
}

/// The function gets the address of three numbers: where the row is, what to do, and how many calls are in the row. After them come the
/// two that every shared loop with a sum has.
/// A call in the row has its arguments, its result, and where the calls begin that it makes.
fn worker(t: &Tree, f: usize, site: u32) -> Body {
    let params = t.body.params;
    let mut w = Worker { regs: vec![false; 3], params, f, row: 0, len: 0, next: 0 };
    let (at, from, to) = (0, 1, 2);
    let [row, kind, len, node, next] = [0; 5].map(|_| w.reg(false));
    (w.row, w.len, w.next) = (row, len, next);
    let mut code = vec![Inst::Load(row, at, slot(0, false)), Inst::Load(kind, at, slot(1, false)), Inst::Load(len, at, slot(2, false))];
    let one = w.reg(false);
    code.push(Inst::Int(one, 1));

    // Calls that wait are simply made.
    let mut each_one = vec![];
    let place = w.place(node, &mut each_one);
    let args: Vec<R> = (0..params).map(|k| {
        let r = w.reg(t.body.regs[k]);
        each_one.push(Inst::Load(r, place, slot(k, t.body.regs[k])));
        r
    }).collect();
    let result = w.reg(t.body.returns[0]);
    each_one.extend([Inst::Call(vec![result], f, args, site), Inst::Store(place, slot(params, t.body.returns[0]), result)]);
    let leaf = w.rounds(node, from, to, one, false, each_one);
    let open = w.part(t, Part::Open, node);
    let open = w.rounds(node, from, to, one, false, open);
    let close = w.part(t, Part::Close, node);
    let close = w.rounds(node, from, to, one, true, close);

    let (first, second) = (w.reg(false), w.reg(false));
    let (c, d) = (w.reg(false), w.reg(false));
    let (zero, none) = (w.reg(false), w.reg(true));
    code.extend([
        Inst::Int(first, 1),
        Inst::Int(second, 2),
        Inst::Bin(Bin::Eq, c, kind, first, 0),
        Inst::Bin(Bin::Eq, d, kind, second, 0),
        Inst::If(c, open, vec![Inst::If(d, close, leaf)]),
        Inst::Store(at, slot(2, false), len),
        Inst::Int(zero, 0),
        Inst::Float(none, 0.0),
        Inst::Store(at, slot(3, false), zero),
        Inst::Store(at, slot(4, true), none),
        Inst::Return(vec![]),
    ]);
    Body { regs: w.regs, origins: vec![], single: vec![], params: 3, returns: vec![], code }
}
fn slot(k: usize, float: bool) -> Spot {
    Spot { list: u32::MAX - 1, from: 8 * k as u32, cell: if float { Cell::Float } else { Cell::Int } }
}
struct Worker { regs: Vec<bool>, params: usize, f: usize, row: R, len: R, next: R }
impl Worker {
    fn reg(&mut self, float: bool) -> R {
        self.regs.push(float);
        self.regs.len() as R - 1
    }
    /// The address of a call in the row.
    fn place(&mut self, node: R, out: &mut Vec<Inst>) -> R {
        let [size, far, place] = [0; 3].map(|_| self.reg(false));
        out.extend([
            Inst::Int(size, 8 * (self.params as i64 + 2)),
            Inst::Bin(Bin::MulWrap, far, node, size, 0),
            Inst::Bin(Bin::AddWrap, place, self.row, far, 0),
        ]);
        place
    }
    /// Does `body` for all calls from one to another, or from the last one back.
    fn rounds(&mut self, node: R, from: R, to: R, one: R, back: bool, body: Vec<Inst>) -> Vec<Inst> {
        let [i, more, next] = [0; 3].map(|_| self.reg(false));
        let mut round = vec![Inst::Bin(if back { Bin::Gt } else { Bin::Lt }, more, i, if back { from } else { to }, 0), Inst::If(more, vec![], vec![Inst::Break])];
        if back {
            round.extend([Inst::Bin(Bin::SubWrap, next, i, one, 0), Inst::Copy(i, next), Inst::Copy(node, i)]);
            round.extend(body);
        } else {
            round.push(Inst::Copy(node, i));
            round.extend(body);
            round.extend([Inst::Bin(Bin::AddWrap, next, i, one, 0), Inst::Copy(i, next)]);
        }
        vec![Inst::Copy(i, if back { to } else { from }), Inst::Loop(round, None)]
    }
    /// The function's own code for the call `node`, with the calls it makes put into the row, or with their results from there.
    fn part(&mut self, t: &Tree, part: Part, node: R) -> Vec<Inst> {
        let base = self.regs.len() as R;
        self.regs.extend(&t.body.regs);
        let mut out = vec![];
        let place = self.place(node, &mut out);
        for k in 0..self.params {
            out.push(Inst::Load(base + k as R, place, slot(k, t.body.regs[k])));
        }
        out.push(match part {
            Part::Open => Inst::Store(place, slot(self.params + 1, false), self.len),
            Part::Close => Inst::Load(self.next, place, slot(self.params + 1, false)),
        });
        let mut body = match part {
            Part::Open => early(&t.body.code, self.f, &t.late),
            Part::Close => t.body.code.clone(),
        };
        rename(&mut body, &mut |r, _| *r += base);
        let body = self.own(body, part, place, t.body.returns[0]);
        // A return leaves this loop, which has one round.
        out.push(Inst::Loop(body, None));
        out
    }
    fn own(&mut self, code: Vec<Inst>, part: Part, place: R, float: bool) -> Vec<Inst> {
        let mut out = vec![];
        for i in code {
            match i {
                Inst::If(c, x, y) => {
                    let x = self.own(x, part, place, float);
                    let y = self.own(y, part, place, float);
                    out.push(Inst::If(c, x, y));
                }
                Inst::Loop(x, at) => out.push(Inst::Loop(self.own(x, part, place, float), at)),
                Inst::Return(r) => {
                    if part == Part::Close {
                        out.push(Inst::Store(place, slot(self.params, float), r[0]));
                    }
                    out.push(Inst::Break);
                }
                Inst::Call(outs, g, args, _) if g == self.f => {
                    let [one, after] = [0; 2].map(|_| self.reg(false));
                    if part == Part::Open {
                        let [room, fits] = [0; 2].map(|_| self.reg(false));
                        let mut put = vec![];
                        let to = self.place(self.len, &mut put);
                        put.extend(args.iter().enumerate().map(|(k, &r)| Inst::Store(to, slot(k, self.regs[r as usize]), r)));
                        out.extend([
                            Inst::Int(room, ROOM),
                            Inst::Bin(Bin::Lt, fits, self.len, room, 0),
                            Inst::If(fits, put, vec![]),
                            Inst::Int(one, 1),
                            Inst::Bin(Bin::AddWrap, after, self.len, one, 0),
                            Inst::Copy(self.len, after),
                        ]);
                    } else {
                        let from = self.place(self.next, &mut out);
                        out.extend([
                            Inst::Load(outs[0], from, slot(self.params, float)),
                            Inst::Int(one, 1),
                            Inst::Bin(Bin::AddWrap, after, self.next, one, 0),
                            Inst::Copy(self.next, after),
                        ]);
                    }
                }
                i => out.push(i),
            }
        }
        out
    }
}
