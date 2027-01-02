//! The form between the syntax tree and machine code. Both backends translate it one
//! instruction at a time, so everything that decides what a program means is in here:
//! the order of evaluation, what fails, and when memory is shared, copied and freed.
//!
//! Memory works by counting. Reading a variable only borrows its value. Storing a value,
//! or returning it, takes a count of its own, and a variable gives its count back at the
//! end of its block. When a variable is read for the last time in `x = f(x)` or
//! `return f(x)`, its count moves along, so `f` can change the value in place.
use crate::built::{of_enum, within, Name, Wanted};
use crate::check::*;
use crate::syntax::*;
use std::collections::HashMap;
use std::rc::Rc;

pub type R = u32;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Bin {
    // These stop the program on overflow or division by zero.
    Add, Sub, Mul, Div, Rem,
    // These are for numbers that are known to be fine.
    AddFast, SubFast, MulFast, DivFast, RemFast,
    /// A loop's unsigned trip count (end minus start, or zero) and its wrapping index offsets.
    Distance,
    /// The lowest 64 bits of the result.
    AddWrap, SubWrap, MulWrap,
    /// On all 64 bits. A shift is by 0 to 63, and to the right it keeps the sign.
    And, Or, Xor, Left, Right,
    Eq, Ne, Lt, Le, Gt, Ge,
    FAdd, FSub, FMul, FDiv, FMin, FMax,
    FEq, FNe, FLt, FLe, FGt, FGe,
}

impl Bin {
    pub fn takes_ints(self) -> bool { !matches!(self, Bin::FAdd | Bin::FSub | Bin::FMul | Bin::FDiv | Bin::FMin | Bin::FMax | Bin::FEq | Bin::FNe | Bin::FLt | Bin::FLe | Bin::FGt | Bin::FGe) }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Un {
    Not, FNeg, FAbs, Sqrt, Floor, Ceil, ToFloat, ToSingle, Round,
    /// The place of a bit from 0 to 63, or 64 and -1 if there is none, and how many are set.
    LowestBit, HighestBit, CountBits,
}
impl Un {
    /// Whether the result is an Int.
    pub fn gives_int(self) -> bool { matches!(self, Un::Not | Un::LowestBit | Un::HighestBit | Un::CountBits) }
}

/// A slot of an item: the type of the list, how far into the item, and how it is stored.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Spot {
    pub list: u32,
    pub from: u32,
    pub cell: Cell,
}
/// Stands for the type of a list when the item is a byte of a text.
const TEXT: u32 = u32::MAX;

/// One packed operation. Load and Store use the current index in a list.
/// Arithmetic operands are positions in this sequence, in evaluation order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Packed {
    Load(R),
    Splat(R),
    Number(f64),
    Bin(Bin, usize, usize, u32),
    Store(R, usize),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Inst {
    Int(R, i64),
    Float(R, f64),
    /// The address of a literal.
    Text(R, Rc<str>),
    /// One slot of an outside constant, by declaration and position.
    Table(R, usize, usize),
    /// The address of the description of a list type.
    Desc(R, u32),
    /// A place in the stack frame for a list with up to `room` items of `size` bytes. It has a
    /// header only if something reads that. One that `varies` can also move to the heap, and its
    /// address tells the runtime which of the two it is.
    Stack { r: R, list: u32, room: i64, size: i64, header: bool, varies: bool },
    Copy(R, R),
    Bin(Bin, R, R, R, u32),
    Un(Un, R, R),
    /// Reads or writes a part of an item: the item's address, and how far after it.
    Load(R, R, Spot),
    Store(R, Spot, R),
    /// The length of a text or list.
    Len(R, R),
    /// The address of an item, given the list or text, the index and the bytes per item.
    Item(R, R, R, u32, u32),
    /// Checked borrowed item: result, data, index, length, stride and location. Only after optimization.
    Row(R, R, R, R, u32, u32),
    /// The same without a check, for an index that is known to be good.
    KnownItem(R, R, R, u32),
    /// The last number on both sorts of calls remembers who called whom.
    Call(Vec<R>, usize, Vec<R>, u32),
    Runtime(Option<R>, &'static str, Vec<R>, u32),
    /// Calls a function of the program around this one, given by its address.
    Given(Vec<R>, i64, Vec<R>, u32),
    /// Calls `f`, which does some of the rounds of a loop, for all of them. The cores share that
    /// work. `outs` are either bounded counts or pairs of a sum and its size.
    /// If `parallel` is present and false, call the function directly. With `alone`, its rounds make lists, each core in its own heap.
    /// With `tree`, `f` opens and closes calls of a function that calls itself, see `tree`. `outs` are then the result and whether there is one.
    Cores { f: usize, args: Vec<R>, from: R, to: R, outs: Vec<R>, counts: bool, alone: bool, tree: bool, parallel: Option<R> },
    /// Advance the index by full vectors. The original loop does the tail.
    Wide { i: R, end: R, cell: Cell, ops: Vec<Packed> },
    If(R, Vec<Inst>, Vec<Inst>),
    /// Counts all rounds of the loop right after it at once, from the first number up to the
    /// second. Only code that counts its steps needs it.
    Rounds(R, R),
    /// Up to where a loop from the second to the third number can count before the steps are used up, or the third.
    /// `budget` adds these two for the loop right after it, only in code that counts its steps.
    Until(R, R, R),
    /// Takes the steps of a loop where it is left: from its first number to the one it is at. At its limit (`true`) that
    /// can be one more than there are, which stops the program.
    Spent(R, R, bool, Option<u32>),
    /// Takes the steps that are left into a register, where the loop right after it and all loops in that count them,
    /// and puts them back. `budget` adds these too, where the number of rounds isn't known.
    Borrow(R),
    Settle(R),
    Loop(Vec<Inst>, Option<u32>),
    Break,
    Continue,
    Return(Vec<R>),
}

#[derive(Clone, PartialEq)]
pub struct Body {
    /// Whether each register holds a Float. The first ones are the parameters.
    pub regs: Vec<bool>,
    /// For a profile only, where each register was made, before optimization.
    pub origins: Vec<u32>,
    /// Which of them only hold numbers of 32 bits, as far as `single` found out.
    pub single: Vec<bool>,
    pub params: usize,
    pub returns: Vec<bool>,
    pub code: Vec<Inst>,
}
impl Body {
    /// Live games can replace integer rules independently of their callers.
    pub fn rule(&self) -> bool {
        (1..=998).contains(&self.params) && self.returns == [false] && !self.regs[..self.params].contains(&true)
    }

    /// Registers that were added after lowering have no origin. Whoever adds some calls this before the next one does.
    pub fn new_origins(&mut self) {
        if !self.origins.is_empty() {
            self.origins.resize(self.regs.len(), 0);
        }
    }
    pub fn is_single(&self, r: R) -> bool {
        self.single.get(r as usize) == Some(&true)
    }
}

/// Where in the source each `loc` is: a file and a line. The last field is the number of the first one, and only what has no calls
/// can have another one than 0.
#[derive(Default)]
pub struct Locs(pub Vec<(usize, u32)>, pub Option<Calls>, pub u32);

#[derive(Default)]
pub struct Calls {
    pub profiling: bool,
    pub sites: Vec<Site>,
    /// The function made for a named argument and the name it calls.
    pub wrappers: HashMap<usize, Sym>,
}

/// For a trace, a location can also stand for a call or for a location
/// copied into a caller. Both numbers refer to earlier locations.
pub enum Site {
    Line,
    Call(u32),
    Inside(u32, u32),
}
pub const NO_CALL: u32 = u32::MAX;
/// Runtime functions that take steps if they have much to do. Code with a step limit says where it is before it calls one.
pub const TAKE_STEPS: [&str; 27] = [
    "append", "concat", "expect_values", "file_exists", "find", "hash_list", "hash_text", "insert", "is_int", "list_eq", "list_same", "parse_int",
    "parse_int_or", "remove", "reverse", "rows_eq", "show", "slice", "slice_list", "sort", "sort_by", "text_cmp", "text_eq", "text_file",
    "list_files", "read_file", "write_file",
];

impl Locs {
    fn profiling(&self) -> bool {
        self.1.as_ref().is_some_and(|c| c.profiling)
    }
    pub fn add(&mut self, at: (usize, u32), site: Site) -> u32 {
        let id = self.2 + self.0.len() as u32;
        self.0.push(at);
        if let Some(calls) = &mut self.1 {
            calls.sites.push(site);
        }
        id
    }
}

/// Runtime functions that aren't builtins: parameters and result, `i` or `f`.
const INTERNAL: [(&str, &str, &str); 52] = [
    ("slice", "iii", "i"),
    ("slice_eq", "iiii", "i"),
    ("slice_list", "iiii", "i"),
    ("append", "iii", "i"),
    ("reverse", "ii", "i"),
    ("find", "iii", "i"),
    ("char_at", "iii", "i"),
    ("fmod", "ff", "f"),
    ("parse_float", "i", "f"),
    ("parse_single", "i", "f"),
    ("checked_single", "ii", "f"),
    ("sort_by", "iii", "i"),
    ("empty_list", "", "i"),
    ("find_int", "ii", "i"),
    ("find_text", "ii", "i"),
    ("known", "ii", "i"),
    ("insert", "iii", "i"),
    ("retain", "i", ""),
    ("release", "i", ""),
    // For lists in the stack frame, see `small`.
    ("keep", "i", ""),
    ("leave", "i", ""),
    ("copy_words", "iii", ""),
    ("list", "ii", "i"),
    ("reuse", "ii", "i"),
    ("cut", "ii", "i"),
    ("extend", "iii", "i"),
    ("fits_extend", "iii", "i"),
    ("fits_lists", "ii", "i"),
    ("unique", "ii", "i"),
    ("push", "ii", "i"),
    ("remove", "iii", "i"),
    ("shorten", "ii", "i"),
    ("fail", "ii", ""),
    ("last", "i", "i"),
    ("concat", "ii", "i"),
    ("text_eq", "ii", "i"),
    ("text_cmp", "ii", "i"),
    ("int_text", "i", "i"),
    ("bool_text", "i", "i"),
    ("show", "ii", "i"),
    ("float_text", "f", "i"),
    ("single_text", "f", "i"),
    ("list_eq", "ii", "i"),
    ("rows_eq", "ii", "i"),
    ("hash_int", "ii", "i"),
    ("hash_float", "if", "i"),
    ("hash_text", "ii", "i"),
    ("hash_list", "ii", "i"),
    ("sort", "i", "i"),
    ("to_int", "f", "i"),
    ("expect", "i", ""),
    ("expect_values", "iii", ""),
];
/// Describes a type to `rt_show`. A plain type is one letter. Another one is `r` and the number
/// of a description, starting at zero. A string case can contain a newline, so each
/// description starts with its size in bytes.
fn shape_of(p: &Program, t: Ty) -> String {
    fn part(p: &Program, t: Ty, seen: &mut Vec<Ty>) -> String {
        match t {
            Ty::Int => "i".into(),
            Ty::Float if p.single => "s".into(),
            Ty::Float => "f".into(),
            Ty::Bool => "b".into(),
            Ty::Text => "t".into(),
            t => {
                let k = seen.iter().position(|&x| x == t).unwrap_or_else(|| {
                    seen.push(t);
                    seen.len() - 1
                });
                format!("r{k}")
            }
        }
    }
    let name = |n: Sym| {
        let n = p.names.plain(n);
        format!("{}:{n}", n.len())
    };
    let mut seen = vec![t];
    let mut out = String::new();
    let mut k = 0;
    while let Some(&t) = seen.get(k) {
        k += 1;
        let description = match t {
            Ty::Struct(s) => {
                let one = |f: &(Sym, Ty, usize)| format!("{}{} {},", name(f.0), f.2, part(p, f.1, &mut seen));
                format!("S{}", p.types.structs[s as usize].fields.iter().map(one).collect::<String>())
            }
            Ty::Enum(e) => {
                let strings = p.enums[e as usize].1.strings;
                let info = &p.types.enums[e as usize];
                let mut s = format!("{}{}", if strings { 'U' } else { 'E' }, name(info.name));
                for c in &info.cases {
                    s += &name(c.name);
                    for (k, f) in c.fields.iter().enumerate() {
                        s += &format!("{} {}{},", f.1, if c.boxed[k] { "B" } else { "" }, part(p, p.types.held(c, k), &mut seen));
                    }
                    s.push(';');
                }
                s
            }
            Ty::List(l) => format!("L{}", part(p, p.types.item(l), &mut seen)),
            Ty::Map(m) => {
                let (key, value) = p.types.map(m);
                format!("M{},{}", part(p, key, &mut seen), part(p, value, &mut seen))
            }
            _ => unreachable!(),
        };
        out += &format!("{}:{description}\n", description.len());
    }
    out
}

/// Builtins that take one more argument, the source location, because they can fail.
const CAN_FAIL: [&str; 10] = ["read_input", "read_line", "args", "text_file", "read_file", "list_files", "write_file", "file_exists", "parse_int", "checked_float"];

/// Each runtime function's parameters and result. `true` stands for a Float.
pub fn runtime_functions() -> Vec<(&'static str, Vec<bool>, Option<bool>)> {
    let kinds = |s: &str| s.chars().map(|c| c == 'f').collect::<Vec<_>>();
    let mut v: Vec<_> = INTERNAL.iter().map(|&(n, a, r)| (n, kinds(a), kinds(r).first().copied())).collect();
    for (k, (_, params, ret, _, n)) in BUILTINS.iter().copied().enumerate() {
        // Two names can stand for the same function.
        if BUILTINS[..k].iter().any(|b| b.4 == n) || inline(n).is_some() {
            continue;
        }
        let mut a: Vec<bool> = params.iter().map(|&t| t == Ty::Float).collect();
        a.extend(CAN_FAIL.contains(&n).then_some(false));
        a.extend(LISTS.contains(&n).then_some(false));
        v.push((n, a, (ret != Ty::Unit).then_some(ret == Ty::Float)));
    }
    v.push(("print", vec![false], None));
    v
}

/// The functions with `declare`, which a program in Rust can put its own in place of.
pub(crate) fn wanted(p: &Program, names: &Names) -> Vec<(usize, Wanted)> {
    let declared = p.funcs.iter().enumerate().filter(|(_, f)| f.1.declared);
    declared.map(|(i, (_, f))| {
        let sig = &p.signatures[i];
        let params = sig.params.iter().flat_map(|q| p.types.slots(q.1)).collect();
        let all = [sig.params.iter().flat_map(|q| paths(p, names, q.1)).collect(), paths(p, names, sig.ret)];
        (i, Wanted { name: names.get(f.name).into(), line: f.line, params, ret: p.types.slots(sig.ret), names: all })
    }).collect()
}
/// What each slot of a type is called.
fn paths(p: &Program, names: &Names, t: Ty) -> Vec<Name> {
    match t {
        Ty::Struct(s) => p.types.structs[s as usize].fields.iter().flat_map(|f| within(names.get(f.0), paths(p, names, f.1))).collect(),
        Ty::Enum(e) => of_enum(p.types.enums[e as usize].cases.iter().map(|c| names.get(c.name).into()).collect(), p.types.slots(t).len(), p.types.enums[e as usize].cases.iter().flat_map(|c| &c.fields).map(|&(t, at)| (at, paths(p, names, t)))),
        _ => vec![Name::default(); p.types.slots(t).len()],
    }
}
/// A function that only calls the one of the program around it that `at` stands for.
fn given_body(p: &Program, i: usize, at: i64) -> Body {
    let floats = |t| p.types.slots(t).iter().map(|&s| s == Slot::Float).collect::<Vec<_>>();
    let mut regs: Vec<bool> = p.signatures[i].params.iter().flat_map(|q| floats(q.1)).collect();
    let (params, returns) = (regs.len(), floats(p.signatures[i].ret));
    regs.extend(&returns);
    let outs: Vec<R> = (params as R..regs.len() as R).collect();
    let code = vec![Inst::Given(outs.clone(), at, (0..params as R).collect(), NO_CALL), Inst::Return(outs)];
    Body { regs, origins: vec![], single: vec![], params, returns, code }
}

fn inline(name: &str) -> Option<Un> {
    Some(match name {
        "sqrt" => Un::Sqrt,
        "lowest_bit" => Un::LowestBit,
        "highest_bit" => Un::HighestBit,
        "count_bits" => Un::CountBits,
        _ => return None,
    })
}

#[derive(Clone, Debug)]
struct Val {
    ty: Ty,
    regs: Vec<R>,
    /// Whether this value has a count of its own, which someone has to give back.
    owned: bool,
}

/// Something that gives back its counts when its block ends.
struct Live {
    /// `None` for a value that an expression is still holding on to.
    name: Option<Sym>,
    ty: Ty,
    regs: Vec<R>,
    owned: bool,
}

#[derive(Clone, Copy)]
enum Step<'p> {
    Statement(&'p Stmt),
    Advance(R, R),
}

/// What `break` and `continue` in a loop's body need to know about the loop.
struct Round<'p> {
    /// How much of `live` was there when the body began.
    live: usize,
    /// What the loop does after each round.
    step: Option<Step<'p>>,
    /// Where the step says that it left the loop around this one, see `Head`.
    left: R,
}
/// The condition of a loop (or its step, where only `continue` puts it). What leaves a round in there belongs to the loop around it, but the
/// instructions are inside of this one. So they say in `left` what it was, end this one, and what comes after it does the rest.
#[derive(Clone, Copy)]
struct Head {
    left: R,
    live: usize,
}

/// Where a changeable value is.
enum Home {
    Regs(Vec<R>),
    /// The address of an item, the type of its list, and which of its slots is the first.
    Memory(R, u32, u32),
}

pub struct Lower<'p, 'a> {
    p: &'p Program<'a>,
    locs: &'p mut Locs,
    given: Option<&'p HashMap<usize, i64>>,
    file: usize,
    here: u32,
    /// The line of what is being lowered, for operations that can run out of steps.
    line: u32,
    origins: Vec<u32>,
    regs: Vec<bool>,
    code: Vec<Inst>,
    live: Vec<Live>,
    /// How many names at the start of `live` are parameters.
    params: usize,
    /// The loops whose body this is in.
    loops: Vec<Round<'p>>,
    head: Option<Head>,
    /// The registers of a `Head` that something in it uses.
    left: Vec<R>,
    /// Variables whose value may move out on their next read: position in `live`, and slots.
    movable: Vec<(usize, usize, usize)>,
    moved: Vec<(usize, usize, usize)>,
    /// Variables whose lists loops go through without holding on to them: positions in `live`.
    lent: Vec<usize>,
    ret: Ty,
    /// The parameters that go back to the caller, which come first in `live`.
    refs: &'p [usize],
}

#[cfg(test)]
thread_local! {
    static BLOCK_CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[test]
fn prefix_and_suffix_need_no_temporary_text() {
    let mut project = crate::project::Project::open("", false);
    project.add("text", "function sample(): boolean { return \"abc\".endsWith(\"c\") }");
    project.checked(|p| {
        for name in ["startsWith", "endsWith"] {
            let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == name).unwrap();
            let b = Lower::func(p, &mut Locs::default(), i);
            let mut direct = false;
            crate::opt::each(&b.code, &mut |i| {
                assert!(!matches!(i, Inst::Runtime(_, "slice", _, _)));
                direct |= matches!(i, Inst::Runtime(_, "slice_eq", _, _));
            });
            assert!(direct);
        }
    }).unwrap();
}

#[test]
fn only_a_whole_list_can_share_its_slice() {
    let mut project = crate::project::Project::open("", false);
    project.add("slices", "function all(xs: int[]): int[][] { return [xs.slice(), xs.slice(0), xs.slice(0, xs.length)] }
        function part(xs: int[], ys: int[], i: int): int[][] { return [xs.slice(1), xs.slice(i), xs.slice(0, ys.length)] }");
    project.checked(|p| {
        for (name, copies) in [("all", 0), ("part", 3)] {
            let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == name).unwrap();
            let b = Lower::func(p, &mut Locs::default(), i);
            let slices = b.code.iter().filter(|i| matches!(i, Inst::Runtime(_, "slice_list", ..))).count();
            assert_eq!(slices, copies, "{name}");
        }
    }).unwrap();
}

#[test]
fn only_plain_records_and_one_integer_list_use_rows_eq() {
    let mut project = crate::project::Project::open("", false);
    project.add("rows", "
        type Row = { ok: boolean, a: int, xs: int[], b: int }
        type Flat = { ok: boolean, n: int }
        type Pair = { left: int[], right: int[] }
        type Float = { xs: number[] }
        enum Choice { No, Yes(int) }
        type Tagged = { x: Choice }
        function rows(a: Row[], b: Row[]): boolean { return a != b }
        function flat(a: Flat[], b: Flat[]): boolean { return a == b }
        function pair(a: Pair[], b: Pair[]): boolean { return a == b }
        function decimal(a: Float[], b: Float[]): boolean { return a == b }
        function tagged(a: Tagged[], b: Tagged[]): boolean { return a == b }
        function text(a: string[], b: string[]): boolean { return a == b }");
    project.checked(|p| {
        for name in ["rows", "flat", "pair", "decimal", "tagged", "text"] {
            let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == name).unwrap();
            let b = Lower::func(p, &mut Locs::default(), i);
            let mut calls = vec![];
            crate::opt::each(&b.code, &mut |i| {
                if let Inst::Runtime(_, f @ ("list_eq" | "rows_eq"), ..) = i { calls.push(*f); }
            });
            assert_eq!(calls, [if matches!(name, "rows" | "flat") { "rows_eq" } else { "list_eq" }], "{name}");
        }
    }).unwrap();
}

#[test]
fn literal_operands_are_checked_once() {
    let mut project = crate::project::Project::open("", false);
    let list = vec!["1"; 512].join(",");
    let map = (0..512).map(|i| format!("{i}: 1")).collect::<Vec<_>>().join(",");
    project.add("literals", &format!("function numbers(): int[] {{ return [{list}] }}
        function entries(): Record<int, int> {{ return {{{map}}} }}"));
    project.checked(|p| {
        for (name, operands) in [("numbers", 512), ("entries", 1024)] {
            let i = p.funcs.iter().position(|f| p.names.get(f.1.name) == name).unwrap();
            BLOCK_CHECKS.set(0);
            Lower::func(p, &mut Locs::default(), i);
            assert_eq!(BLOCK_CHECKS.get(), operands - 1);
        }
    }).unwrap();
}

impl<'p, 'a> Lower<'p, 'a> {
    fn new(p: &'p Program<'a>, locs: &'p mut Locs, file: usize, ret: Ty) -> Self {
        Lower {
            p, locs, file, ret, given: None, here: 0, line: 0, origins: vec![], refs: &[], regs: vec![], code: vec![], live: vec![], params: 0, loops: vec![], head: None, left: vec![], movable: vec![], moved: vec![], lent: vec![],
        }
    }
    pub fn func(p: &'p Program<'a>, locs: &'p mut Locs, i: usize) -> Body {
        Self::with_host(p, locs, i, None)
    }
    pub fn with_host(p: &'p Program<'a>, locs: &'p mut Locs, i: usize, given: Option<&'p HashMap<usize, i64>>) -> Body {
        if let Some(&at) = given.and_then(|g| g.get(&i)) {
            // Rust can also call the declaration itself by name.
            return given_body(p, i, at);
        }
        let (file, f) = (p.funcs[i].0, &p.funcs[i].1);
        let sig = &p.signatures[i];
        let mut l = Lower::new(p, locs, file, sig.ret);
        l.given = given;
        l.refs = &sig.refs;
        l.params = sig.params.len();
        for &(name, ty, mutable) in &sig.params {
            let regs = l.fresh(ty);
            l.live.push(Live { name: Some(name), ty, regs, owned: mutable });
        }
        let params = l.regs.len();
        l.tail(&f.body);
        l.finish(params)
    }
    pub fn test(p: &'p Program<'a>, locs: &'p mut Locs, i: usize) -> Body {
        let (file, t) = p.tests[i];
        let mut l = Lower::new(p, locs, file, Ty::Unit);
        l.tail(&t.body);
        l.finish(0)
    }
    fn finish(self, params: usize) -> Body {
        let types = &self.p.types;
        let mut slots = types.slots(self.ret);
        slots.extend(self.refs.iter().flat_map(|&i| types.slots(self.live[i].ty)));
        let returns = slots.iter().map(|&s| s == Slot::Float).collect();
        // Whoever adds registers other than with `reg` also has to make `origins` longer, with 0 for the new ones. After this, `new_origins`
        // would hide that some are missing, and later ones would have the origins of others.
        assert!(!self.locs.profiling() || !cfg!(any(test, debug_assertions)) || self.origins.len() == self.regs.len(), "each register needs an origin");
        Body { regs: self.regs, origins: self.origins, single: vec![], params, returns, code: self.code }
    }

    // ---- Small pieces ----

    fn reg(&mut self, float: bool) -> R {
        if self.locs.profiling() {
            self.origins.push(self.here);
        }
        self.regs.push(float);
        self.regs.len() as R - 1
    }
    fn fresh(&mut self, ty: Ty) -> Vec<R> {
        let slots = self.p.types.slots(ty);
        slots.iter().map(|&s| self.reg(s == Slot::Float)).collect()
    }
    fn emit(&mut self, i: Inst) {
        self.code.push(i);
    }
    fn repeat(&mut self, code: Vec<Inst>, line: u32) {
        // While evaluating constants a loop can be inlined into the initializer.
        // Keep its own line for the step limit even in that case.
        let at = (!self.p.tables.ready && !self.p.tables.values.is_empty()).then(|| self.loc(line));
        self.emit(Inst::Loop(code, at));
    }
    fn loc(&mut self, line: u32) -> u32 {
        let at = (self.file, line);
        if self.locs.0.last() == Some(&at) && !matches!(self.locs.1.as_ref().and_then(|c| c.sites.last()), Some(Site::Call(_))) {
            return self.locs.2 + self.locs.0.len() as u32 - 1;
        }
        self.locs.add(at, Site::Line)
    }
    fn int(&mut self, n: i64) -> R {
        let r = self.reg(false);
        self.emit(Inst::Int(r, n));
        r
    }
    fn desc(&mut self, list: u32) -> R {
        let r = self.reg(false);
        self.emit(Inst::Desc(r, list));
        r
    }
    fn runtime(&mut self, name: &'static str, args: Vec<R>, float: bool) -> R {
        let name = match name {
            "parse_float" if self.p.single => "parse_single",
            "checked_float" if self.p.single => "checked_single",
            _ => name,
        };
        let r = self.reg(float);
        let site = self.place_of(name);
        self.emit(Inst::Runtime(Some(r), name, args, site));
        if !float || !self.p.single {
            return r;
        }
        if name == "noise" {
            // Rounding could give 1, so this cuts it off after 24 bits instead.
            let (up, down, a, b) = (self.reg(true), self.reg(true), self.reg(true), self.reg(true));
            self.emit(Inst::Float(up, 16777216.0));
            self.emit(Inst::Float(down, 1.0 / 16777216.0));
            self.emit(Inst::Bin(Bin::FMul, a, r, up, 0));
            self.emit(Inst::Un(Un::Floor, b, a));
            self.emit(Inst::Bin(Bin::FMul, a, b, down, 0));
            return a;
        }
        self.round(r)
    }
    /// Only scripts have a step limit. In a program of its own the place of a call is for the list of calls.
    fn place_of(&mut self, name: &str) -> u32 {
        if self.locs.1.is_none() && self.line != 0 && TAKE_STEPS.contains(&name) { self.loc(self.line) } else { NO_CALL }
    }
    fn run(&mut self, name: &'static str, args: Vec<R>) {
        // A release has no result register. Keep the line that gives the value back
        // before inlining can make the outer call look like its only location.
        let site = if name == "release" && self.locs.profiling() { self.here } else { self.place_of(name) };
        self.emit(Inst::Runtime(None, name, args, site));
    }
    fn bin(&mut self, op: Bin, a: R, b: R, loc: u32) -> R {
        let float = matches!(op, Bin::FAdd | Bin::FSub | Bin::FMul | Bin::FDiv | Bin::FMin | Bin::FMax);
        let r = self.reg(float);
        self.emit(Inst::Bin(op, r, a, b, loc));
        if float { self.round(r) } else { r }
    }
    fn un(&mut self, op: Un, a: R) -> R {
        let r = self.reg(!op.gives_int());
        let op = if op == Un::ToFloat && self.p.single { Un::ToSingle } else { op };
        self.emit(Inst::Un(op, r, a));
        if op == Un::Sqrt { self.round(r) } else { r }
    }
    /// With 32-bit Floats, a value is rounded after each step. For + - * / and sqrt that gives
    /// exactly what 32-bit instructions do, and `single` puts those in, where it can.
    fn round(&mut self, r: R) -> R {
        if !self.p.single {
            return r;
        }
        let out = self.reg(true);
        self.emit(Inst::Un(Un::Round, out, r));
        out
    }
    /// Collects the instructions that `f` emits.
    fn inside<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> (Vec<Inst>, T) {
        let old = std::mem::take(&mut self.code);
        let t = f(self);
        (std::mem::replace(&mut self.code, old), t)
    }
    /// The place of item `i`, which has to exist.
    fn known_item(&mut self, l: u32, list: R, i: R) -> Home {
        let at = self.reg(false);
        self.emit(Inst::KnownItem(at, list, i, self.p.layout(l).size));
        Home::Memory(at, l, 0)
    }
    fn val(&self, ty: Ty, r: R) -> Val {
        Val { ty, regs: vec![r], owned: false }
    }
    fn refs(&self, ty: Ty) -> Vec<usize> {
        let s = self.p.types.slots(ty);
        (0..s.len()).filter(|&i| s[i].is_ref()).collect()
    }
    fn retain(&mut self, v: &Val) {
        for i in self.refs(v.ty) {
            self.run("retain", vec![v.regs[i]]);
        }
    }
    fn own(&mut self, mut v: Val) -> Val {
        if !v.owned {
            self.retain(&v);
            v.owned = true;
        }
        v
    }
    /// Gives back a value that turned out to be only read.
    fn done(&mut self, v: &Val) {
        if v.owned {
            for i in self.refs(v.ty) {
                self.run("release", vec![v.regs[i]]);
            }
        }
    }
    fn copy(&mut self, v: &Val) -> Vec<R> {
        let to = self.fresh(v.ty);
        for (&a, &b) in to.iter().zip(&v.regs) {
            self.emit(Inst::Copy(a, b));
        }
        to
    }
    fn release_from(&mut self, depth: usize) {
        for i in (depth..self.live.len()).rev() {
            if !self.live[i].owned || self.refs.contains(&i) {
                continue;
            }
            for k in self.refs(self.live[i].ty) {
                if !self.moved.iter().any(|m| m.0 == i && m.1 <= k && k < m.2) {
                    self.run("release", vec![self.live[i].regs[k]]);
                }
            }
        }
    }
    /// Leaves the function, once nothing else is left to release.
    fn leave(&mut self, mut regs: Vec<R>) {
        for &i in self.refs {
            regs.extend(&self.live[i].regs);
        }
        self.emit(Inst::Return(regs));
    }
    fn find(&self, n: Sym) -> Option<usize> {
        self.live.iter().rposition(|v| v.name == Some(n))
    }

    // ---- Blocks ----

    /// Only a reachable tail can supply the value of a block.
    fn statements(&mut self, b: &'p Block) -> bool {
        let exit = b.first_exit();
        let reachable = exit.map_or(&b.stmts[..], |i| &b.stmts[..=i]);
        for s in reachable {
            self.stmt(s);
        }
        exit.is_some()
    }
    /// The body of a function, whose value is returned.
    fn tail(&mut self, b: &'p Block) {
        let depth = self.live.len();
        let ends = self.statements(b);
        match b.tail.as_ref().filter(|_| !ends) {
            Some(e) => self.tail_expr(e),
            None => {
                self.release_from(0);
                let v = self.ret;
                // A body that ends in `return` never gets here, but still has to be complete.
                let v = self.fresh(v);
                self.leave(v);
            }
        }
        self.live.truncate(depth);
    }
    fn tail_expr(&mut self, e: &'p Expr) {
        match &e.kind {
            Kind::If(c, a, Some(b)) => {
                let c = self.expr(c, Ty::Bool).regs[0];
                let (x, _) = self.inside(|l| l.tail(a));
                let (y, _) = self.inside(|l| l.tail(b));
                self.emit(Inst::If(c, x, y));
            }
            Kind::Block(b) => self.tail(b),
            Kind::Match(x, arms) => {
                let depth = self.live.len();
                self.choose(x, arms, |l, b| l.tail(b));
                self.live.truncate(depth);
            }
            _ => self.ret(e),
        }
    }
    fn ret(&mut self, e: &'p Expr) {
        let old = std::mem::take(&mut self.movable);
        // After a `break` or `continue` in `e`, the function goes on, and needs its variables.
        let goes_on = e.leaves(false);
        for i in 0..if goes_on { 0 } else { self.live.len() } {
            let v = &self.live[i];
            let Some(n) = v.name else { continue };
            // Another variable of the same name could hide this one.
            if v.owned && !self.refs.contains(&i) && !self.lent.contains(&i) && self.find(n) == Some(i) && mentions(e, n) == 1 {
                self.movable.push((i, 0, v.regs.len()));
            }
        }
        let saved = self.moved.len();
        let v = self.owned(e, self.ret);
        self.release_from(0);
        self.leave(v.regs);
        self.moved.truncate(saved);
        self.movable = old;
    }
    /// A block whose value is used. The value is always owned.
    fn block(&mut self, b: &'p Block, want: Ty) -> Val {
        let depth = self.live.len();
        let old = std::mem::take(&mut self.movable);
        let ends = self.statements(b);
        let v = match b.tail.as_ref().filter(|_| !ends) {
            Some(e) => {
                let v = self.expr(e, want);
                let v = self.own(v);
                // The registers may be those of a variable that ends here.
                Val { regs: self.copy(&v), ..v }
            }
            None => Val { ty: if ends { Ty::Never } else { Ty::Unit }, regs: vec![], owned: true },
        };
        self.release_from(depth);
        self.live.truncate(depth);
        self.movable = old;
        v
    }
    /// Runs the first arm that fits. The matched value stays in `live`, because the names in
    /// the arms borrow its parts, also when an arm changes the variable that it came from.
    fn choose(&mut self, x: &'p Expr, arms: &'p [Arm], mut run: impl FnMut(&mut Self, &'p Block)) {
        // The caller holds a read-only parameter for the whole call. No arm can replace it.
        let borrowed = matches!(x.kind, Kind::Var(n) if self.find(n).is_some_and(|i| i < self.params && !self.live[i].owned && !self.refs.contains(&i)));
        let v = if borrowed { self.expr(x, Ty::Unit) } else { self.owned(x, Ty::Unit) };
        let v = Val { regs: self.copy(&v), ..v };
        self.live.push(Live { name: None, ty: v.ty, regs: v.regs.clone(), owned: v.owned });
        let single = |q: &Pattern| matches!(q, Pattern::Text(s) if byte_key(s).is_some());
        let key = (v.ty == Ty::Text && arms.iter().any(|a| a.patterns.iter().any(single))).then(|| self.text_key(v.regs[0]));
        let parts: Vec<_> = arms.iter().enumerate().map(|(i, arm)| {
            let last = i + 1 == arms.len();
            let (test, hit) = self.inside(|l| if last { 0 } else { l.fits(&v, key, &arm.patterns) });
            let depth = self.live.len();
            let mut boxes = vec![];
            if let Pattern::Any(name @ Some(_)) = arm.patterns[0] {
                self.live.push(Live { name, ty: v.ty, regs: v.regs.clone(), owned: false });
            }
            if let (Ty::Enum(e), Pattern::Case(n, Some(names), _)) = (v.ty, &arm.patterns[0]) {
                let e = &self.p.types.enums[e as usize];
                let case = &e.cases[e.find(*n).unwrap()];
                for (k, (name, &(ty, at))) in names.iter().zip(&case.fields).enumerate() {
                    let regs = v.regs[at..at + self.p.types.slots(ty).len()].to_vec();
                    if case.boxed[k] {
                        // Only the arm itself may look inside.
                        boxes.extend(name.map(|_| (self.live.len(), ty, regs[0])));
                    }
                    self.live.push(Live { name: *name, ty, regs, owned: false });
                }
            }
            let (body, _) = self.inside(|l| {
                for &(i, list, r) in &boxes {
                    let Ty::List(list) = list else { unreachable!() };
                    let first = l.int(0);
                    let at = l.known_item(list, r, first);
                    let v = l.read(&at, l.p.types.item(list));
                    l.live[i] = Live { name: l.live[i].name, ty: v.ty, regs: v.regs, owned: false };
                }
                run(l, &arm.body)
            });
            self.live.truncate(depth);
            (test, hit, body)
        }).collect();
        // The checker made sure that something fits, so the last arm needs no test.
        let mut rest = vec![];
        for (i, (mut test, hit, body)) in parts.into_iter().enumerate().rev() {
            if i + 1 == arms.len() {
                rest = body;
            } else {
                test.push(Inst::If(hit, body, rest));
                rest = test;
            }
        }
        self.code.extend(rest);
    }
    /// Whether any of the patterns fits.
    fn fits(&mut self, v: &Val, key: Option<R>, patterns: &[Pattern]) -> R {
        let out = self.int(0);
        for q in patterns {
            let hit = match q {
                Pattern::Any(_) => self.int(1),
                Pattern::Text(s) if v.ty == Ty::Text && byte_key(s).is_some() => {
                    let n = self.int(byte_key(s).unwrap());
                    self.bin(Bin::Eq, key.unwrap(), n, 0)
                }
                Pattern::Text(s) if v.ty == Ty::Text => {
                    let r = self.reg(false);
                    self.emit(Inst::Text(r, s.clone()));
                    self.runtime("text_eq", vec![v.regs[0], r], false)
                }
                Pattern::Int(_) | Pattern::Bool(_) | Pattern::Case(..) | Pattern::Text(_) => {
                    let n = match (q, v.ty) {
                        (Pattern::Int(n), _) => *n,
                        (Pattern::Bool(b), _) => *b as i64,
                        (Pattern::Text(s), Ty::Enum(e)) => self.text_case(e, s),
                        (Pattern::Case(n, ..), Ty::Enum(e)) => self.p.types.enums[e as usize].find(*n).unwrap() as i64,
                        _ => unreachable!(),
                    };
                    let n = self.int(n);
                    self.bin(Bin::Eq, v.regs[0], n, 0)
                }
            };
            if patterns.len() == 1 {
                return hit;
            }
            self.emit(Inst::If(hit, vec![Inst::Int(out, 1)], vec![]));
        }
        out
    }
    /// The number of the case that a string stands for.
    fn text_case(&self, e: u32, s: &str) -> i64 {
        self.p.types.enums[e as usize].find(self.p.names.find_text(s).unwrap()).unwrap() as i64
    }
    /// A case with its values. The slots that it doesn't use are always the same.
    fn case(&mut self, i: u32, case: Sym, args: &'p [Expr]) -> Val {
        self.case_of(i, case, args.iter().collect())
    }
    fn case_of(&mut self, i: u32, case: Sym, es: Vec<&'p Expr>) -> Val {
        let want: Vec<Ty> = {
            let e = &self.p.types.enums[i as usize];
            let c = &e.cases[e.find(case).unwrap()];
            (0..c.fields.len()).map(|k| self.p.types.held(c, k)).collect()
        };
        let mut vals = self.all_with(&es, &want, |_| true);
        let types = &self.p.types;
        let e = &types.enums[i as usize];
        let c = e.find(case).unwrap();
        for (k, v) in vals.iter_mut().enumerate() {
            if let (Ty::List(l), true) = (e.cases[c].fields[k].0, e.cases[c].boxed[k]) {
                let (d, one, zero) = (self.desc(l), self.int(1), self.int(0));
                let list = self.runtime("list", vec![d, one], false);
                let at = self.known_item(l, list, zero);
                self.write(&at, &v.regs);
                *v = Val { ty: Ty::List(l), regs: vec![list], owned: true };
            }
        }
        self.case_from(i, case, vals)
    }
    /// The same with values that are already there, and owned.
    fn case_from(&mut self, i: u32, case: Sym, vals: Vec<Val>) -> Val {
        let e = &self.p.types.enums[i as usize];
        let c = e.find(case).unwrap();
        let fields = &e.cases[c].fields;
        let mut regs = vec![None; e.slots.len()];
        regs[0] = Some(self.int(c as i64));
        for (v, f) in vals.iter().zip(fields) {
            for (k, &r) in v.regs.iter().enumerate() {
                regs[f.1 + k] = Some(r);
            }
        }
        let regs = regs.into_iter().zip(&e.slots).map(|(r, s)| r.unwrap_or_else(|| match s {
            Slot::Int | Slot::Byte => self.int(0),
            Slot::Float => {
                let r = self.reg(true);
                self.emit(Inst::Float(r, 0.0));
                r
            }
            // Neither of these is ever freed, so they need no owner.
            Slot::Text => {
                let r = self.reg(false);
                self.emit(Inst::Text(r, "".into()));
                r
            }
            Slot::List(_) => self.runtime("empty_list", vec![], false),
        })).collect();
        Val { ty: Ty::Enum(i), regs, owned: true }
    }
    fn body(&mut self, b: &'p Block, step: Option<Step<'p>>, left: R) {
        let head = self.head.take();
        self.loops.push(Round { live: self.live.len(), step, left });
        self.block(b, Ty::Unit);
        self.loops.pop();
        self.head = head;
    }
    /// Runs `f` for the condition or the step of a loop that began with `live` values.
    fn in_head<T>(&mut self, left: R, live: usize, f: impl FnOnce(&mut Self) -> T) -> T {
        let old = self.head.replace(Head { left, live });
        let t = f(self);
        self.head = old;
        t
    }
    /// `break` or `continue`.
    fn jump(&mut self, ends: bool) {
        if let Some(h) = self.head {
            self.release_from(h.live);
            self.left.push(h.left);
            self.emit(Inst::Int(h.left, 1 + ends as i64));
            return self.emit(Inst::Break);
        }
        self.release_from(self.loops.last().unwrap().live);
        if !ends {
            // Every variable of the loop's body is gone by now, and so is what an assignment in it has moved.
            let round = self.loops.pop().unwrap();
            if let Some(Step::Advance(i, next)) = round.step {
                self.emit(Inst::Copy(i, next));
            }
            if let Some(Step::Statement(step)) = round.step {
                let live = self.live.split_off(round.live);
                let moved = std::mem::take(&mut self.moved);
                self.in_head(round.left, round.live, |l| l.stmt(step));
                self.moved = moved;
                self.live.extend(live);
            }
            self.loops.push(round);
        }
        self.emit(if ends { Inst::Break } else { Inst::Continue });
    }
    fn stmt(&mut self, s: &'p Stmt) {
        self.line = s.line;
        if self.locs.profiling() {
            self.here = self.loc(s.line);
        }
        match &s.kind {
            StmtKind::Let { name, ty, value, .. } => {
                let want = ty.as_ref().map_or(Ty::Unit, |t| self.p.resolve(t, s.line).unwrap());
                let v = self.owned(value, want);
                let ty = if ty.is_some() { want } else { v.ty };
                let regs = if v.ty == Ty::Never { self.fresh(ty) } else { self.copy(&v) };
                self.live.push(Live { name: Some(*name), ty, regs, owned: true });
            }
            StmtKind::Assign(place, op, e) => self.assign(place, *op, e, s.line),
            StmtKind::Mutate(place, m, arg) => {
                let l = match self.place_type(place) {
                    Ty::List(l) => l,
                    Ty::Map(t) => return self.remove_key(place, t, arg.as_ref().unwrap(), s.line),
                    _ => unreachable!(),
                };
                let item = self.p.types.item(l);
                let arg = arg.as_ref().map(|a| {
                    let v = self.owned(a, if *m == Method::Push { item } else { Ty::Int });
                    Val { regs: self.copy(&v), ..v }
                });
                let indices = self.place_indices(place, arg.as_ref());
                let home = self.home(place, &mut indices.iter()).0;
                self.done_all(&indices);
                let old = self.read(&home, Ty::List(l)).regs[0];
                let d = self.desc(l);
                let loc = self.loc(s.line);
                match m {
                    Method::Push => {
                        let new = self.runtime("push", vec![old, d], false);
                        self.write(&home, &[new]);
                        let last = self.runtime("last", vec![new], false);
                        let to = self.known_item(l, new, last);
                        self.write(&to, &arg.unwrap().regs);
                    }
                    Method::Pop | Method::Remove | Method::Delete => {
                        let new = self.runtime("unique", vec![old, d], false);
                        self.write(&home, &[new]);
                        let new = if arg.is_none() && self.refs(item).is_empty() {
                            // The last item has no references to release. Use the
                            // ordinary checked index, often already read by pop.
                            let len = self.reg(false);
                            self.emit(Inst::Len(len, new));
                            let one = self.int(1);
                            let last = self.bin(Bin::Sub, len, one, loc);
                            let at = self.reg(false);
                            self.emit(Inst::Item(at, new, last, self.p.layout(l).size, loc));
                            self.runtime("shorten", vec![new, last], false)
                        } else {
                            let i = match arg {
                                Some(v) => v.regs[0],
                                None => self.runtime("last", vec![new], false),
                            };
                            let loc = self.int(loc as i64);
                            self.runtime("remove", vec![new, i, loc], false)
                        };
                        self.write(&home, &[new]);
                    }
                }
            }
            StmtKind::While(c, b, step) => {
                let (left, live) = (self.reg(false), self.live.len());
                let (code, _) = self.inside(|l| {
                    let c = l.in_head(left, live, |l| l.expr(c, Ty::Bool).regs[0]);
                    l.emit(Inst::If(c, vec![], vec![Inst::Break]));
                    l.body(b, step.as_deref().map(Step::Statement), left);
                    if let (Some(s), false) = (step, ends(b)) {
                        l.in_head(left, live, |l| l.stmt(s));
                    }
                });
                if !self.left.contains(&left) {
                    return self.repeat(code, s.line);
                }
                self.emit(Inst::Int(left, 0));
                self.repeat(code, s.line);
                for ends in [false, true] {
                    let n = self.int(1 + ends as i64);
                    let hit = self.bin(Bin::Eq, left, n, 0);
                    let (code, _) = self.inside(|l| l.jump(ends));
                    self.emit(Inst::If(hit, code, vec![]));
                }
            }
            StmtKind::For(name, from, b) => {
                self.for_loop(*name, from, b, s.line);
            }
            StmtKind::Return(Some(e)) => self.ret(e),
            StmtKind::Return(None) => {
                self.release_from(0);
                self.leave(vec![]);
            }
            StmtKind::Break => self.jump(true),
            StmtKind::Continue => self.jump(false),
            StmtKind::Expect(e) => self.expect(e),
            StmtKind::Expr(e) => {
                let v = self.expr(e, Ty::Unit);
                self.done(&v);
            }
        }
    }
    /// The text and the two functions that find its words, if `e` is a call of the library's `words`.
    fn words_of(&self, e: &'p Expr) -> Option<(&'p Expr, usize, usize)> {
        let (Kind::Method(n, args) | Kind::Call(n, args)) = &e.kind else { return None };
        let [text] = &args[..] else { return None };
        // The first file is the library. Its names with a dot are hidden from programs, which can have their own `Text`.
        let Some(&Global::Func(i)) = self.p.by_name.get(n) else { return None };
        if self.p.names.plain(*n) != "words" || self.p.funcs[i].0 != 0 || text.ty.get() != Ty::Text || text.cast.get() != Cast::None {
            return None;
        }
        let own = |name: &str| (0..self.p.funcs.len()).find(|&i| self.p.funcs[i].0 == 0 && self.p.names.plain(self.p.funcs[i].1.name) == name);
        Some((text, own("Text.word").unwrap(), own("Text.word_end").unwrap()))
    }
    /// One word at a time. A list of all words would need memory for each, and all at once.
    fn words_loop(&mut self, name: Sym, (text, word, word_end): (&'p Expr, usize, usize), b: &'p Block, line: u32) {
        let (p, lent) = (self.p, self.lent.len());
        let v = self.lend(text, |n| b.changes(n) || p.changing.passes(p.names, b, n));
        let s = self.copy(&v)[0];
        self.live.push(Live { name: None, ty: v.ty, regs: vec![s], owned: v.owned });
        let (end, i, start) = (self.reg(false), self.reg(false), self.int(0));
        self.emit(Inst::Len(end, s));
        self.emit(Inst::Copy(i, start));
        let (code, _) = self.inside(|l| {
            let find = |l: &mut Self, f: usize, at: R| {
                let site = l.site(f, line);
                let regs = [s, at].map(|r| Val { ty: if r == s { Ty::Text } else { Ty::Int }, regs: vec![r], owned: false });
                l.call_with(f, regs.into(), site).regs[0]
            };
            let from = find(l, word, i);
            let more = l.bin(Bin::Lt, from, end, 0);
            l.emit(Inst::If(more, vec![], vec![Inst::Break]));
            let to = find(l, word_end, from);
            l.emit(Inst::Copy(i, to));
            let regs = vec![l.runtime("slice", vec![s, from, to], false)];
            let head = l.head.take();
            l.loops.push(Round { live: l.live.len(), step: None, left: i });
            l.live.push(Live { name: Some(name), ty: Ty::Text, regs, owned: true });
            l.block(b, Ty::Unit);
            l.loops.pop();
            l.head = head;
            l.release_from(l.live.len() - 1);
            l.live.pop();
        });
        self.repeat(code, line);
        self.release_from(self.live.len() - 1);
        self.live.pop();
        self.lent.truncate(lent);
    }
    fn for_loop(&mut self, name: Sym, from: &'p Expr, b: &'p Block, line: u32) {
        if let Some(words) = self.words_of(from) {
            return self.words_loop(name, words, b, line);
        }
        let loc = self.loc(line);
        let (p, lent) = (self.p, self.lent.len());
        let v = self.lend(from, |n| b.changes(n) || p.changing.passes(p.names, b, n));
        let list = self.copy(&v)[0];
        let end = self.reg(false);
        self.emit(Inst::Len(end, list));
        self.live.push(Live { name: None, ty: v.ty, regs: vec![list], owned: v.owned });
        let kind = match v.ty {
            Ty::List(kind) => Some(kind),
            Ty::Text => None,
            // `[]` holds nothing, so what its items would be doesn't matter.
            _ => return self.lent.truncate(lent),
        };
        let (start, item) = (self.int(0), kind.map_or(Ty::Text, |k| self.p.types.item(k)));
        let (i, end_copy, one) = (self.reg(false), self.reg(false), self.int(1));
        self.emit(Inst::Copy(i, start));
        self.emit(Inst::Copy(end_copy, end));
        let (code, _) = self.inside(|l| {
            let more = l.bin(Bin::Lt, i, end_copy, loc);
            l.emit(Inst::If(more, vec![], vec![Inst::Break]));
            let regs = match kind {
                Some(kind) => {
                    let at = l.known_item(kind, list, i);
                    l.read(&at, item).regs
                }
                None => {
                    let loc = l.int(loc as i64);
                    vec![l.runtime("char_at", vec![list, i, loc], false)]
                }
            };
            let next = l.bin(Bin::Add, i, one, loc);
            if kind.is_none() {
                l.emit(Inst::Copy(i, next));
                // Nothing starts at the other bytes of a character. The one that does is new.
                let len = l.reg(false);
                l.emit(Inst::Len(len, regs[0]));
                let some = l.bin(Bin::Lt, start, len, loc);
                l.emit(Inst::If(some, vec![], vec![Inst::Continue]));
                let head = l.head.take();
                l.loops.push(Round { live: l.live.len(), step: None, left: i });
                l.live.push(Live { name: Some(name), ty: item, regs, owned: true });
                l.block(b, Ty::Unit);
                l.loops.pop();
                l.head = head;
                l.release_from(l.live.len() - 1);
                l.live.pop();
                return;
            }
            l.live.push(Live { name: Some(name), ty: item, regs, owned: false });
            if !l.loops.is_empty() && matches!(from.kind, Kind::Index(..)) {
                // A bucket inside an outer loop can be empty or very short.
                // Advance immediately and avoid a worker dispatch check per bucket.
                l.emit(Inst::Copy(i, next));
                l.body(b, None, i);
            } else {
                // Leave the index at this item until the step, as in a counted
                // loop. This lets the same proof split the work and place pushes.
                l.body(b, Some(Step::Advance(i, next)), i);
                if !ends(b) {
                    l.emit(Inst::Copy(i, next));
                }
            }
            l.live.pop();
        });
        self.repeat(code, line);
        self.release_from(self.live.len() - 1);
        self.live.pop();
        self.lent.truncate(lent);
    }
    fn expect(&mut self, e: &'p Expr) {
        if let Kind::Bin(op @ (Op::Eq | Op::Ne | Op::Lt | Op::Le | Op::Gt | Op::Ge), a, b) = &e.kind {
            let v = self.pair(a, b);
            let ok = self.compare(*op, &v[0], &v[1], e.line);
            let loc = self.loc(e.line);
            let (code, _) = self.inside(|l| {
                let x = l.to_text(&v[0]).regs[0];
                let y = l.to_text(&v[1]).regs[0];
                let loc = l.int(loc as i64);
                l.run("expect_values", vec![loc, x, y]);
            });
            self.emit(Inst::If(ok, vec![], code));
            self.done(&v[0]);
            self.done(&v[1]);
            return;
        }
        let ok = self.expr(e, Ty::Bool).regs[0];
        self.expect_plain(ok, e.line);
    }
    fn expect_plain(&mut self, ok: R, line: u32) {
        let loc = self.loc(line);
        let (code, _) = self.inside(|l| {
            let loc = l.int(loc as i64);
            l.run("expect", vec![loc]);
        });
        self.emit(Inst::If(ok, vec![], code));
    }

    // ---- Changing things ----

    fn place_type(&self, e: &'p Expr) -> Ty {
        match &e.kind {
            Kind::Var(n) => self.live[self.find(*n).unwrap()].ty,
            Kind::Field(x, f) => {
                let Ty::Struct(s) = self.place_type(x) else { unreachable!() };
                self.p.types.field(s, *f).unwrap().0
            }
            Kind::Index(x, _, _) => match self.place_type(x) {
                Ty::List(l) => self.p.types.item(l),
                Ty::Map(m) => self.p.types.map(m).1,
                _ => unreachable!(),
            },
            _ => unreachable!(),
        }
    }
    /// An index can leave the function or loop before the pending value is stored.
    fn place_indices(&mut self, e: &'p Expr, pending: Option<&Val>) -> Vec<Val> {
        let depth = self.live.len();
        if let Some(v) = pending {
            self.live.push(Live { name: None, ty: v.ty, regs: v.regs.clone(), owned: v.owned });
        }
        let v = self.indices(e);
        self.live.truncate(depth);
        v
    }
    fn key_type(&self, t: Ty) -> Ty {
        if let Ty::Map(m) = t { self.p.types.map(m).0 } else { Ty::Int }
    }
    fn done_all(&mut self, vals: &[Val]) {
        vals.iter().for_each(|v| self.done(v));
    }
    /// Where a key is in a list of keys, or -1 minus where it would go.
    fn find_key(&mut self, keys: R, key: &Val) -> R {
        let name = if key.ty == Ty::Text { "find_text" } else { "find_int" };
        self.runtime(name, vec![keys, key.regs[0]], false)
    }
    fn negative(&mut self, r: R) -> R {
        let zero = self.int(0);
        self.bin(Bin::Lt, r, zero, 0)
    }
    /// Negative indices in `.at` and list searches count back from the end.
    fn relative_index(&mut self, i: R, list: impl FnOnce(&mut Self) -> R) -> R {
        let (negative, out, len) = (self.negative(i), self.reg(false), self.reg(false));
        self.emit(Inst::Copy(out, i));
        let (code, _) = self.inside(|l| {
            let list = list(l);
            l.emit(Inst::Len(len, list));
            l.emit(Inst::Bin(Bin::AddFast, out, len, i, 0));
        });
        self.emit(Inst::If(negative, code, vec![]));
        out
    }
    /// The parts of a map at `h`: its keys and its values.
    fn map_part(h: &Home, k: usize) -> Home {
        match h {
            Home::Regs(r) => Home::Regs(vec![r[k]]),
            Home::Memory(r, l, o) => Home::Memory(*r, *l, o + k as u32),
        }
    }
    fn unique_part(&mut self, h: &Home, m: u32, k: usize) -> R {
        let l = self.p.types.map_lists(m)[k];
        let h = Self::map_part(h, k);
        let old = self.read(&h, Ty::List(l)).regs[0];
        let d = self.desc(l);
        let new = self.runtime("unique", vec![old, d], false);
        self.write(&h, &[new]);
        new
    }
    /// `map[key] = value`, where the key may be new.
    fn assign_key(&mut self, x: &'p Expr, i: &'p Expr, m: u32, e: &'p Expr) {
        let (_, ty) = self.p.types.map(m);
        let old = std::mem::take(&mut self.movable);
        let v = self.owned(e, ty);
        self.movable = old;
        if v.ty == Ty::Never {
            return;
        }
        let regs = self.copy(&v);
        let depth = self.live.len();
        self.live.push(Live { name: None, ty, regs: regs.clone(), owned: true });
        // The key is an index like the others on the way there.
        let mut indices = self.indices(x);
        let key = self.owned(i, self.p.types.map(m).0);
        let key = Val { regs: self.copy(&key), ..key };
        self.live.truncate(depth);
        let home = self.home(x, &mut indices.iter()).0;
        self.put(&home, m, &key, &regs, e.line);
        indices.push(key);
        self.done_all(&indices);
    }
    /// Stores `regs`, which it takes over, under a key.
    fn put(&mut self, home: &Home, m: u32, key: &Val, regs: &[R], line: u32) {
        let (_, ty) = self.p.types.map(m);
        let keys = self.read(&Self::map_part(home, 0), Ty::Int).regs[0];
        let at = self.find_key(keys, key);
        let new = self.negative(at);
        let (add, _) = self.inside(|l| {
            let (minus, loc) = (l.int(-1), l.loc(line));
            let at = l.bin(Bin::Sub, minus, at, loc);
            for (k, regs) in [&key.regs[..], regs].into_iter().enumerate() {
                let list = l.p.types.map_lists(m)[k];
                let part = Self::map_part(home, k);
                let old = l.read(&part, Ty::List(list)).regs[0];
                let d = l.desc(list);
                let new = l.runtime("insert", vec![old, d, at], false);
                l.write(&part, &[new]);
                let to = l.known_item(list, new, at);
                l.write(&to, regs);
            }
            l.retain(key);
        });
        let (replace, _) = self.inside(|l| {
            let values = l.unique_part(home, m, 1);
            let to = l.known_item(l.p.types.map_lists(m)[1], values, at);
            let mut old = l.read(&to, ty);
            old.owned = true;
            l.write(&to, regs);
            l.done(&old);
        });
        self.emit(Inst::If(new, add, replace));
    }
    fn remove_key(&mut self, place: &'p Expr, m: u32, key: &'p Expr, line: u32) {
        let key = self.owned(key, self.p.types.map(m).0);
        let key = Val { regs: self.copy(&key), ..key };
        let mut indices = self.place_indices(place, Some(&key));
        let home = self.home(place, &mut indices.iter()).0;
        let keys = self.read(&Self::map_part(&home, 0), Ty::Int).regs[0];
        let at = self.find_key(keys, &key);
        let missing = self.negative(at);
        let loc = self.loc(line);
        let (code, _) = self.inside(|l| {
            let loc = l.int(loc as i64);
            for k in 0..2 {
                let list = l.unique_part(&home, m, k);
                let new = l.runtime("remove", vec![list, at, loc], false);
                l.write(&Self::map_part(&home, k), &[new]);
            }
        });
        self.emit(Inst::If(missing, vec![], code));
        indices.push(key);
        self.done_all(&indices);
    }
    /// Evaluates the indices in a place, left to right. They stay in `live` while the later
    /// ones are evaluated, and the caller has to give them back.
    fn indices(&mut self, e: &'p Expr) -> Vec<Val> {
        match &e.kind {
            Kind::Field(x, _) => self.indices(x),
            Kind::Index(x, i, relative) => {
                let mut v = self.indices(x);
                let t = self.place_type(x);
                let key = self.key_type(t);
                // A later argument can change the key or the length that `.at` counts from.
                let mut i = self.owned(i, key);
                i.regs = if *relative && matches!(t, Ty::List(_)) {
                    vec![self.relative_index(i.regs[0], |l| {
                        let (h, t) = l.home(x, &mut v.iter());
                        l.read(&h, t).regs[0]
                    })]
                } else {
                    self.copy(&i)
                };
                self.live.push(Live { name: None, ty: key, regs: i.regs.clone(), owned: true });
                v.push(i);
                v
            }
            _ => vec![],
        }
    }
    /// Finds a place, and makes sure that each list on the way there isn't shared.
    fn home<'v>(&mut self, e: &'p Expr, indices: &mut impl Iterator<Item = &'v Val>) -> (Home, Ty) {
        match &e.kind {
            Kind::Var(n) => {
                let v = &self.live[self.find(*n).unwrap()];
                (Home::Regs(v.regs.clone()), v.ty)
            }
            Kind::Field(x, f) => {
                let (h, t) = self.home(x, indices);
                let Ty::Struct(s) = t else { unreachable!() };
                let (ty, at) = self.p.types.field(s, *f).unwrap();
                let len = self.p.types.slots(ty).len();
                (match h {
                    Home::Regs(r) => Home::Regs(r[at..at + len].to_vec()),
                    Home::Memory(r, l, o) => Home::Memory(r, l, o + at as u32),
                }, ty)
            }
            Kind::Index(x, _, _) => {
                let (h, t) = self.home(x, indices);
                if let Ty::Map(m) = t {
                    let keys = self.read(&Self::map_part(&h, 0), Ty::Int).regs[0];
                    let at = self.find_key(keys, indices.next().unwrap());
                    let loc = self.loc(e.line);
                    let loc = self.int(loc as i64);
                    let at = self.runtime("known", vec![at, loc], false);
                    let values = self.unique_part(&h, m, 1);
                    let to = self.known_item(self.p.types.map_lists(m)[1], values, at);
                    return (to, self.p.types.map(m).1);
                }
                let Ty::List(l) = t else { unreachable!() };
                let old = self.read(&h, t).regs[0];
                let d = self.desc(l);
                let list = self.runtime("unique", vec![old, d], false);
                self.write(&h, &[list]);
                let item = self.p.types.item(l);
                let at = self.reg(false);
                let loc = self.loc(e.line);
                let i = indices.next().unwrap().regs[0];
                self.emit(Inst::Item(at, list, i, self.p.layout(l).size, loc));
                (Home::Memory(at, l, 0), item)
            }
            _ => unreachable!(),
        }
    }
    fn read(&mut self, h: &Home, ty: Ty) -> Val {
        let regs = match h {
            Home::Regs(r) => r.clone(),
            Home::Memory(at, l, o) => {
                let (to, layout) = (self.fresh(ty), self.p.layout(*l));
                for (&r, &(from, cell)) in to.iter().zip(&layout.cells[*o as usize..]) {
                    self.emit(Inst::Load(r, *at, Spot { list: *l, from, cell }));
                }
                to
            }
        };
        Val { ty, regs, owned: false }
    }
    fn write(&mut self, h: &Home, from: &[R]) {
        for (i, &r) in from.iter().enumerate() {
            match h {
                Home::Regs(to) => self.emit(Inst::Copy(to[i], r)),
                Home::Memory(at, l, o) => {
                    let (from, cell) = self.p.layout(*l).cells[*o as usize + i];
                    self.emit(Inst::Store(*at, Spot { list: *l, from, cell }, r));
                }
            }
        }
    }
    fn assign(&mut self, place: &'p Expr, op: Option<Op>, e: &'p Expr, line: u32) {
        let ty = self.place_type(place);
        if let Some(op) = op {
            if self.changes_place(place, e) {
                return self.assign_changed(place, op, e, ty, line);
            }
            if let Some(pieces) = self.pieces(place, e, ty) {
                for e in pieces {
                    let v = self.expr(e, Ty::Text);
                    let home = self.home(place, &mut std::iter::empty()).0;
                    let old = self.read(&home, ty);
                    let new = self.runtime("concat", vec![old.regs[0], v.regs[0]], false);
                    self.write(&home, &[new]);
                    self.done(&v);
                }
                return;
            }
            let v = self.expr(e, ty);
            let v = Val { regs: self.copy(&v), ..v };
            // The indices could run code that changes what `v` borrows.
            let v = if ty == Ty::Text { self.own(v) } else { v };
            let indices = self.place_indices(place, Some(&v));
            let home = self.home(place, &mut indices.iter()).0;
            self.done_all(&indices);
            let old = self.read(&home, ty);
            let new = if ty == Ty::Text {
                self.runtime("concat", vec![old.regs[0], v.regs[0]], false)
            } else {
                self.arithmetic(op, &old, &v, line)
            };
            self.write(&home, &[new]);
            self.done(&v);
            return;
        }
        if let Kind::Index(x, i, _) = &place.kind {
            if let Ty::Map(m) = self.place_type(x) {
                return self.assign_key(x, i, m, e);
            }
        }
        // In `x = f(x)` the old value can move into `f`, since nothing else will read it. But if something
        // leaves `f(x)` before there is a new one, the old one stays: after `break` and `continue` the code
        // behind the loop reads it, and after `return` the caller does, if `x` is a `ref`.
        let old_movable = std::mem::take(&mut self.movable);
        let saved = self.moved.len();
        let target = self.fixed_place(place);
        if let Some((n, range)) = target {
            if mentions(e, n) == 1 && self.live[range.0].owned && !e.leaves(self.refs.contains(&range.0)) {
                self.movable.push(range);
            }
        }
        let v = self.owned(e, ty);
        let moved: Vec<_> = self.moved.drain(saved..).collect();
        self.movable = old_movable;
        if v.ty == Ty::Never {
            return;
        }
        let v = Val { regs: self.copy(&v), ..v };
        let indices = self.place_indices(place, Some(&v));
        let home = self.home(place, &mut indices.iter()).0;
        self.done_all(&indices);
        let old = self.read(&home, ty);
        let base = target.map_or(0, |t| t.1 .1);
        for k in self.refs(ty) {
            if !moved.iter().any(|m| m.1 <= base + k && base + k < m.2) {
                self.run("release", vec![old.regs[k]]);
            }
        }
        self.write(&home, &v.regs);
    }
    /// Whether `e` can change the variable that this place is in.
    fn changes_place(&self, place: &Expr, e: &Expr) -> bool {
        let Some(n) = root(place) else { return false };
        let mut found = e.changes(n);
        walk(e, &mut |k| if let Kind::Call(f, _) | Kind::Method(f, _) = k {
            // A function that gets another one can change what that one uses.
            found |= self.p.calls_given.contains(f) || self.p.changes_args(k).is_some_and(|v| v.iter().any(|a| root(a) == Some(n)));
        });
        found
    }
    /// The parts of a text that is put together only to go at the end of a variable. Each part can go there by itself, if no
    /// later one looks at the variable or leaves in between.
    fn pieces(&self, place: &Expr, e: &'p Expr, ty: Ty) -> Option<Vec<&'p Expr>> {
        fn split<'p>(e: &'p Expr, out: &mut Vec<&'p Expr>) {
            match &e.kind {
                Kind::Bin(Op::Add, a, b) if a.ty.get() == Ty::Text => {
                    split(a, out);
                    split(b, out);
                }
                Kind::Text(s) if s.is_empty() => {}
                _ => out.push(e),
            }
        }
        let Kind::Var(n) = place.kind else { return None };
        if ty != Ty::Text {
            return None;
        }
        let mut out = vec![];
        split(e, &mut out);
        let plain = |b: &Block| b.stmts.is_empty();
        let mut free = true;
        walk(e, &mut |k| free &= match k {
            Kind::Var(m) => *m != n,
            Kind::Call(f, _) | Kind::Method(f, _) => !self.p.calls_given.contains(f),
            Kind::If(_, yes, no) => plain(yes) && no.as_ref().is_none_or(plain),
            Kind::Block(b) => plain(b),
            Kind::Match(..) => false,
            _ => true,
        });
        (free && out.len() > 1).then_some(out)
    }
    /// `place += e`, where `e` changes the place. What was there before counts, and is read first.
    fn assign_changed(&mut self, place: &'p Expr, op: Op, e: &'p Expr, ty: Ty, line: u32) {
        let indices = self.place_indices(place, None);
        let home = self.home(place, &mut indices.iter()).0;
        self.done_all(&indices);
        let old = self.read(&home, ty);
        let old = Val { regs: self.copy(&old), ..old };
        let old = self.own(old);
        self.live.push(Live { name: None, ty, regs: old.regs.clone(), owned: true });
        let v = self.owned(e, ty);
        self.live.pop();
        if v.ty == Ty::Never {
            return;
        }
        let new = if ty == Ty::Text {
            let new = self.runtime("concat", vec![old.regs[0], v.regs[0]], false);
            self.done(&v);
            new
        } else {
            self.arithmetic(op, &old, &v, line)
        };
        let v = Val { ty, regs: vec![new], owned: true };
        let indices = self.place_indices(place, Some(&v));
        let home = self.home(place, &mut indices.iter()).0;
        self.done_all(&indices);
        let last = self.read(&home, ty);
        self.done(&Val { owned: true, ..last });
        self.write(&home, &v.regs);
    }
    /// A variable, or a field of one: its name, its position in `live`, and its slots.
    fn fixed_place(&self, e: &'p Expr) -> Option<(Sym, (usize, usize, usize))> {
        match &e.kind {
            Kind::Var(n) => {
                let i = self.find(*n)?;
                Some((*n, (i, 0, self.live[i].regs.len())))
            }
            Kind::Field(x, f) => {
                let (n, (i, from, _)) = self.fixed_place(x)?;
                let Ty::Struct(s) = self.place_type(x) else { return None };
                let (ty, at) = self.p.types.field(s, *f)?;
                let len = self.p.types.slots(ty).len();
                Some((n, (i, from + at, from + at + len)))
            }
            _ => None,
        }
    }

    // ---- Expressions ----

    /// Whether an expression contains statements, or calls that change a variable.
    fn has_block(&self, e: &Expr) -> bool {
        #[cfg(test)]
        BLOCK_CHECKS.set(BLOCK_CHECKS.get() + 1);
        let mut found = false;
        walk(e, &mut |k| {
            found |= match k {
                Kind::Block(b) => !b.stmts.is_empty(),
                Kind::If(_, a, b) => !a.stmts.is_empty() || b.as_ref().is_some_and(|b| !b.stmts.is_empty()),
                Kind::Match(_, arms) => arms.iter().any(|a| !a.body.stmts.is_empty()),
                // A function that gets another one can change what that one uses.
                Kind::Call(n, _) | Kind::Method(n, _) => self.p.changes_args(k).is_some() || self.p.calls_given.contains(n),
                _ => false,
            }
        });
        found
    }
    /// Exactly the operands before the last block need protection. The first operand
    /// can never affect an earlier one.
    fn last_block(&self, es: &[&Expr]) -> usize {
        es.iter().skip(1).rposition(|e| self.has_block(e)).map_or(0, |i| i + 1)
    }
    /// Evaluates several operands from left to right. If a later one contains statements,
    /// which could change a variable or leave early, the earlier ones are kept safe.
    fn all(&mut self, es: &[&'p Expr], want: &[Ty]) -> Vec<Val> {
        self.all_with(es, want, |_| false)
    }
    fn all_with(&mut self, es: &[&'p Expr], want: &[Ty], own: impl Fn(usize) -> bool) -> Vec<Val> {
        let depth = self.live.len();
        let last = self.last_block(es);
        let mut out = vec![];
        for (i, (e, &w)) in es.iter().zip(want).enumerate() {
            let mut v = if own(i) { self.owned(e, w) } else { self.expr(e, w) };
            if i < last {
                v = self.own(v);
                v.regs = self.copy(&v);
                self.live.push(Live { name: None, ty: v.ty, regs: v.regs.clone(), owned: true });
            }
            out.push(v);
        }
        self.live.truncate(depth);
        out
    }
    /// Two operands of one type. `[]` takes its type from the other one.
    fn pair(&mut self, a: &'p Expr, b: &'p Expr) -> Vec<Val> {
        let empty = a.ty.get() == Ty::Empty;
        let want = if empty { b.ty.get() } else { a.ty.get() };
        self.all(&[a, b], &[want, want])
    }
    /// Evaluates something that will be stored, returned, or changed.
    fn owned(&mut self, e: &'p Expr, want: Ty) -> Val {
        if let Some(range) = self.can_move(e) {
            self.moved.push(range);
            let regs = self.live[range.0].regs[range.1..range.2].to_vec();
            let v = Val { ty: self.place_type(e), regs, owned: true };
            self.check_regs(e, want, &v);
            return v;
        }
        let v = self.expr(e, want);
        self.own(v)
    }
    fn can_move(&self, e: &Expr) -> Option<(usize, usize, usize)> {
        let (_, range) = self.fixed_place(e).filter(|_| e.cast.get() == Cast::None && self.p.written(e).is_none())?;
        self.movable.iter().any(|m| m.0 == range.0 && m.1 <= range.1 && range.2 <= m.2).then_some(range)
    }
    /// A list that a loop goes through. The loop has to hold on to it, unless it is part of a
    /// variable that the loop doesn't change. Holding on costs little, but a function that does so
    /// can't run on several cores. Whoever calls this cuts `lent` back at the end of the loop.
    fn lend(&mut self, list: &'p Expr, changes: impl Fn(Sym) -> bool) -> Val {
        let holder = root(list).filter(|_| list.cast.get() == Cast::None).and_then(|n| Some((n, self.find(n)?)));
        match holder {
            Some((n, at)) if !changes(n) => {
                self.lent.push(at);
                self.expr(list, Ty::Unit)
            }
            _ => self.owned(list, Ty::Unit),
        }
    }
    /// Check each result before it can be copied, joined or stored. Unit means
    /// no hint, and Empty also stands for any list in the replay driver.
    fn check_regs(&self, e: &Expr, want: Ty, v: &Val) {
        let ty = if matches!(want, Ty::Unit | Ty::Empty) { e.ty.get() } else { want };
        debug_assert!(v.ty == ty || v.ty == Ty::Never, "internal compiler error on line {}: expected {:?}, got {:?}", e.line, ty, v.ty);
        let slots: &[Slot] = match ty {
            Ty::Struct(s) => &self.p.types.structs[s as usize].slots,
            Ty::Enum(i) => &self.p.types.enums[i as usize].slots,
            Ty::Unit | Ty::Never | Ty::Empty => &[],
            Ty::Map(_) => &[Slot::Int, Slot::Int],
            Ty::Float => &[Slot::Float],
            _ => &[Slot::Int],
        };
        let fits = v.regs.len() == slots.len() && v.regs.iter().zip(slots).all(|(&r, &s)| self.regs[r as usize] == (s == Slot::Float));
        assert!(fits || v.ty == Ty::Never, "internal compiler error on line {}: expected registers for {:?}, got {:?} for {:?}", e.line, ty, v.regs, v.ty);
    }
    fn expr(&mut self, e: &'p Expr, want: Ty) -> Val {
        let old = (self.here, std::mem::replace(&mut self.line, e.line));
        if self.locs.profiling() {
            self.here = self.loc(e.line);
        }
        let mut v = self.evaluate(e, want);
        match e.cast.get() {
            Cast::None => {}
            _ if v.ty == Ty::Never => {}
            Cast::Float => {
                let r = self.un(Un::ToFloat, v.regs[0]);
                v = self.val(Ty::Float, r);
            }
            Cast::Text(_) => v = self.into_text(v),
            Cast::NumberText => {
                let r = self.un(Un::ToFloat, v.regs[0]);
                v = self.val(Ty::Float, r);
                v = self.into_text(v);
            }
        }
        (self.here, self.line) = old;
        self.check_regs(e, want, &v);
        if v.ty == Ty::Never && want != Ty::Unit {
            // Code after this never runs, but it still needs registers to name.
            return Val { ty: want, regs: self.fresh(want), owned: true };
        }
        v
    }
    /// The checker made a function to call this name. Remember which one
    /// here, where we can still tell a name from an explicit arrow.
    fn named_argument(&mut self, e: &'p Expr, want: Ty) -> Val {
        let value = self.p.written(e).unwrap();
        if let Some(calls) = &mut self.locs.1 {
            let name = match &e.kind {
                Kind::Var(n) => *n,
                Kind::Field(x, n) => {
                    let Kind::Var(space) = x.kind else { unreachable!() };
                    self.p.spaced(space, *n).unwrap()
                }
                _ => unreachable!(),
            };
            let f = self.p.as_given(value.ty.get()).unwrap().func.unwrap();
            calls.wrappers.insert(f, name);
        }
        self.expr(value, want)
    }
    fn evaluate(&mut self, e: &'p Expr, want: Ty) -> Val {
        let source = match e.cast.get() {
            Cast::Text(t) => t,
            Cast::Float | Cast::NumberText => Ty::Int,
            Cast::None => e.ty.get(),
        };
        match &e.kind {
            Kind::Int(n) => {
                let r = self.int(*n);
                self.val(Ty::Int, r)
            }
            Kind::Component(n, args) => self.component(*n, args, e),
            Kind::Part(place, x) => self.page_part(*place, x, source),
            Kind::Handler(h) => {
                let Ty::Enum(i) = source else { unreachable!() };
                let used = &self.p.captures.borrow()[&h.name];
                let es = h.captures.iter().filter(|c| used.iter().any(|u| u.0 == c.0)).map(|c| &c.1).collect();
                self.case_of(i, h.name, es)
            }
            Kind::Float((n, f)) => {
                let r = self.reg(true);
                self.emit(Inst::Float(r, if self.p.single { *f as f64 } else { *n }));
                self.val(Ty::Float, r)
            }
            Kind::Bool(b) => {
                let r = self.int(*b as i64);
                self.val(Ty::Bool, r)
            }
            Kind::Text(s) => {
                if let Ty::Enum(i) = source {
                    // Other cases of it can hold values.
                    return self.case_of(i, self.p.names.find_text(s).unwrap(), vec![]);
                }
                let r = self.reg(false);
                self.emit(Inst::Text(r, s.clone()));
                self.val(Ty::Text, r)
            }
            Kind::Var(n) => match self.find(*n) {
                // A forwarded function may need a wrapper that turns its ints into numbers.
                Some(_) if self.p.written(e).is_some() => self.expr(self.p.written(e).unwrap(), want),
                Some(i) => Val { ty: self.live[i].ty, regs: self.live[i].regs.clone(), owned: false },
                None if self.p.written(e).is_some() => self.named_argument(e, want),
                None => {
                    let Global::Const(i) = self.p.by_name[n] else { unreachable!() };
                    let tables = &self.p.tables;
                    let ty = tables.types[i].get().unwrap();
                    if tables.init[i].is_none() {
                        return self.expr(&self.p.consts[i].1.value, ty);
                    }
                    let regs = self.fresh(ty);
                    for (k, (&r, slot)) in regs.iter().zip(self.p.types.slots(ty)).enumerate() {
                        self.emit(if !tables.ready || slot.is_ref() {
                            Inst::Table(r, i, k)
                        } else if slot == Slot::Float {
                            Inst::Float(r, f64::from_bits(tables.values[i][k] as u64))
                        } else {
                            Inst::Int(r, tables.values[i][k])
                        });
                    }
                    Val { ty, regs, owned: false }
                }
            },
            Kind::FromEnd(x, i) => {
                if matches!(x.ty.get(), Ty::Map(_)) {
                    let key = self.key_type(x.ty.get());
                    return self.owned(i, key);
                }
                let (h, t, holder) = self.locate(x);
                let list = self.read(&h, t);
                let i = self.expr(i, Ty::Int).regs[0];
                let out = self.relative_index(i, |_| list.regs[0]);
                if let Some(h) = holder {
                    self.done(&h);
                }
                self.val(Ty::Int, out)
            }
            // The name of a function, such as `Math.sqrt`.
            Kind::Field(..) if self.p.written(e).is_some() => self.named_argument(e, want),
            Kind::Field(..) | Kind::Index(..) => self.part(e),
            Kind::List(items) if items.iter().any(|x| matches!(x.kind, Kind::Spread(_))) => {
                self.spread(items, source)
            }
            Kind::EmptyLike(_) => {
                let Ty::List(_) = source else { unreachable!() };
                let list = self.runtime("empty_list", vec![], false);
                Val { ty: source, regs: vec![list], owned: true }
            }
            Kind::List(items) => {
                let ty = if matches!(source, Ty::List(_)) { source } else { want };
                let Ty::List(l) = ty else {
                    return Val { ty: Ty::Empty, regs: vec![], owned: true };
                };
                let item = self.p.types.item(l);
                let es: Vec<&'p Expr> = items.iter().collect();
                let vals = self.all_with(&es, &vec![item; es.len()], |_| true);
                let (d, n) = (self.desc(l), self.int(items.len() as i64));
                let list = self.runtime("list", vec![d, n], false);
                for (i, v) in vals.iter().enumerate() {
                    let i = self.int(i as i64);
                    let at = self.known_item(l, list, i);
                    self.write(&at, &v.regs);
                }
                Val { ty: Ty::List(l), regs: vec![list], owned: true }
            }
            Kind::Spread(_) => unreachable!(),
            Kind::Object(_, entries) => match (source, want) {
                (Ty::Struct(s), _) => self.object(s, e),
                (Ty::Map(m), _) | (_, Ty::Map(m)) => self.map(m, entries),
                // An empty page part has no storage.
                _ => Val { ty: Ty::Empty, regs: vec![], owned: true },
            },
            Kind::SortKey(SortKey::Text | SortKey::Number, x) => self.expr(x, Ty::Unit),
            Kind::Neg(x) | Kind::SortKey(SortKey::Descending, x) => {
                let v = self.expr(x, Ty::Unit);
                let r = if v.ty == Ty::Float {
                    self.un(Un::FNeg, v.regs[0])
                } else if matches!(e.kind, Kind::SortKey(SortKey::Descending, _)) {
                    // Complement reverses signed order without overflowing.
                    let mask = self.int(-1);
                    self.bin(Bin::Xor, v.regs[0], mask, 0)
                } else {
                    let (zero, loc) = (self.int(0), self.loc(e.line));
                    self.bin(Bin::Sub, zero, v.regs[0], loc)
                };
                self.val(v.ty, r)
            }
            Kind::Not(x) => {
                let v = self.expr(x, Ty::Bool);
                let r = self.un(Un::Not, v.regs[0]);
                self.val(Ty::Bool, r)
            }
            Kind::Bin(op @ (Op::And | Op::Or), a, b) => {
                let a = self.expr(a, Ty::Bool).regs[0];
                let out = self.reg(false);
                self.emit(Inst::Copy(out, a));
                let old = std::mem::take(&mut self.movable);
                let (code, _) = self.inside(|l| {
                    let b = l.expr(b, Ty::Bool).regs[0];
                    l.emit(Inst::Copy(out, b));
                });
                self.movable = old;
                self.emit(if *op == Op::And { Inst::If(a, code, vec![]) } else { Inst::If(a, vec![], code) });
                self.val(Ty::Bool, out)
            }
            Kind::Bin(Op::Add, a, b) if a.ty.get() == Ty::Text => {
                // A template starting with an expression begins with "" + value.
                // A text can move straight into the result and grow in place.
                if matches!(&a.kind, Kind::Text(s) if s.is_empty()) && b.ty.get() == Ty::Text {
                    return self.owned(b, Ty::Text);
                }
                let v = self.all_with(&[a, b], &[Ty::Text, Ty::Text], |i| i == 0);
                let r = self.runtime("concat", vec![v[0].regs[0], v[1].regs[0]], false);
                self.done(&v[1]);
                Val { ty: Ty::Text, regs: vec![r], owned: true }
            }
            Kind::Bin(op, a, b) if op.compares() && one_byte(b).is_some() && a.ty.get() == Ty::Text => {
                let want = one_byte(b).unwrap();
                let key = self.char_key(a, matches!(op, Op::Eq | Op::Ne));
                let (key, want) = (self.val(Ty::Int, key), self.int(want));
                let want = self.val(Ty::Int, want);
                let r = self.compare(*op, &key, &want, e.line);
                self.val(Ty::Bool, r)
            }
            Kind::Bin(op, a, b) => {
                let v = self.pair(a, b);
                // In startsWith and endsWith the last instruction made a temporary slice
                // just for this comparison. Nothing has changed its inputs since then.
                if *op == Op::Eq && v[0].ty == Ty::Text && v[0].owned {
                    if let Some(Inst::Runtime(Some(r), "slice", args, _)) = self.code.last() {
                        if *r == v[0].regs[0] && *r != v[1].regs[0] {
                            let mut args = args.clone();
                            self.code.pop();
                            args.push(v[1].regs[0]);
                            let same = self.runtime("slice_eq", args, false);
                            self.done(&v[1]);
                            return self.val(Ty::Bool, same);
                        }
                    }
                }
                if matches!(op, Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Rem) || op.bits() || op.wraps() {
                    let r = self.arithmetic(*op, &v[0], &v[1], e.line);
                    return self.val(v[0].ty, r);
                }
                let r = self.compare(*op, &v[0], &v[1], e.line);
                self.done(&v[0]);
                self.done(&v[1]);
                self.val(Ty::Bool, r)
            }
            Kind::If(c, a, b) => {
                let c = self.expr(c, Ty::Bool).regs[0];
                let ty = source;
                let (mut x, va) = self.inside(|l| l.block(a, ty));
                let (mut y, vb) = self.inside(|l| match b {
                    Some(b) => l.block(b, ty),
                    None => Val { ty: Ty::Unit, regs: vec![], owned: true },
                });
                let out = self.fresh(ty);
                for (code, v) in [(&mut x, &va), (&mut y, &vb)] {
                    code.extend(out.iter().zip(&v.regs).map(|(&a, &b)| Inst::Copy(a, b)));
                }
                self.emit(Inst::If(c, x, y));
                Val { ty, regs: out, owned: true }
            }
            Kind::Block(b) => self.block(b, want),
            // The function takes along what it uses.
            Kind::Each(..) => self.expr(self.p.written(e).unwrap(), want),
            Kind::Match(x, arms) => {
                let ty = source;
                let (out, depth) = (self.fresh(ty), self.live.len());
                self.choose(x, arms, |l, b| {
                    let v = l.block(b, ty);
                    for (&a, &b) in out.iter().zip(&v.regs) {
                        l.emit(Inst::Copy(a, b));
                    }
                });
                self.release_from(depth);
                self.live.truncate(depth);
                Val { ty, regs: out, owned: true }
            }
            Kind::With(x, _) => self.expr(x, source),
            Kind::Call(n, args) => self.call(*n, args, e),
            Kind::Method(n, args) => {
                if let Kind::Var(v) = &args[0].kind {
                    let value = self.find(*v).is_some();
                    if let (false, Some(i)) = (value, self.enum_named(*v, e)) {
                        return self.case(i, *n, &args[1..]);
                    }
                    if let (false, Some(f)) = (value, self.p.spaced(*v, *n)) {
                        return self.call(f, &args[1..], e);
                    }
                }
                self.call(*n, args, e)
            }
        }
    }
    /// `[...a, b]`.
    fn spread(&mut self, items: &'p [Expr], ty: Ty) -> Val {
        let Ty::List(l) = ty else {
            // Even an empty page part evaluates its spreads, in order.
            for item in items {
                let Kind::Spread(x) = &item.kind else { unreachable!() };
                let v = self.expr(x, Ty::Empty);
                self.done(&v);
            }
            return Val { ty: Ty::Empty, regs: vec![], owned: true };
        };
        let list = self.reg(false);
        let mut rest = items;
        // The first list can be extended in place if nothing else needs it.
        if let Kind::Spread(x) = &items[0].kind {
            let v = self.owned(x, ty);
            self.emit(Inst::Copy(list, v.regs[0]));
            rest = &items[1..];
        } else {
            let empty = self.runtime("empty_list", vec![], false);
            self.emit(Inst::Copy(list, empty));
        }
        let old = std::mem::take(&mut self.movable);
        self.live.push(Live { name: None, ty, regs: vec![list], owned: true });
        for x in rest {
            if let Kind::Spread(x) = &x.kind {
                let v = self.expr(x, ty);
                let d = self.desc(l);
                let new = self.runtime("append", vec![list, d, v.regs[0]], false);
                self.emit(Inst::Copy(list, new));
                self.done(&v);
            } else {
                let v = self.owned(x, self.p.types.item(l));
                self.push(list, l, &v.regs);
            }
        }
        self.live.pop();
        self.movable = old;
        Val { ty, regs: vec![list], owned: true }
    }
    fn map(&mut self, m: u32, entries: &'p [Entry]) -> Val {
        let (key, value) = self.p.types.map(m);
        let ty = Ty::Map(m);
        let es: Vec<&'p Expr> = entries.iter().flat_map(|x| [&x.key, &x.value]).collect();
        let vals = self.all_with(&es, &[key, value].repeat(entries.len()), |i| i % 2 == 1);
        let regs = self.fresh(ty);
        for &r in &regs {
            let empty = self.runtime("empty_list", vec![], false);
            self.emit(Inst::Copy(r, empty));
        }
        let home = Home::Regs(regs.clone());
        for (v, x) in vals.chunks(2).zip(entries) {
            self.put(&home, m, &v[0], &v[1].regs, x.key.line);
            self.done(&v[0]);
        }
        Val { ty, regs, owned: true }
    }
    /// A struct from its fields, and from another one for those that aren't given.
    fn object(&mut self, s: u32, e: &'p Expr) -> Val {
        let Kind::Object(rest, given) = &e.kind else { unreachable!() };
        let types = &self.p.types;
        let info = &types.structs[s as usize];
        let field = |x: &Entry| types.field(s, x.name.unwrap()).unwrap();
        let es: Vec<&'p Expr> = rest.iter().map(|x| &**x).chain(given.iter().map(|x| &x.value)).collect();
        let want: Vec<Ty> = rest.iter().map(|_| Ty::Struct(s)).chain(given.iter().map(|x| field(x).0)).collect();
        let vals = self.all_with(&es, &want, |_| true);
        let mut regs = vec![0; info.slots.len()];
        let own = if rest.is_some() {
            regs.copy_from_slice(&vals[0].regs);
            &vals[1..]
        } else {
            &vals[..]
        };
        for (x, v) in given.iter().zip(own) {
            let at = field(x).1;
            if rest.is_some() {
                // What this replaces was owned as well.
                let old = Val { ty: v.ty, regs: regs[at..at + v.regs.len()].to_vec(), owned: true };
                self.done(&old);
            }
            regs[at..at + v.regs.len()].copy_from_slice(&v.regs);
        }
        Val { ty: Ty::Struct(s), regs, owned: true }
    }
    /// A field or an item. Only the slots that are asked for are read.
    fn part(&mut self, e: &'p Expr) -> Val {
        if let Kind::Field(x, f) = &e.kind {
            if let Kind::Var(n) = &x.kind {
                if let (None, Some(i)) = (self.find(*n), self.enum_named(*n, e)) {
                    return self.case(i, *f, &[]);
                }
            }
        }
        let (home, ty, holder) = self.locate(e);
        let v = self.read(&home, ty);
        match holder {
            // The value came from something temporary, so it has to outlive that.
            Some(h) => {
                let v = self.own(v);
                self.done(&h);
                v
            }
            None => v,
        }
    }
    /// Where a part is, its type, and the temporary value that it belongs to, if any.
    fn locate(&mut self, e: &'p Expr) -> (Home, Ty, Option<Val>) {
        match &e.kind {
            Kind::Field(x, f) => {
                let (h, t, holder) = self.locate(x);
                if *f == self.p.len && !matches!(t, Ty::Struct(_)) {
                    let v = self.read(&h, t);
                    let r = self.reg(false);
                    self.emit(Inst::Len(r, v.regs[0]));
                    return (Home::Regs(vec![r]), Ty::Int, holder);
                }
                if let Ty::Map(m) = t {
                    let k = (self.p.names.get(*f) == "values") as usize;
                    return (Self::map_part(&h, k), Ty::List(self.p.types.map_lists(m)[k]), holder);
                }
                let Ty::Struct(s) = t else { unreachable!() };
                let (ty, at) = self.p.types.field(s, *f).unwrap();
                let len = self.p.types.slots(ty).len();
                (match h {
                    Home::Regs(r) => Home::Regs(r[at..at + len].to_vec()),
                    Home::Memory(r, l, o) => Home::Memory(r, l, o + at as u32),
                }, ty, holder)
            }
            Kind::Index(x, i, relative) => {
                let (h, t, mut holder) = self.locate(x);
                let mut list = self.read(&h, t);
                let key = self.key_type(t);
                let i = if self.has_block(i) {
                    // The index could change what this reads from, so hold on to it.
                    list = self.own(list);
                    list.regs = self.copy(&list);
                    if let Some(h) = holder.take() {
                        self.done(&h);
                    }
                    self.live.push(Live { name: None, ty: t, regs: list.regs.clone(), owned: true });
                    let i = self.expr(i, key);
                    self.live.pop();
                    holder = Some(list.clone());
                    i
                } else {
                    self.expr(i, key)
                };
                let loc = self.loc(e.line);
                if let Ty::Map(m) = t {
                    let at = self.find_key(list.regs[0], &i);
                    self.done(&i);
                    let loc = self.int(loc as i64);
                    let at = self.runtime("known", vec![at, loc], false);
                    let to = self.known_item(self.p.types.map_lists(m)[1], list.regs[1], at);
                    return (to, self.p.types.map(m).1, holder);
                }
                let i = if *relative { self.relative_index(i.regs[0], |_| list.regs[0]) } else { i.regs[0] };
                match t {
                    Ty::Text => {
                        // The result is new, or lasts forever, so it doesn't need the holder.
                        let loc = self.int(loc as i64);
                        let r = self.runtime("char_at", vec![list.regs[0], i, loc], false);
                        if let Some(h) = holder {
                            self.done(&h);
                        }
                        let v = Val { ty: Ty::Text, regs: vec![r], owned: true };
                        (Home::Regs(vec![r]), Ty::Text, Some(v))
                    }
                    Ty::List(l) => {
                        let at = self.reg(false);
                        self.emit(Inst::Item(at, list.regs[0], i, self.p.layout(l).size, loc));
                        (Home::Memory(at, l, 0), self.p.types.item(l), holder)
                    }
                    _ => unreachable!(),
                }
            }
            _ => {
                let v = self.expr(e, Ty::Unit);
                let holder = (v.owned && !self.refs(v.ty).is_empty()).then(|| v.clone());
                (Home::Regs(v.regs), v.ty, holder)
            }
        }
    }
    fn arithmetic(&mut self, op: Op, a: &Val, b: &Val, line: u32) -> R {
        let i = op as usize;
        if op.wraps() {
            return self.bin([Bin::AddWrap, Bin::SubWrap, Bin::MulWrap][i - Op::AddWrap as usize], a.regs[0], b.regs[0], 0);
        }
        if op.bits() {
            let mut b = b.regs[0];
            if matches!(op, Op::Left | Op::Right) {
                let most = self.int(63);
                b = self.bin(Bin::And, b, most, 0);
            }
            return self.bin([Bin::And, Bin::Or, Bin::Xor, Bin::Left, Bin::Right][i - Op::BitAnd as usize], a.regs[0], b, 0);
        }
        let op = if a.ty == Ty::Float {
            match op {
                Op::Rem => return self.runtime("fmod", vec![a.regs[0], b.regs[0]], true),
                _ => [Bin::FAdd, Bin::FSub, Bin::FMul, Bin::FDiv][i],
            }
        } else {
            [Bin::Add, Bin::Sub, Bin::Mul, Bin::Div, Bin::Rem][i]
        };
        let loc = self.loc(line);
        self.bin(op, a.regs[0], b.regs[0], loc)
    }
    /// A number for the string `e` that compares with the one of a single character, see
    /// `one_byte`, as the strings do. If `same` is set, that only holds for `==` and `!=`.
    fn char_key(&mut self, e: &'p Expr, same: bool) -> R {
        if let (Kind::Index(x, i, false), Cast::None) = (&e.kind, e.cast.get()) {
            if x.ty.get() == Ty::Text {
                let byte = self.sequence(Special::CharCode, &[x, i], e.line).regs[0];
                let two = self.int(2);
                let key = self.bin(Bin::Mul, byte, two, 0);
                if same {
                    return key;
                }
                // The middle of a character counts as "", and a longer one comes after its
                // first byte.
                let out = self.reg(false);
                self.emit(Inst::Copy(out, key));
                let (code, _) = self.inside(|l| {
                    let one = l.int(1);
                    let next = l.bin(Bin::Add, key, one, 0);
                    l.emit(Inst::Copy(out, next));
                    let start = l.int(0xc0);
                    let middle = l.bin(Bin::Lt, byte, start, 0);
                    l.emit(Inst::If(middle, vec![Inst::Int(out, -1)], vec![]));
                });
                let ascii = self.int(128);
                let long = self.bin(Bin::Ge, byte, ascii, 0);
                self.emit(Inst::If(long, code, vec![]));
                return out;
            }
        }
        let v = self.expr(e, Ty::Text);
        let key = self.text_key(v.regs[0]);
        self.done(&v);
        key
    }
    fn text_key(&mut self, text: R) -> R {
        let (out, len) = (self.int(-1), self.reg(false));
        self.emit(Inst::Len(len, text));
        let (code, _) = self.inside(|l| {
            let (zero, one, two, at, byte) = (l.int(0), l.int(1), l.int(2), l.reg(false), l.reg(false));
            l.emit(Inst::KnownItem(at, text, zero, 1));
            l.emit(Inst::Load(byte, at, Spot { list: TEXT, from: 0, cell: Cell::Byte }));
            let key = l.bin(Bin::Mul, byte, two, 0);
            let more = l.bin(Bin::Gt, len, one, 0);
            let key = l.bin(Bin::Add, key, more, 0);
            l.emit(Inst::Copy(out, key));
        });
        let zero = self.int(0);
        let some = self.bin(Bin::Gt, len, zero, 0);
        self.emit(Inst::If(some, code, vec![]));
        out
    }
    /// A record of integers and flags, optionally with one list of integers.
    /// Only these fields are always live and comparable by their stored bits.
    fn list_comparison(&self, list: u32) -> &'static str {
        let types = &self.p.types;
        let Ty::Struct(s) = types.item(list) else { return "list_eq" };
        let mut nested = false;
        for &(_, ty, _) in types.structs[s as usize].fields.iter() {
            match ty {
                Ty::Int | Ty::Bool => {}
                Ty::List(l) if !nested && types.item(l) == Ty::Int => nested = true,
                _ => return "list_eq",
            }
        }
        "rows_eq"
    }
    fn compare(&mut self, op: Op, a: &Val, b: &Val, line: u32) -> R {
        let loc = self.loc(line);
        let k = op as usize - Op::Eq as usize;
        let ints = [Bin::Eq, Bin::Ne, Bin::Lt, Bin::Le, Bin::Gt, Bin::Ge][k];
        let floats = [Bin::FEq, Bin::FNe, Bin::FLt, Bin::FLe, Bin::FGt, Bin::FGe][k];
        if a.ty == Ty::Text && k >= 2 {
            let c = self.runtime("text_cmp", vec![a.regs[0], b.regs[0]], false);
            let zero = self.int(0);
            return self.bin(ints, c, zero, loc);
        }
        let ty = if a.ty == Ty::Empty { b.ty } else { a.ty };
        let slots = self.p.types.slots(ty);
        if slots.len() == 1 && !slots[0].is_ref() {
            return self.bin(if slots[0] == Slot::Float { floats } else { ints }, a.regs[0], b.regs[0], loc);
        }
        // Whole values: every slot has to match.
        let out = self.int(1);
        for (i, s) in slots.iter().enumerate() {
            let (x, y) = (a.regs[i], b.regs[i]);
            let (code, _) = self.inside(|l| {
                let same = match s {
                    Slot::Int | Slot::Byte => l.bin(Bin::Eq, x, y, loc),
                    Slot::Float => l.bin(Bin::FEq, x, y, loc),
                    Slot::Text => l.runtime("text_eq", vec![x, y], false),
                    Slot::List(k) => l.runtime(l.list_comparison(*k), vec![x, y], false),
                };
                l.emit(Inst::Copy(out, same));
            });
            self.emit(Inst::If(out, code, vec![]));
        }
        if op == Op::Ne { self.un(Un::Not, out) } else { out }
    }
    fn into_text(&mut self, v: Val) -> Val {
        let t = self.to_text(&v);
        if v.ty != Ty::Text {
            self.done(&v);
        }
        t
    }
    fn to_text(&mut self, v: &Val) -> Val {
        let name = match v.ty {
            Ty::Text => return self.own(v.clone()),
            Ty::Int => "int_text",
            Ty::Float if self.p.single => "single_text",
            Ty::Float => "float_text",
            Ty::Bool => "bool_text",
            Ty::Enum(e) if self.p.types.plain_enum(v.ty) => {
                let out = self.reg(false);
                for (i, c) in self.p.types.enums[e as usize].cases.iter().enumerate() {
                    let i = self.int(i as i64);
                    let hit = self.bin(Bin::Eq, v.regs[0], i, 0);
                    let name = Inst::Text(out, self.p.names.get(c.name).into());
                    self.emit(Inst::If(hit, vec![name], vec![]));
                }
                return Val { ty: Ty::Text, regs: vec![out], owned: false };
            }
            Ty::Empty => {
                let r = self.reg(false);
                self.emit(Inst::Text(r, "[]".into()));
                return Val { ty: Ty::Text, regs: vec![r], owned: false };
            }
            _ => return self.show(v),
        };
        let r = self.runtime(name, vec![v.regs[0]], false);
        Val { ty: Ty::Text, regs: vec![r], owned: true }
    }
    /// The text of a value that has several parts. The runtime writes it, from a list with only
    /// this value, which it frees, and a text that says how the type is made up.
    fn show(&mut self, v: &Val) -> Val {
        let Ty::List(l) = self.p.types.list_of(v.ty) else { unreachable!() };
        let (d, one, zero) = (self.desc(l), self.int(1), self.int(0));
        let list = self.runtime("list", vec![d, one], false);
        let at = self.known_item(l, list, zero);
        self.write(&at, &v.regs);
        let shape = self.reg(false);
        self.emit(Inst::Text(shape, shape_of(self.p, v.ty).into()));
        let r = self.runtime("show", vec![list, shape], false);
        Val { ty: Ty::Text, regs: vec![r], owned: true }
    }
    fn push(&mut self, list: R, l: u32, item: &[R]) {
        let d = self.desc(l);
        let new = self.runtime("push", vec![list, d], false);
        self.emit(Inst::Copy(list, new));
        let last = self.runtime("last", vec![list], false);
        let at = self.known_item(l, list, last);
        self.write(&at, item);
    }
    /// Runs `body` for each item `x`, and makes one value out of the results.
    fn over_list(&mut self, s: Special, list: &'p Expr, each: Option<(Sym, &'p Expr)>, line: u32) -> Val {
        let (p, lent) = (self.p, self.lent.len());
        // A new list can take the place of one that nothing else holds.
        let takes = matches!(s, Special::Map | Special::Filter) && self.can_move(list).is_some();
        let xs = if takes || s == Special::SortBy {
            self.owned(list, Ty::Unit)
        } else {
            self.lend(list, |n| each.is_some_and(|e| e.1.changes(n) || p.changing.passes_in(p.names, e.1, n)))
        };
        let xs = Val { regs: self.copy(&xs), ..xs };
        // `body` runs many times, so it can't move a variable out.
        let old = std::mem::take(&mut self.movable);
        self.live.push(Live { name: None, ty: xs.ty, regs: xs.regs.clone(), owned: xs.owned });
        let Ty::List(l) = xs.ty else { unreachable!() };
        let item = self.p.types.item(l);
        // `sum(list)` is short for `sum(list, x => x)`.
        let made = each.map_or(item, |e| e.1.ty.get());
        let ty = match s {
            // The keys come first, and order the items at the end.
            Special::Map | Special::SortBy => self.p.types.list_of(made),
            Special::Filter => xs.ty,
            Special::Sum => made,
            Special::Position => Ty::Int,
            _ => Ty::Bool,
        };
        let out = self.fresh(ty)[0];
        let len = self.reg(false);
        self.emit(Inst::Len(len, xs.regs[0]));
        // A new list is as long as the old one, and takes its place in memory if nothing else
        // needs that.
        let first = match (s, ty) {
            (_, Ty::List(k)) => {
                let d = self.desc(k);
                let (name, args) = if s == Special::SortBy || !xs.owned { ("list", vec![d, len]) } else { ("reuse", vec![xs.regs[0], d]) };
                self.runtime(name, args, false)
            }
            (_, Ty::Float) => {
                let r = self.reg(true);
                self.emit(Inst::Float(r, 0.0));
                r
            }
            (Special::Position, _) => self.int(-1),
            (s, _) => self.int((s == Special::All) as i64),
        };
        self.emit(Inst::Copy(out, first));
        let (i, kept, zero, one) = (self.reg(false), self.reg(false), self.int(0), self.int(1));
        self.emit(Inst::Copy(i, zero));
        self.emit(Inst::Copy(kept, zero));
        let loc = self.loc(line);
        let (code, _) = self.inside(|m| {
            let more = m.bin(Bin::Lt, i, len, loc);
            m.emit(Inst::If(more, vec![], vec![Inst::Break]));
            let at = m.known_item(l, xs.regs[0], i);
            let one_item = m.read(&at, item);
            m.live.push(Live { name: each.map(|e| e.0), ty: item, regs: one_item.regs.clone(), owned: false });
            let v = each.map_or(one_item.clone(), |e| m.expr(e.1, made));
            match (s, ty) {
                (Special::Map | Special::SortBy, Ty::List(k)) => {
                    let v = m.own(v);
                    let to = m.known_item(k, out, i);
                    m.write(&to, &v.regs);
                }
                (Special::Filter, _) => {
                    let keep = |m: &mut Self, by| {
                        let to = m.known_item(l, out, kept);
                        m.write(&to, &one_item.regs);
                        let next = m.bin(Bin::Add, kept, by, loc);
                        m.emit(Inst::Copy(kept, next));
                    };
                    let holds_refs = m.p.types.slots(item).iter().any(|s| s.is_ref());
                    if holds_refs || m.p.layout(l).size > 32 {
                        let (code, _) = m.inside(|m| {
                            m.retain(&one_item);
                            keep(m, one);
                        });
                        m.emit(Inst::If(v.regs[0], code, vec![]));
                    } else {
                        // The next one that is kept takes the place of one that isn't, so this
                        // needs no branch, which could often be predicted wrong.
                        keep(m, v.regs[0]);
                    }
                }
                (Special::Sum, _) => {
                    let r = m.arithmetic(Op::Add, &Val { ty, regs: vec![out], owned: false }, &v, line);
                    m.emit(Inst::Copy(out, r));
                }
                (Special::Position, _) => m.emit(Inst::If(v.regs[0], vec![Inst::Copy(out, i), Inst::Break], vec![])),
                (Special::All, _) => m.emit(Inst::If(v.regs[0], vec![], vec![Inst::Copy(out, zero), Inst::Break])),
                _ => m.emit(Inst::If(v.regs[0], vec![Inst::Copy(out, one), Inst::Break], vec![])),
            }
            m.live.pop();
            let next = m.bin(Bin::Add, i, one, loc);
            m.emit(Inst::Copy(i, next));
        });
        self.repeat(code, line);
        self.movable = old;
        let all = self.live.pop().unwrap();
        if s == Special::SortBy {
            let d = self.desc(l);
            let sorted = self.runtime("sort_by", vec![all.regs[0], d, out], false);
            self.run("release", vec![out]);
            return Val { ty: xs.ty, regs: vec![sorted], owned: true };
        }
        if s == Special::Filter {
            let cut = self.runtime("cut", vec![out, kept], false);
            self.emit(Inst::Copy(out, cut));
        }
        self.done(&Val { ty: all.ty, regs: all.regs, owned: all.owned });
        self.lent.truncate(lent);
        Val { ty, regs: vec![out], owned: true }
    }
    /// `reduce(list, (total, x) => value, start)`.
    fn reduce(&mut self, args: &'p [Expr], line: u32) -> Val {
        let Kind::Each(names, body) = &self.each_of(true, &args[1]).kind else { unreachable!() };
        let (p, lent) = (self.p, self.lent.len());
        let changes = |e: &Expr, n| e.changes(n) || p.changing.passes_in(p.names, e, n);
        let xs = self.lend(&args[0], |n| changes(body, n) || changes(&args[2], n));
        let xs = Val { regs: self.copy(&xs), ..xs };
        self.live.push(Live { name: None, ty: xs.ty, regs: xs.regs.clone(), owned: xs.owned });
        let ty = args[2].ty.get();
        let start = self.owned(&args[2], ty);
        let total = self.copy(&start);
        let Ty::List(l) = xs.ty else {
            // `[]`.
            self.live.pop();
            self.lent.truncate(lent);
            return Val { ty, regs: total, owned: true };
        };
        let old = std::mem::take(&mut self.movable);
        let (i, zero, one, len, loc) = (self.reg(false), self.int(0), self.int(1), self.reg(false), self.loc(line));
        self.emit(Inst::Copy(i, zero));
        self.emit(Inst::Len(len, xs.regs[0]));
        let at = self.live.len();
        self.live.push(Live { name: Some(names[0]), ty, regs: total.clone(), owned: true });
        let (code, _) = self.inside(|m| {
            let more = m.bin(Bin::Lt, i, len, loc);
            m.emit(Inst::If(more, vec![], vec![Inst::Break]));
            let item = m.p.types.item(l);
            let place = m.known_item(l, xs.regs[0], i);
            let one_item = m.read(&place, item);
            m.live.push(Live { name: Some(names[1]), ty: item, regs: one_item.regs, owned: false });
            // As in `total = f(total)`, the old value can move.
            let saved = m.moved.len();
            if mentions(body, names[0]) == 1 {
                m.movable.push((at, 0, total.len()));
            }
            let v = m.owned(body, ty);
            let moved: Vec<_> = m.moved.drain(saved..).collect();
            m.movable.clear();
            let new = m.copy(&v);
            for k in m.refs(ty) {
                if !moved.iter().any(|m| m.0 == at && m.1 <= k && k < m.2) {
                    m.run("release", vec![total[k]]);
                }
            }
            m.write(&Home::Regs(total.clone()), &new);
            m.live.pop();
            let next = m.bin(Bin::Add, i, one, loc);
            m.emit(Inst::Copy(i, next));
        });
        self.repeat(code, line);
        self.live.truncate(at - 1);
        self.movable = old;
        self.done(&xs);
        self.lent.truncate(lent);
        Val { ty, regs: total, owned: true }
    }
    /// What works on both texts and lists.
    fn sequence(&mut self, s: Special, es: &[&'p Expr], line: u32) -> Val {
        let ty = es[0].ty.get();
        let item = if let Ty::List(l) = ty { self.p.types.item(l) } else { ty };
        if s == Special::Reverse {
            let v = self.owned(es[0], ty);
            let Ty::List(l) = ty else { return v };
            let d = self.desc(l);
            let r = self.runtime("reverse", vec![v.regs[0], d], false);
            return Val { ty, regs: vec![r], owned: true };
        }
        // A whole slice is an ordinary assignment. Let the usual ownership rules
        // move the list or retain it, so even a loop sees that it can be shared.
        // Only omit bounds that cannot have effects or fail.
        if s == Special::Slice && matches!(ty, Ty::List(_)) && es.get(1).is_none_or(|e| matches!(e.kind, Kind::Int(0))) {
            let whole = es.get(2).is_none_or(|e| {
                matches!(&e.kind, Kind::Field(x, f) if *f == self.p.len && x.ty.get() == ty
                    && self.fixed_place(x).is_some_and(|place| Some(place) == self.fixed_place(es[0])))
            });
            if whole && std::env::var_os("SKIP_WHOLE_SLICE").is_none() {
                return self.owned(es[0], ty);
            }
        }
        let second = if matches!(s, Special::Slice | Special::CharCode) { Ty::Int } else { item };
        let vals = self.all(es, &[ty, second, Ty::Int][..es.len()]);
        let list = vals[0].regs[0];
        let out = match (s, ty) {
            (Special::CharCode, _) => {
                let (at, r, loc) = (self.reg(false), self.reg(false), self.loc(line));
                self.emit(Inst::Item(at, list, vals[1].regs[0], 1, loc));
                self.emit(Inst::Load(r, at, Spot { list: TEXT, from: 0, cell: Cell::Byte }));
                self.val(Ty::Int, r)
            }
            (Special::Slice, _) => {
                let to = vals.get(2).map_or_else(|| self.int(i64::MAX), |v| v.regs[0]);
                let from = vals.get(1).map_or_else(|| self.int(0), |v| v.regs[0]);
                let r = match ty {
                    Ty::List(l) => {
                        let d = self.desc(l);
                        self.runtime("slice_list", vec![list, d, from, to], false)
                    }
                    _ => self.runtime("slice", vec![list, from, to], false),
                };
                Val { ty, regs: vec![r], owned: true }
            }
            (_, Ty::Text) => {
                let from = vals.get(2).map_or_else(|| self.int(0), |v| v.regs[0]);
                let r = self.runtime("find", vec![list, vals[1].regs[0], from], false);
                self.val(Ty::Int, r)
            }
            (_, Ty::List(l)) => {
                let (at, i, end, one, loc) = (self.int(-1), self.reg(false), self.reg(false), self.int(1), self.loc(line));
                let zero = self.int(0);
                if let Some(start) = vals.get(2) {
                    let from = self.relative_index(start.regs[0], |_| list);
                    let before = self.negative(from);
                    self.emit(Inst::If(before, vec![Inst::Copy(i, zero)], vec![Inst::Copy(i, from)]));
                } else {
                    self.emit(Inst::Copy(i, zero));
                }
                self.emit(Inst::Len(end, list));
                let (code, _) = self.inside(|m| {
                    let more = m.bin(Bin::Lt, i, end, loc);
                    m.emit(Inst::If(more, vec![], vec![Inst::Break]));
                    let to = m.reg(false);
                    m.emit(Inst::Item(to, list, i, m.p.layout(l).size, loc));
                    let x = m.read(&Home::Memory(to, l, 0), item);
                    let mut hit = m.compare(Op::Eq, &x, &vals[1], line);
                    if s == Special::Includes && item == Ty::Float {
                        // As in TypeScript, `includes` finds NaN, and `indexOf` doesn't.
                        let (a, b) = (x.regs[0], vals[1].regs[0]);
                        let (a, b) = (m.bin(Bin::FNe, a, a, loc), m.bin(Bin::FNe, b, b, loc));
                        let both = m.bin(Bin::And, a, b, loc);
                        hit = m.bin(Bin::Or, hit, both, loc);
                    }
                    m.emit(Inst::If(hit, vec![Inst::Copy(at, i), Inst::Break], vec![]));
                    let next = m.bin(Bin::Add, i, one, loc);
                    m.emit(Inst::Copy(i, next));
                });
                self.repeat(code, line);
                self.val(Ty::Int, at)
            }
            // `[]` has nothing in it.
            _ => {
                let r = self.int(-1);
                self.val(Ty::Int, r)
            }
        };
        vals.iter().for_each(|v| self.done(v));
        if s != Special::Includes {
            return out;
        }
        let missing = self.negative(out.regs[0]);
        let r = self.un(Un::Not, missing);
        self.val(Ty::Bool, r)
    }
    /// The enum that `n` in `n.f` is, where `e` is the whole.
    fn enum_named(&self, n: Sym, e: &Expr) -> Option<u32> {
        match self.p.by_name.get(&n) {
            Some(&Global::Enum(i)) => Some(i),
            Some(&Global::Generic(k)) if matches!(self.p.generics[k].1, Generic::Enum(_)) => Some(e.made.get()),
            _ => None,
        }
    }
    fn call(&mut self, n: Sym, args: &'p [Expr], e: &Expr) -> Val {
        let line = e.line;
        if let Some(g) = self.find(n).and_then(|i| self.p.as_given(self.live[i].ty)) {
            let Kind::Call(_, all) = &self.p.written(e).unwrap().kind else { unreachable!() };
            let i = g.func.unwrap();
            let want: Vec<Ty> = self.p.signatures[i].params.iter().map(|q| q.1).collect();
            return self.call_func(i, &all.iter().collect::<Vec<_>>(), &want, line);
        }
        let es: Vec<&'p Expr> = args.iter().collect();
        match self.p.by_name[&n] {
            Global::Builtin(i) => {
                let (_, params, ret, _, name) = BUILTINS[i];
                let vals = self.all(&es, params);
                let mut regs: Vec<R> = vals.iter().map(|v| v.regs[0]).collect();
                if let Some(op) = inline(name) {
                    let r = self.un(op, regs[0]);
                    return self.val(ret, r);
                }
                if CAN_FAIL.contains(&name) {
                    let loc = self.loc(line);
                    regs.push(self.int(loc as i64));
                }
                let mut ret = ret;
                if LISTS.contains(&name) {
                    ret = self.p.types.list_of(Ty::Text);
                    let Ty::List(l) = ret else { unreachable!() };
                    regs.push(self.desc(l));
                }
                let out = if ret == Ty::Unit {
                    self.run(name, regs);
                    vec![]
                } else {
                    vec![self.runtime(name, regs, ret == Ty::Float)]
                };
                vals.iter().for_each(|v| self.done(v));
                Val { ty: ret, regs: out, owned: true }
            }
            Global::Special(Special::Reduce) => self.reduce(args, line),
            Global::Special(s @ (Special::Includes | Special::IndexOf | Special::Slice | Special::Reverse | Special::CharCode)) => self.sequence(s, &es, line),
            Global::Special(Special::Sum) if args.len() == 1 => self.over_list(Special::Sum, &args[0], None, line),
            Global::Special(s) => match args.get(1).map(|a| &self.each_of(s.each(), a).kind) {
                Some(Kind::Each(x, body)) => self.over_list(s, &args[0], Some((x[0], body)), line),
                _ => self.special(s, &es, line),
            },
            g @ (Global::Func(_) | Global::Generic(_)) => {
                let i = if let Global::Func(i) = g { i } else { e.made.get() as usize };
                let sig = &self.p.signatures[i];
                let want: Vec<Ty> = sig.params.iter().map(|p| p.1).collect();
                let given = es.len();
                let rest = self.p.funcs[i].1.params[given..].iter().map(|q| q.default.as_ref().unwrap());
                let es: Vec<&Expr> = es.into_iter().chain(rest).collect();
                self.call_func(i, &es, &want, line)
            }
            _ => unreachable!(),
        }
    }
    /// `x => f(x)`, if `e` is only the name of `f` and has to be a function.
    fn each_of(&self, each: bool, e: &'p Expr) -> &'p Expr {
        if each && !matches!(e.kind, Kind::Each(..)) { self.p.written(e).unwrap() } else { e }
    }
    fn call_func(&mut self, i: usize, es: &[&'p Expr], want: &[Ty], line: u32) -> Val {
        let site = self.site(i, line);
        let sig = &self.p.signatures[i];
        if !sig.refs.is_empty() {
            return self.call_changing(i, es, want, site);
        }
        let vals = self.all_with(es, want, |k| sig.params[k].2);
        self.call_with(i, vals, site)
    }
    /// Remembers a call for the trace of a failure.
    fn site(&mut self, i: usize, line: u32) -> u32 {
        if self.locs.1.is_some() || self.given.is_some() && self.p.funcs[i].1.declared {
            self.locs.add((self.file, line), Site::Call(i as u32))
        } else {
            NO_CALL
        }
    }
    fn call_with(&mut self, i: usize, vals: Vec<Val>, site: u32) -> Val {
        let sig = &self.p.signatures[i];
        let regs = vals.iter().flat_map(|v| v.regs.clone()).collect();
        let out = self.fresh(sig.ret);
        // Keep the call line even if this function is copied into another.
        if let Some(&at) = self.given.and_then(|g| g.get(&i)) {
            self.emit(Inst::Given(out.clone(), at, regs, site));
        } else {
            self.emit(Inst::Call(out.clone(), i, regs, site));
        }
        for (v, p) in vals.iter().zip(&sig.params) {
            if !p.2 {
                self.done(v);
            }
        }
        Val { ty: sig.ret, regs: out, owned: true }
    }
    /// A call that changes some of its arguments. Their values move into the function and back,
    /// so a list that nothing else holds is never copied.
    fn call_changing(&mut self, i: usize, es: &[&'p Expr], want: &[Ty], site: u32) -> Val {
        let sig = &self.p.signatures[i];
        let depth = self.live.len();
        // A function changes some of what it takes along, and only has a copy of the rest.
        let taken: Vec<_> = es.iter().enumerate().map(|(k, e)| {
            let Kind::Each(..) = e.kind else { return None };
            let value = self.p.written(e).unwrap();
            let (true, Kind::Object(_, entries)) = (sig.refs.contains(&k), &value.kind) else { return None };
            Some((entries, self.p.as_given(value.ty.get()).unwrap()))
        }).collect();
        let changed = taken.iter().flatten().flat_map(|(_, g)| &g.taken).filter(|t| t.2).map(|t| t.0);
        let roots: Vec<Sym> = sig.refs.iter().filter_map(|&k| root(es[k])).chain(changed).collect();
        let (mut vals, mut indices, mut kept) = (vec![], vec![], vec![]);
        let last = self.last_block(es);
        for (k, (&e, &w)) in es.iter().zip(want).enumerate() {
            if let Some((entries, g)) = &taken[k] {
                let copies = entries.iter().zip(&g.taken).filter(|(_, t)| !t.2).map(|(x, t)| {
                    let v = self.owned(&x.value, t.1);
                    let v = Val { regs: self.copy(&v), ..v };
                    self.live.push(Live { name: None, ty: v.ty, regs: v.regs.clone(), owned: true });
                    v
                }).collect::<Vec<_>>();
                kept.push(copies);
                vals.push((0, None));
                continue;
            }
            if sig.refs.contains(&k) {
                let from = indices.len();
                indices.extend(self.indices(e));
                vals.push((from, None));
                continue;
            }
            let later = k < last;
            let own = later || sig.params[k].2 || roots.iter().any(|&n| mentions(e, n) > 0);
            let mut v = if own { self.owned(e, w) } else { self.expr(e, w) };
            if own {
                // What the variable's own registers hold changes with the call.
                v.regs = self.copy(&v);
            }
            if later {
                self.live.push(Live { name: None, ty: v.ty, regs: v.regs.clone(), owned: true });
            }
            vals.push((0, Some(v)));
        }
        self.live.truncate(depth);
        let (mut regs, mut homes, mut back) = (vec![], vec![], vec![]);
        let mut copies = kept.into_iter();
        for (k, (from, v)) in vals.iter().enumerate() {
            if let Some((entries, g)) = &taken[k] {
                let mut copies = copies.next().unwrap().into_iter();
                for (x, t) in entries.iter().zip(&g.taken) {
                    let home = if t.2 { self.home(&x.value, &mut std::iter::empty()).0 } else { Home::Regs(copies.next().unwrap().regs) };
                    regs.extend(self.read(&home, t.1).regs);
                    homes.push((home, t.1));
                    back.extend((!t.2).then_some(homes.len() - 1));
                }
                continue;
            }
            regs.extend(match v {
                Some(v) => v.regs.clone(),
                None => {
                    let home = self.home(es[k], &mut indices[*from..].iter()).0;
                    let v = self.read(&home, want[k]);
                    homes.push((home, want[k]));
                    v.regs
                }
            });
        }
        let out = self.fresh(sig.ret);
        let mut all = out.clone();
        let news: Vec<Vec<R>> = homes.iter().map(|h| self.fresh(h.1)).collect();
        all.extend(news.iter().flatten());
        self.emit(Inst::Call(all, i, regs, site));
        for (k, ((home, ty), new)) in homes.iter().zip(&news).enumerate() {
            if back.contains(&k) {
                self.done(&Val { ty: *ty, regs: new.clone(), owned: true });
            } else {
                self.write(home, new);
            }
        }
        for ((_, v), q) in vals.iter().zip(&sig.params) {
            if let (Some(v), false) = (v, q.2) {
                self.done(v);
            }
        }
        self.done_all(&indices);
        Val { ty: sig.ret, regs: out, owned: true }
    }
    /// `<Name a={x} />`. The arguments are in any order, and run in that one.
    fn component(&mut self, n: Sym, args: &'p [(Sym, Expr)], e: &Expr) -> Val {
        let i = if let Global::Func(i) = self.p.by_name[&n] { i } else { e.made.get() as usize };
        let params = self.p.funcs[i].1.params.iter();
        let es: Vec<&'p Expr> = params.map(|q| args.iter().find(|a| self.p.same(a.0, q.name)).map_or_else(|| q.default.as_ref().unwrap(), |a| &a.1)).collect();
        let sig = &self.p.signatures[i];
        let want: Vec<Ty> = sig.params.iter().map(|p| p.1).collect();
        // What nobody wrote comes last.
        let mut order: Vec<usize> = args.iter().filter_map(|a| sig.params.iter().position(|q| self.p.same(a.0, q.0))).collect();
        order.extend((0..es.len()).filter(|k| !order.contains(k)).collect::<Vec<_>>());
        if order.is_sorted() || !sig.refs.is_empty() {
            return self.call_func(i, &es, &want, e.line);
        }
        let (es, want): (Vec<_>, Vec<_>) = order.iter().map(|&k| (es[k], want[k])).unzip();
        let vals = self.all_with(&es, &want, |k| sig.params[order[k]].2);
        let mut vals: Vec<_> = order.into_iter().zip(vals).collect();
        vals.sort_by_key(|v| v.0);
        let site = self.site(i, e.line);
        self.call_with(i, vals.into_iter().map(|v| v.1).collect(), site)
    }
    /// A list with one item.
    fn single(&mut self, v: Val) -> Val {
        let ty = self.p.types.list_of(v.ty);
        let Ty::List(l) = ty else { unreachable!() };
        let (d, one, zero) = (self.desc(l), self.int(1), self.int(0));
        let list = self.runtime("list", vec![d, one], false);
        let at = self.known_item(l, list, zero);
        self.write(&at, &v.regs);
        Val { ty, regs: vec![list], owned: true }
    }
    /// What a value becomes in a page. The checker made sure that it can.
    fn page_part(&mut self, place: Place, e: &'p Expr, ty: Ty) -> Val {
        let types = &self.p.types;
        if place == Place::Key {
            let v = self.expr(e, Ty::Unit);
            if v.ty == Ty::Int {
                return v;
            }
            // Not what `hash` gives, because `key={hash(text)}` is another key.
            let start = self.int(0x6b65795f74657874);
            let r = self.runtime("hash_text", vec![start, v.regs[0]], false);
            self.done(&v);
            return self.val(Ty::Int, r);
        }
        let Ty::Enum(part) = ty else { unreachable!() };
        let v = self.owned(e, Ty::Unit);
        let html = |t| matches!(t, Ty::Struct(s) if self.p.names.get(types.structs[s as usize].name) == "Html");
        let handler = |t| matches!(t, Ty::Enum(s) if self.p.names.get(types.enums[s as usize].name) == "Handler");
        let (case, vals) = match v.ty {
            Ty::Empty => ("Nothing", vec![]),
            Ty::Int => ("Digits", vec![v]),
            Ty::Bool => ("Switch", vec![self.val(Ty::Int, v.regs[0])]),
            t if html(t) => ("Nodes", vec![self.single(v)]),
            t if handler(t) => ("On", vec![self.single(v)]),
            Ty::List(l) if html(types.item(l)) => ("Nodes", vec![v]),
            _ => {
                let v = self.into_text(v);
                ("Words", vec![self.own(v)])
            }
        };
        let case = self.p.names.find(case).unwrap();
        self.case_from(part, case, vals)
    }
    fn special(&mut self, s: Special, es: &[&'p Expr], line: u32) -> Val {
        if s == Special::Sort {
            let v = self.owned(es[0], Ty::Unit);
            let r = self.runtime("sort", vec![v.regs[0]], false);
            return Val { ty: v.ty, regs: vec![r], owned: true };
        }
        let want = es[0].ty.get();
        if let (Ty::Map(m), Special::Has | Special::Get) = (want, s) {
            let (key, value) = self.p.types.map(m);
            let depth = self.live.len();
            let mut vals = self.all(&es[..2], &[want, key]);
            // What comes after `??` can change what the map or the key is in, or leave the function.
            if es[2..].iter().any(|e| self.has_block(e)) {
                for v in &mut vals {
                    let own = self.own(std::mem::replace(v, Val { ty: Ty::Unit, regs: vec![], owned: false }));
                    *v = Val { regs: self.copy(&own), ..own };
                    self.live.push(Live { name: None, ty: v.ty, regs: v.regs.clone(), owned: true });
                }
            }
            let at = self.find_key(vals[0].regs[0], &vals[1]);
            let missing = self.negative(at);
            let out = if s == Special::Has {
                let r = self.un(Un::Not, missing);
                self.val(Ty::Bool, r)
            } else {
                let out = self.fresh(value);
                let old = std::mem::take(&mut self.movable);
                let (other, _) = self.inside(|l| {
                    let v = l.owned(es[2], value);
                    l.write(&Home::Regs(out.clone()), &v.regs);
                });
                self.movable = old;
                let (code, _) = self.inside(|l| {
                    let to = l.known_item(l.p.types.map_lists(m)[1], vals[0].regs[1], at);
                    let v = l.read(&to, value);
                    l.retain(&v);
                    l.write(&Home::Regs(out.clone()), &v.regs);
                });
                self.emit(Inst::If(missing, other, code));
                Val { ty: value, regs: out, owned: true }
            };
            self.live.truncate(depth);
            self.done(&vals[0]);
            self.done(&vals[1]);
            return out;
        }
        if let (Special::Floor, Kind::Bin(Op::Div, a, b), Ty::Int) = (s, &es[0].kind, want) {
            let v = self.pair(a, b);
            // A signed right shift already rounds down, including for negative odd inputs.
            // A positive divisor cannot cause either division failure.
            if let Kind::Int(n) = b.kind {
                if n > 0 && n.count_ones() == 1 {
                    let by = self.int(n.trailing_zeros() as i64);
                    let r = self.bin(Bin::Right, v[0].regs[0], by, 0);
                    return self.val(Ty::Int, r);
                }
            }
            let loc = self.loc(line);
            let out = self.arithmetic(Op::Div, &v[0], &v[1], line);
            let rest = self.bin(Bin::Rem, v[0].regs[0], v[1].regs[0], loc);
            let zero = self.int(0);
            let (uneven, down, minus) = (self.bin(Bin::Ne, rest, zero, loc), self.bin(Bin::Lt, rest, zero, loc), self.bin(Bin::Lt, v[1].regs[0], zero, loc));
            let r = self.reg(false);
            self.emit(Inst::Copy(r, out));
            let (code, _) = self.inside(|l| {
                let apart = l.bin(Bin::Ne, down, minus, loc);
                let (less, _) = l.inside(|l| {
                    let one = l.int(1);
                    let less = l.bin(Bin::Sub, out, one, loc);
                    l.emit(Inst::Copy(r, less));
                });
                l.emit(Inst::If(apart, less, vec![]));
            });
            self.emit(Inst::If(uneven, code, vec![]));
            return self.val(Ty::Int, r);
        }
        let vals = self.all(es, &vec![want; es.len()]);
        let v = vals[0].clone();
        let loc = self.loc(line);
        let float = v.ty == Ty::Float;
        match s {
            Special::Text => self.into_text(v),
            Special::Print => {
                let t = if v.ty == Ty::Text { v } else { self.into_text(v) };
                self.run("print", vec![t.regs[0]]);
                self.done(&t);
                Val { ty: Ty::Unit, regs: vec![], owned: true }
            }
            Special::Min | Special::Max => {
                let (a, b) = (v.regs[0], vals[1].regs[0]);
                if float {
                    let op = if s == Special::Min { Bin::FMin } else { Bin::FMax };
                    let r = self.bin(op, a, b, loc);
                    return self.val(Ty::Float, r);
                }
                let op = if s == Special::Min { Bin::Lt } else { Bin::Gt };
                let c = self.bin(op, b, a, loc);
                let out = self.reg(false);
                self.emit(Inst::Copy(out, a));
                self.emit(Inst::If(c, vec![Inst::Copy(out, b)], vec![]));
                self.val(v.ty, out)
            }
            Special::Abs if float => {
                let r = self.un(Un::FAbs, v.regs[0]);
                self.val(v.ty, r)
            }
            Special::Abs => {
                let zero = self.int(0);
                let c = self.bin(Bin::Lt, v.regs[0], zero, loc);
                let out = self.reg(false);
                self.emit(Inst::Copy(out, v.regs[0]));
                self.emit(Inst::If(c, vec![Inst::Bin(Bin::Sub, out, zero, v.regs[0], loc)], vec![]));
                self.val(v.ty, out)
            }
            Special::Hash => {
                let mut h = self.int(0);
                for (s, &r) in self.p.types.slots(v.ty).iter().zip(&v.regs) {
                    let name = match s {
                        Slot::Int | Slot::Byte => "hash_int",
                        Slot::Float => "hash_float",
                        Slot::Text => "hash_text",
                        Slot::List(_) => "hash_list",
                    };
                    h = self.runtime(name, vec![h, r], false);
                }
                self.done(&v);
                self.val(Ty::Int, h)
            }
            Special::Float if v.ty == Ty::Text => {
                let r = self.runtime("parse_float", vec![v.regs[0]], true);
                self.done(&v);
                self.val(Ty::Float, r)
            }
            Special::Float if float => v,
            Special::Float => {
                let r = self.un(Un::ToFloat, v.regs[0]);
                self.val(Ty::Float, r)
            }
            Special::Int | Special::Trunc | Special::Floor | Special::Ceil | Special::Round if float => {
                let x = match s {
                    Special::Floor => self.un(Un::Floor, v.regs[0]),
                    Special::Ceil => self.un(Un::Ceil, v.regs[0]),
                    Special::Round => {
                        // As in JavaScript, a half goes up.
                        let half = self.reg(true);
                        self.emit(Inst::Float(half, 0.5));
                        let down = self.un(Un::Floor, v.regs[0]);
                        let part = self.bin(Bin::FSub, v.regs[0], down, loc);
                        let up = self.bin(Bin::FGe, part, half, loc);
                        let up = self.un(Un::ToFloat, up);
                        self.bin(Bin::FAdd, down, up, loc)
                    }
                    _ => v.regs[0],
                };
                let r = self.runtime("to_int", vec![x], false);
                self.val(Ty::Int, r)
            }
            Special::Int | Special::Trunc | Special::Floor | Special::Ceil | Special::Round => self.val(Ty::Int, v.regs[0]),
            _ => unreachable!(),
        }
    }
}

/// How often an expression names a variable. A name that is declared again counts too,
/// which only makes this cautious.
fn mentions(e: &Expr, n: Sym) -> usize {
    let mut count = 0;
    walk(e, &mut |k| count += matches!(k, Kind::Var(v) | Kind::Call(v, _) | Kind::Method(v, _) if *v == n) as usize);
    count
}
pub fn walk(e: &Expr, f: &mut impl FnMut(&Kind)) {
    f(&e.kind);
    match &e.kind {
        Kind::Int(_) | Kind::Float(_) | Kind::Bool(_) | Kind::Text(_) | Kind::Var(_) => {}
        Kind::Call(_, v) | Kind::Method(_, v) | Kind::List(v) => v.iter().for_each(|e| walk(e, f)),
        Kind::Component(_, v) => v.iter().for_each(|e| walk(&e.1, f)),
        Kind::Handler(h) => h.captures.iter().for_each(|c| walk(&c.1, f)),
        Kind::Object(x, v) => {
            x.iter().for_each(|x| walk(x, f));
            for x in v {
                walk(&x.key, f);
                walk(&x.value, f);
            }
        }
        Kind::Field(e, _) | Kind::Neg(e) | Kind::SortKey(_, e) | Kind::Not(e) | Kind::Spread(e) | Kind::Each(_, e) | Kind::Part(_, e) | Kind::With(e, _) | Kind::EmptyLike(e) => walk(e, f),
        Kind::Index(a, b, _) | Kind::FromEnd(a, b) | Kind::Bin(_, a, b) => {
            walk(a, f);
            walk(b, f);
        }
        Kind::If(c, a, b) => {
            walk(c, f);
            walk_block(a, f);
            if let Some(b) = b {
                walk_block(b, f);
            }
        }
        Kind::Block(b) => walk_block(b, f),
        Kind::Match(x, arms) => {
            walk(x, f);
            arms.iter().for_each(|a| walk_block(&a.body, f));
        }
    }
}
/// What stands for a string of one ASCII character in `text_key`.
fn byte_key(s: &str) -> Option<i64> {
    match s.as_bytes() {
        [b] => Some(*b as i64 * 2),
        _ => None,
    }
}
fn one_byte(e: &Expr) -> Option<i64> {
    match (&e.kind, e.ty.get()) {
        (Kind::Text(s), Ty::Text) => byte_key(s),
        _ => None,
    }
}
/// Whether what comes after a block can't be reached.
fn ends(b: &Block) -> bool {
    b.stmts.last().is_some_and(|s| matches!(s.kind, StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue))
}
pub fn walk_block(b: &Block, f: &mut impl FnMut(&Kind)) {
    b.stmts.iter().for_each(|s| walk_stmt(s, f));
    if let Some(e) = &b.tail {
        walk(e, f);
    }
}
fn walk_stmt(s: &Stmt, f: &mut impl FnMut(&Kind)) {
    match &s.kind {
        StmtKind::Let { value: e, .. } | StmtKind::Expect(e) | StmtKind::Expr(e) | StmtKind::Return(Some(e)) => walk(e, f),
        StmtKind::Assign(a, _, b) => {
            walk(a, f);
            walk(b, f);
        }
        StmtKind::Mutate(a, _, b) => {
            walk(a, f);
            if let Some(b) = b {
                walk(b, f);
            }
        }
        StmtKind::While(c, b, step) => {
            walk(c, f);
            walk_block(b, f);
            step.iter().for_each(|s| walk_stmt(s, f));
        }
        StmtKind::For(_, a, body) => {
            walk(a, f);
            walk_block(body, f);
        }
        StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
    }
}


/// The number that stands for a slot's kind in the runtime.
pub fn kind(s: Slot, cell: Cell) -> i64 {
    match (s, cell) {
        (Slot::Text, _) => 2,
        (Slot::List(_), _) => 3,
        (_, Cell::Int) => 0,
        (_, Cell::Float) => 1,
        (_, Cell::Byte) => 4,
        (_, Cell::Single) => 5,
    }
}
