//! A CPU sample belongs to the source line that produced the instruction, even
//! when that instruction has moved into a caller or a loop shared by several cores.
use super::{compile_inner, Code, FuncId};
use crate::check::Program;
use crate::ir::{Body, Inst, Locs};
use crate::opt;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{atomic::{AtomicU64, Ordering}, OnceLock};
use std::time::Instant;

static FILES: OnceLock<Vec<String>> = OnceLock::new();

pub fn enable(files: Vec<String>) {
    FILES.set(files).unwrap();
}

pub fn tests(p: &Program, funcs: &[usize], tests: &[usize]) -> Option<(Code, Option<Timer>)> {
    if !tests.is_empty() {
        return Some(compile(p, funcs, tests, false));
    }
    if FILES.get().is_some() {
        eprintln!("0.00 s, 0 samples");
    }
    None
}

pub fn compile(p: &Program, funcs: &[usize], tests: &[usize], optimize: bool) -> (Code, Option<Timer>) {
    let mut profile = FILES.get().map(|_| Profile { place: call_place(), ..Profile::default() });
    let hot = optimize && tests.is_empty() && profile.is_none();
    let code = compile_inner(p, funcs, tests, optimize, None, profile.as_mut(), hot);
    let timer = profile.map(|pr| pr.start(&code));
    (code, timer)
}

#[derive(Default)]
pub(super) struct Profile {
    // The first location in each function or test, before optimization.
    starts: Vec<(u32, String, usize, u32)>,
    functions: HashMap<usize, usize>,
    /// The same for the shared rounds of a loop: the function or test that has the loop.
    rounds: HashMap<usize, usize>,
    callers: HashMap<usize, Option<(usize, u32)>>,
    // A separate source location per runtime call. The call can share a
    // source line with other calls and with ordinary arithmetic.
    pub(super) first_call: u32,
    pub(super) sources: Vec<(FuncId, u32, Vec<(u32, u32, u32)>)>,
    operations: Vec<(&'static str, u32, u32)>,
    /// Where the thread that compiles, and then runs the code, keeps the number of the runtime call that it is in.
    pub(super) place: i64,
    /// Where the blocks of its machine code start.
    pub(super) blocks: HashMap<FuncId, Vec<u32>>,
    pub(super) edges: HashMap<FuncId, Vec<(u32, u32)>>,
}

/// The same places, but up to `size` and without gaps. Cranelift has no location for what it made itself, such as the steps of a
/// division, and moves between registers. That belongs to what comes before it in its block, or else after it. What is
/// next to a block in memory can be from anywhere, so a block without any location has none.
fn fill<T: Copy>(known: &[(u32, u32, T)], blocks: &[u32], size: u32) -> Vec<(u32, u32, Option<T>)> {
    let mut out = vec![];
    let mut k = 0;
    for (b, &from) in blocks.iter().enumerate() {
        let to = blocks.get(b + 1).map_or(size, |&n| n);
        while known.get(k).is_some_and(|s| s.1 <= from) { k += 1; }
        let mut at = from;
        let mut last = known.get(k).filter(|s| s.0 < to).map(|s| s.2);
        while let Some(&(start, end, site)) = known.get(k).filter(|s| s.0 < to) {
            if start > at { out.push((at, start, last)); }
            out.push((start.max(at), end.min(to), Some(site)));
            (at, last) = (end.min(to), Some(site));
            // This one can go on in the next block.
            if end > to { break; }
            k += 1;
        }
        if at < to { out.push((at, to, last)); }
    }
    out
}
/// A branch can need a block just to shuffle registers. If every incoming
/// branch is on the same line, the shuffle belongs to that line as well.
/// Never use the previous block in memory as evidence of control flow.
fn branches<T: Copy + Eq>(spans: &mut [(u32, u32, Option<T>)], blocks: &[u32], edges: &[(u32, u32)]) {
    if !spans.iter().any(|s| s.2.is_none()) { return; }
    let mut incoming = HashMap::new();
    for &(from, to) in edges {
        let Ok(k) = blocks.binary_search(&from) else { continue };
        let end = blocks.get(k + 1).copied().unwrap_or(u32::MAX);
        let last = spans.partition_point(|s| s.0 < end);
        let site = last.checked_sub(1).and_then(|i| spans[i].2);
        let entry = incoming.entry(to).or_insert(site);
        if *entry != site { *entry = None; }
    }
    for (start, _, site) in spans {
        if site.is_none() { *site = incoming.get(start).copied().flatten(); }
    }
}
#[test]
fn branches_only_supply_an_unambiguous_line() {
    let blocks = [0, 10, 20, 30, 40, 50];
    let mut spans = fill(&[(0, 5, 'a'), (5, 8, 'b'), (12, 15, 'c')], &blocks, 60);
    branches(&mut spans, &blocks, &[(0, 20), (0, 30), (10, 30), (10, 40), (50, 40)]);
    assert_eq!(&spans[spans.len() - 4..], &[(20, 30, Some('b')), (30, 40, None), (40, 50, None), (50, 60, None)]);
}
#[test]
fn code_without_a_location_stays_in_its_block() {
    let known = [(2, 4, 'a'), (6, 8, 'b'), (18, 24, 'c')];
    let all = fill(&known, &[0, 10, 14, 20], 30);
    let a = [(0, 2, Some('a')), (2, 4, Some('a')), (4, 6, Some('a')), (6, 8, Some('b')), (8, 10, Some('b'))];
    assert_eq!(all[..5], a);
    assert_eq!(all[5..], [(10, 14, None), (14, 18, Some('c')), (18, 20, Some('c')), (20, 24, Some('c')), (24, 30, Some('c'))]);
}

/// Where in the source an instruction is from, if that is known. A register was made by the instruction that writes it, unless that is a
/// `Copy` to a variable. One that is only read can be from a line that ran once, long before: a variable in front of the loop, or
/// the address of an item that the optimizer found there already. So `If` and `Store` have no place.
fn place(i: &Inst, body: &Body) -> Option<u32> {
    let origin = |r: &u32| body.origins.get(*r as usize).copied().filter(|&l| l != 0);
    match i {
        // A guard before a recursive call reuses the result register. Its
        // NO_CALL marker has no source line, but the register still has one.
        Inst::Bin(_, _, _, _, loc) | Inst::Item(_, _, _, _, loc) if *loc != 0 && *loc != crate::ir::NO_CALL => Some(*loc),
        Inst::Bin(_, r, ..) | Inst::Un(_, r, _) | Inst::Load(r, ..) | Inst::Len(r, _)
        | Inst::KnownItem(r, ..) => origin(r),
        Inst::Wide { ops, .. } => ops.iter().find_map(|op| match op {
            crate::ir::Packed::Bin(_, _, _, loc) if *loc != 0 => Some(*loc),
            _ => None,
        }),
        Inst::Call(out, ..) => out.first().and_then(origin),
        Inst::Runtime(_, "release", _, at) if *at != crate::ir::NO_CALL => Some(*at),
        Inst::Runtime(out, name, ..) if *name != "retain" => out.as_ref().and_then(origin),
        _ => None,
    }
}
/// The first place in a loop or an arm. What comes before it there has none, but runs as often.
pub(super) fn first_place(code: &[Inst], body: &Body) -> Option<u32> {
    for i in code {
        match i {
            // What comes after these can run less often.
            Inst::If(..) | Inst::Loop(..) | Inst::Break | Inst::Continue | Inst::Return(_) => return None,
            _ => if let Some(l) = place(i, body) { return Some(l) },
        }
    }
    None
}

#[test]
fn a_line_that_only_made_a_value_is_not_where_it_is_used() {
    use crate::check::Cell;
    use crate::ir::{Bin, Spot};
    let body = Body { regs: vec![false; 3], origins: vec![5, 6, 7], single: vec![], params: 2, returns: vec![], code: vec![] };
    let store = Inst::Store(0, Spot { list: 0, from: 0, cell: Cell::Int }, 1);
    assert_eq!(place(&store, &body), None);
    assert_eq!(first_place(&[Inst::If(0, vec![], vec![]), Inst::Len(2, 1)], &body), None);
    assert_eq!(first_place(&[Inst::Copy(1, 0), Inst::If(1, vec![], vec![])], &body), None);
    assert_eq!(first_place(&[store, Inst::Len(2, 1)], &body), Some(7));
    assert_eq!(first_place(&[Inst::Bin(Bin::Lt, 2, 0, 1, 9), Inst::If(2, vec![], vec![])], &body), Some(9));
    assert_eq!(place(&Inst::Bin(Bin::Lt, 2, 0, 2, crate::ir::NO_CALL), &body), Some(7));
}

/// Whether there is a call that a sample can be in.
pub(super) fn calls_runtime(b: &Body) -> bool {
    let mut any = false;
    opt::each(&b.code, &mut |i| any |= matches!(i, Inst::Runtime(_, name, ..) if *name != "retain"));
    any
}

impl Profile {
    fn begin(&mut self, locs: &mut Locs, name: String, file: usize, line: u32) {
        // The optimizer uses zero for instructions that it added itself.
        if locs.0.is_empty() { locs.add((0, 0), crate::ir::Site::Line); }
        self.starts.push((locs.0.len() as u32, name, file, line));
        locs.add((file, line), crate::ir::Site::Line);
    }
    pub(super) fn function(&mut self, p: &Program, locs: &mut Locs, i: usize) {
        let (file, f) = &p.funcs[i];
        self.functions.insert(i, self.starts.len());
        self.begin(locs, p.names.plain(f.name), *file, f.line);
    }
    pub(super) fn test(&mut self, p: &Program, locs: &mut Locs, i: usize) {
        let (file, t) = p.tests[i];
        self.begin(locs, format!("test {:?}", t.name), file, t.line);
    }
    pub(super) fn calls(&mut self, locs: &Locs, bodies: &[Body], tests: &[Body]) {
        for b in bodies.iter().chain(tests) {
            opt::each(&b.code, &mut |i| {
                if let Inst::Call(out, f, ..) = i {
                    let Some(&loc) = out.first().and_then(|&r| b.origins.get(r as usize)) else { return };
                    let at = locs.0[loc as usize];
                    let k = self.functions[f];
                    let by = self.starts.partition_point(|s| s.0 <= loc).checked_sub(1);
                    // One that calls itself still has the caller that began it.
                    if self.starts[k].2 == 0 && by != Some(k) {
                        // Without a place if that is in the library: then the time isn't all from one line of the program.
                        let at = (at.0 != 0).then_some(at);
                        let caller = self.callers.entry(k).or_insert(at);
                        if *caller != at { *caller = None; }
                    }
                }
            });
        }
    }
    /// The functions that can run on several threads at once: the shared rounds of loops, and all that they call.
    pub(super) fn on_helpers(&mut self, funcs: &[usize], bodies: &[Body], tests: &[Body]) -> HashSet<usize> {
        let at: HashMap<usize, &Body> = funcs.iter().copied().zip(bodies).collect();
        let (mut found, mut todo) = (HashSet::new(), vec![]);
        let whose = funcs.iter().map(|i| self.functions.get(i).copied()).chain((self.functions.len()..).map(Some));
        for (b, whose) in bodies.iter().chain(tests).zip(whose) {
            opt::each(&b.code, &mut |i| if let Inst::Cores { f, .. } = i { todo.push((*f, whose)) });
        }
        self.rounds = todo.iter().filter_map(|&(f, whose)| Some((f, whose?))).collect();
        // Shared rounds can have shared loops in them, which belong to the same function.
        loop {
            let mut more = vec![];
            for (i, b) in funcs.iter().zip(bodies) {
                let Some(&whose) = self.rounds.get(i) else { continue };
                opt::each(&b.code, &mut |x| if let Inst::Cores { f, .. } = x { more.push((*f, whose)) });
            }
            let known = self.rounds.len();
            self.rounds.extend(more);
            if self.rounds.len() == known {
                break;
            }
        }
        let mut todo: Vec<usize> = todo.into_iter().map(|t| t.0).collect();
        while let Some(f) = todo.pop() {
            if found.insert(f) {
                opt::each(&at[&f].code, &mut |i| if let Inst::Call(_, g, ..) = i { todo.push(*g) });
            }
        }
        found
    }
    /// The number of the runtime call that `location` was asked about last.
    pub(super) fn last_call(&self) -> i64 {
        self.operations.len() as i64
    }
    pub(super) fn location(&mut self, i: &Inst, body: &Body) -> Option<u32> {
        if let Inst::Runtime(_, name, _, site) = i {
            if *name != "retain" {
                self.operations.push((*name, place(i, body).unwrap_or(0), *site));
                return Some(self.first_call + self.operations.len() as u32 - 1);
            }
        }
        place(i, body)
    }
    /// The same call has a sampling location and a failure site. The latter includes
    /// the calls through which it was copied, even if the sample has no line.
    pub(super) fn trace_site(&self, loc: u32) -> u32 {
        loc.checked_sub(self.first_call).and_then(|i| self.operations.get(i as usize)).map_or(loc, |o| o.2)
    }
    fn start(self, code: &Code) -> Timer {
        let mut functions = HashMap::new();
        for (&i, &id) in &code.funcs {
            if let Some(&k) = self.functions.get(&i).or(self.rounds.get(&i)) { functions.insert(id, k); }
        }
        for (k, &id) in code.tests.iter().enumerate() {
            functions.insert(id, self.functions.len() + k);
        }
        // Both instructions and library calls can be copied into another function.
        let source = |mut loc: u32| {
            while let Some(&crate::ir::Site::Inside(inner, _)) = code.locs.1.as_ref().and_then(|c| c.sites.get(loc as usize)) {
                loc = inner;
            }
            let k = self.starts.partition_point(|s| s.0 <= loc).checked_sub(1)?;
            Some((k, code.locs.0.get(loc as usize)?.1))
        };
        let mut spans = vec![];
        let check = cfg!(debug_assertions) || std::env::var_os("CHECK_PROFILE").is_some();
        for (id, size, sources) in &self.sources {
            let base = code.module.get_finalized_function(*id) as usize;
            let mut known = vec![];
            for &(start, end, loc) in sources {
                let loc = loc.checked_sub(self.first_call).and_then(|i| self.operations.get(i as usize)).map_or(loc, |o| o.1);
                if let Some((k, line)) = source(loc) {
                    known.push((start, end, Site::Line(k, line)));
                }
            }
            // Only the function is known.
            let own = functions.get(id).map_or(Site::Other, |&k| Site::Line(k, 0));
            // What each call does before the first block, such as saving registers, counts for the line where the function begins.
            let first = self.blocks[id].first().map_or(*size, |&b| b);
            let begin = functions.get(id).map_or(own, |&k| Site::Line(k, self.starts[k].3));
            let mut at = 0;
            let before = (first > 0).then_some((0, first, Some(begin)));
            let mut add = |start: u32, end: u32, site| {
                if start < end { spans.push((base + start as usize, base + end as usize, site)); }
            };
            let mut filled = fill(&known, &self.blocks[id], *size);
            branches(&mut filled, &self.blocks[id], &self.edges[id]);
            for (start, end, site) in before.into_iter().chain(filled).chain([(*size, *size, None)]) {
                // Code that nobody told us about only makes a profile less exact. Our tests want to know.
                assert!(start == at || !check, "a profile has to know all code of a function, but {at} is followed by {start}");
                add(at, start, own);
                add(start.max(at), end, site.unwrap_or(own));
                at = at.max(end);
            }
        }
        spans.sort_unstable_by_key(|s| s.0);
        let calls = self.operations.iter().map(|&(name, loc, _)| (0, 0, Site::Call(name, source(loc))));
        let n = spans.len();
        let (ranges, sites) = spans.into_iter().chain(calls).map(|(start, end, site)| {
            (Range { start, end, hits: AtomicU64::new(0) }, site)
        }).unzip();
        // A signal on another core may still be finishing when we print.
        // The CLI makes just one table and it lives until process exit.
        RANGES.set(ranges).ok().expect("one profile per command");
        let table = RANGES.get().unwrap();
        if unsafe { profile_start(table.as_ptr(), n) } != 0 {
            eprintln!("could not start profiler: {}", std::io::Error::last_os_error());
            std::process::exit(2);
        }
        Timer { profile: self, sites, start: Instant::now() }
    }
}

#[repr(C)]
struct Range {
    start: usize,
    end: usize,
    hits: AtomicU64,
}
static RANGES: OnceLock<Vec<Range>> = OnceLock::new();
extern "C" {
    fn profile_start(table: *const Range, code: usize) -> i32;
    fn profile_stop() -> u64;
    fn rt_call_place() -> *mut i64;
}
/// Where this thread keeps the number of the runtime call that it is in.
pub(super) fn call_place() -> i64 {
    unsafe { rt_call_place() as i64 }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Site {
    Line(usize, u32),
    Call(&'static str, Option<(usize, u32)>),
    Other,
}

pub struct Timer {
    profile: Profile,
    sites: Vec<Site>,
    start: Instant,
}

impl Drop for Timer {
    fn drop(&mut self) {
        let other = unsafe { profile_stop() };
        let seconds = self.start.elapsed().as_secs_f64();
        let files = FILES.get().unwrap();
        let mut rows = BTreeMap::<String, BTreeMap<u32, u64>>::new();
        // Count a line together with its library calls for the suggestion. Keep
        // the breakdown below exclusive so every sample appears just once.
        let mut focus = BTreeMap::new();
        let mut total = 0;
        let hits = RANGES.get().unwrap().iter().map(|r| r.hits.load(Ordering::Relaxed));
        for (site, n) in self.sites.iter().copied().zip(hits).chain([(Site::Other, other)]) {
            if n == 0 { continue; }
            total += n;
            let at = match site {
                Site::Line(k, line) => Some((k, line)),
                Site::Call(_, at) => at,
                Site::Other => None,
            };
            if let Some((k, line)) = at.filter(|&(k, line)| self.profile.starts[k].2 != 0 && line != 0) {
                let counts = focus.entry((k, line)).or_insert_with(BTreeMap::new);
                let op = if let Site::Call(name, _) = site { name } else { "" };
                *counts.entry(op).or_insert(0u64) += n;
            }
            let (label, line) = match site {
                Site::Line(k, line) => {
                    let (_, name, file, first) = &self.profile.starts[k];
                    if *file == 0 {
                        let mut label = format!("{name:<16} in the library");
                        if let Some(&Some((f, l))) = self.profile.callers.get(&k) {
                            label += &format!(", called from {}:{l}", files[f]);
                        }
                        (label, 0)
                    } else {
                        (format!("{name:<16} {}:{first}", files[*file]), line)
                    }
                }
                Site::Call(name, at) => {
                    let (f, l) = at.map_or((0, 0), |(k, l)| (self.profile.starts[k].2, l));
                    let name = match name {
                        "sort_by" => "sortBy",
                        "unique" => "copy list",
                        "slice_list" => "slice",
                        n => n,
                    };
                    let mut label = format!("{name:<16} in the library");
                    if f != 0 { label += &format!(", called from {}:{l}", files[f]); }
                    (label, 0)
                }
                Site::Other => ("unknown".to_string(), 0),
            };
            *rows.entry(label).or_default().entry(line).or_default() += n;
        }
        let mut digits = total.to_string();
        for i in (1..digits.len()).rev().skip(2).step_by(3) { digits.insert(i, ','); }
        eprintln!("{seconds:.2} s, {digits} samples");
        let percent = |n: u64| n as f64 * 100.0 / total as f64;
        let mut rows: Vec<_> = rows.into_iter().map(|(label, lines)| (label, lines.values().sum::<u64>(), lines)).collect();
        if total < 100 {
            eprintln!("Try a longer run for a clearer CPU profile.");
        } else if let Some(((k, line), counts)) = focus.into_iter().max_by_key(|(_, c)| c.values().sum::<u64>()) {
            let (_, name, file, _) = &self.profile.starts[k];
            let most = counts.iter().max_by_key(|(_, n)| **n).unwrap().0;
            let action = match *most {
                "sort" | "sort_by" => "sorting once and reusing the result",
                "unique" | "slice_list" | "push" | "list" | "release" => "reusing a list instead of making a fresh one each time",
                "concat" | "int_text" | "float_text" => "building text once and reusing it",
                "find_int" | "find_text" => "saving the result of repeated lookups",
                _ => "computing repeated values once",
            };
            eprintln!("Try {action} in {name} at {}:{line} ({:.1} % including library calls).", files[*file], percent(counts.values().sum()));
        } else {
            eprintln!("Try profiling a smaller part of the program to isolate the library work.");
        }
        rows.sort_by_key(|r| std::cmp::Reverse(r.1));
        for (label, n, lines) in rows {
            let mut row = format!("{:5.1} %  {label}", percent(n));
            let mut lines: Vec<_> = lines.into_iter().collect();
            lines.sort_by_key(|l| std::cmp::Reverse(l.1));
            for (line, hits) in lines.into_iter().filter(|l| l.0 != 0).take(3) {
                row += &format!("   line {line}: {:.1} %", percent(hits));
            }
            eprintln!("{row}");
        }
    }
}

/// Each runtime call that is left in `main` and what it calls, with the line that a profile shows for it, and the profile.
#[cfg(test)]
fn operations(source: &str) -> (Vec<(&'static str, u32)>, HashMap<String, Option<u32>>) {
    let mut project = crate::project::Project::open("", false);
    project.add("main", source);
    let mut out = (vec![], HashMap::new());
    project.checked(|p| {
        let (mut profile, mut locs) = (Profile::default(), Locs(vec![], Some(crate::ir::Calls { profiling: true, ..Default::default() }), 0));
        let funcs: Vec<usize> = (0..p.funcs.len()).collect();
        let bodies: Vec<Body> = funcs.iter().map(|&i| {
            profile.function(p, &mut locs, i);
            crate::ir::Lower::func(p, &mut locs, i)
        }).collect();
        profile.calls(&locs, &bodies, &[]);
        let main = funcs.iter().copied().find(|&i| p.names.plain(p.funcs[i].1.name) == "main").unwrap();
        let (bodies, _) = opt::program(p, &mut locs, &funcs, bodies, &mut [], |i| i == main, true);
        for b in &bodies {
            assert!(b.origins.is_empty() || b.origins.len() == b.regs.len());
            opt::each(&b.code, &mut |i| {
                let before = profile.operations.len();
                profile.location(i, b);
                out.0.extend(profile.operations[before..].iter().map(|&(name, loc, _)| (name, locs.0[loc as usize].1)));
            });
        }
        out.1 = profile.callers.iter().map(|(&k, at)| (profile.starts[k].1.clone(), at.map(|a| a.1))).collect();
    }).unwrap();
    out
}
#[test]
fn operations_keep_their_lines_when_registers_get_new_numbers() {
    let (found, _) = operations(r#"function change(xs: int[], i: int): int[] {
  let ys = xs
  ys[i] = i
  return ys
}
function shout(s: string): string {
  return s.toUpperCase()
}
function main() uses Console {
  const n = parseInt(args()[0])
  let xs: int[] = []
  for (let i = 0; i < 9; i++) xs.push(i)
  let t = 0
  for (let i = 0; i < n; i++) {
    const changed = change(xs, i)
    t += changed[3]
    const s = `${i} and`
    t += (s + s).length
  }
  let wide = 0
  for (let i = 0; i < n; i++) wide += i * 3 % 7
  console.log(t, wide, shout("a"))
}
"#);
    let lines = |name: &str| {
        let mut lines: Vec<u32> = found.iter().filter(|o| o.0 == name).map(|o| o.1).collect();
        lines.sort();
        lines.dedup();
        lines
    };
    assert_eq!(lines("unique"), [3], "{found:?}");
    assert_eq!(lines("parse_int"), [10], "{found:?}");
    assert!(lines("int_text").contains(&17), "{found:?}");
    assert!(lines("concat").contains(&18), "{found:?}");
}
/// `operations` looks whether each register has an origin.
#[test]
fn a_loop_that_fills_a_map_has_an_origin_for_each_register() {
    operations(r#"function main() uses Console {
  const n = parseInt(args()[0])
  let m: Record<int, int> = {}
  for (let i = 0; i < n; i++) m[i * 7 % 1000] = i
  console.log(m.length)
}
"#);
}
#[test]
fn guards_on_arithmetic_choices_keep_register_origins_aligned() {
    operations(r#"function main() uses Console {
  let n = parseInt(args()[0])
  while (n > 1) n = n % 2 == 0 ? Math.trunc(n / 2) : 3 * n + 1
  console.log(n)
}
"#);
}
#[test]
fn only_the_one_caller_of_a_library_function_is_named() {
    let (_, callers) = operations(r#"function once(s: string): int {
  return s.split("b").length + s.trim().length
}
function main() uses Console {
  const s = args()[0]
  const by = args()[1]
  console.log(once(s), s.replaceAll("b", by), s.padStart(9), s.padStart(8))
}
"#);
    // The library's `replaceAll` calls `split` too.
    assert_eq!(callers.get("split"), Some(&None), "{callers:?}");
    assert_eq!(callers.get("padStart"), Some(&None), "{callers:?}");
    assert_eq!(callers.get("trim"), Some(&Some(2)), "{callers:?}");
    assert_eq!(callers.get("replaceAll"), Some(&Some(7)), "{callers:?}");
}
