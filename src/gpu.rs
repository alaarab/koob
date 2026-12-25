//! An experiment: loops that several cores could share run on the graphics card instead, with the same
//! results down to the last bit. `shader` writes such a loop in WGSL, and `rounds` runs it. Whatever a shader
//! can't do for sure stays on the processor: `shader` gives up on code it doesn't know, and `rounds` throws
//! away what the card did if a round failed or left the range of 32 bits, so that a failure has its usual
//! file and line.
use crate::check::Cell;
use crate::ir::{Bin, Body, Inst, Un, R};
use crate::opt::{each, registers};
use std::collections::HashMap;
use std::fmt::Write;
use std::sync::{mpsc, Mutex, OnceLock};

/// The most rounds of loops that one round of the shared loop may take, since a card that is busy for too
/// long is reset by the system.
const LONGEST: u32 = 1 << 22;

/// A loop for the card.
pub struct Shader {
    /// Without what `src/gpu.wgsl` has.
    code: String,
    /// Which arguments of the loop are lists, in the order of their bindings.
    lists: Vec<List>,
    /// How many arguments there are, and which of them are decimals.
    floats: Vec<bool>,
}
#[derive(Clone, Copy)]
struct List {
    arg: usize,
    size: u32,
    changes: bool,
}

/// Writes the loop that `f` does some rounds of, if the card can do all that is in it.
pub fn shader(f: usize, bodies: &HashMap<usize, &Body>) -> Option<Shader> {
    let mut out = Out { bodies, code: String::new(), lists: vec![], floats: vec![], done: HashMap::new(), under: vec![] };
    out.func(f, vec![], true)?;
    let mut code = String::new();
    for (k, l) in out.lists.iter().enumerate() {
        let how = if l.changes { "read_write" } else { "read" };
        writeln!(code, "@group(0) @binding({}) var<storage, {how}> list{k}: array<u32>;", k + 2).unwrap();
    }
    code += &out.code;
    write!(code, "@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3<u32>) {{
    let k = id.x + id.y * {}u;
    if (k >= given[1]) {{ return; }}
    f{f}(i32(given[2] + k), i32(given[2] + k + 1u));
    if (bad < 0) {{ atomicStore(&failed, 1u); }}
}}\n", 64 * WIDE).unwrap();
    Some(Shader { code, lists: out.lists, floats: out.floats })
}
/// The most groups of 64 rounds next to each other.
const WIDE: u32 = 65535;
/// Where `given` has the lengths of the lists, after 0, the number of rounds and the first of them.
const LENGTHS: usize = 3;

struct Out<'b> {
    bodies: &'b HashMap<usize, &'b Body>,
    code: String,
    lists: Vec<List>,
    floats: Vec<bool>,
    /// The functions so far, for each choice of lists they are called with.
    done: HashMap<(usize, Vec<Option<usize>>), String>,
    under: Vec<usize>,
}
struct Func<'b> {
    body: &'b Body,
    /// The instructions that write each register, and how often it is read.
    defs: HashMap<R, Vec<&'b Inst>>,
    /// The lists that the parameters are, by the number of their binding.
    params: Vec<Option<usize>>,
    top: bool,
}
impl<'b> Func<'b> {
    fn new(body: &'b Body, params: Vec<Option<usize>>, top: bool) -> Self {
        let mut defs: HashMap<R, Vec<&Inst>> = HashMap::new();
        walk(&body.code, &mut |i| {
            registers(&mut i.clone(), &mut |r, w| if w { defs.entry(*r).or_default().push(i) });
        });
        Func { body, defs, params, top }
    }
    /// The only instruction that writes a register, past copies.
    fn def(&self, r: R) -> Option<&'b Inst> {
        match self.defs.get(&r).map(|d| &d[..]) {
            Some([Inst::Copy(_, a)]) => self.def(*a),
            Some([i]) if r as usize >= self.body.params => Some(i),
            _ => None,
        }
    }
    /// The parameter that a register is, past copies.
    fn param(&self, r: R) -> Option<usize> {
        match self.defs.get(&r).map(|d| &d[..]) {
            None => (r as usize) < self.body.params,
            Some([Inst::Copy(_, a)]) if r as usize >= self.body.params => return self.param(*a),
            _ => false,
        }.then_some(r as usize)
    }
}
/// `opt::each`, for as long as the code is there.
fn walk<'b>(code: &'b [Inst], f: &mut impl FnMut(&'b Inst)) {
    for i in code {
        f(i);
        match i {
            Inst::If(_, x, y) => {
                walk(x, f);
                walk(y, f);
            }
            Inst::Loop(x) => walk(x, f),
            _ => {}
        }
    }
}

impl<'b> Out<'b> {
    /// Whether a function uses a parameter as a list.
    fn takes_list(&self, f: usize, k: usize, deep: usize) -> bool {
        let Some(b) = self.bodies.get(&f).filter(|_| deep < 32) else { return false };
        let mut any = false;
        each(&b.code, &mut |i| match i {
            Inst::Item(_, l, ..) | Inst::KnownItem(_, l, ..) | Inst::Len(_, l) => any |= *l as usize == k,
            Inst::Call(_, g, args) => {
                for (n, a) in args.iter().enumerate() {
                    any |= *a as usize == k && self.takes_list(*g, n, deep + 1);
                }
            }
            _ => {}
        });
        any
    }
    /// The binding of the list in a register.
    fn list(&mut self, f: &Func, r: R) -> Option<usize> {
        if !f.top {
            return f.params[f.param(r)?];
        }
        let Some(Inst::Load(_, 0, s)) = f.def(r) else { return None };
        let arg = s.from as usize / 8;
        Some(self.lists.iter().position(|l| l.arg == arg).unwrap_or_else(|| {
            self.lists.push(List { arg, size: 0, changes: false });
            self.lists.len() - 1
        }))
    }
    /// The list that an item's address is in.
    fn place(&mut self, f: &Func, at: R) -> Option<usize> {
        let (Inst::Item(_, l, ..) | Inst::KnownItem(_, l, ..)) = f.def(at)? else { return None };
        self.list(f, *l)
    }
    fn func(&mut self, i: usize, params: Vec<Option<usize>>, top: bool) -> Option<String> {
        let key = (i, params.clone());
        if let Some(name) = self.done.get(&key) {
            return Some(name.clone());
        }
        // Shaders have no recursion.
        if self.under.contains(&i) {
            return None;
        }
        self.under.push(i);
        let body = *self.bodies.get(&i)?;
        let f = Func::new(body, params, top);
        let name = if top { format!("f{i}") } else { format!("f{i}_{}", self.done.len()) };
        let kind = |r: usize| if body.regs[r] { "u32" } else { "i32" };
        let mut s = String::new();
        if body.returns.len() > 1 {
            let parts: String = body.returns.iter().enumerate().map(|(k, &f)| format!("v{k}: {}, ", if f { "u32" } else { "i32" })).collect();
            writeln!(s, "struct {name}_out {{ {parts} }}").unwrap();
        }
        let ret = match &body.returns[..] {
            [] => String::new(),
            [f] => format!(" -> {}", if *f { "u32" } else { "i32" }),
            _ => format!(" -> {name}_out"),
        };
        let from = top as usize;
        let taken: Vec<usize> = (from..body.params).filter(|&k| top || f.params[k].is_none()).collect();
        let head: Vec<String> = taken.iter().map(|&k| format!("p{k}: {}", kind(k))).collect();
        writeln!(s, "fn {name}({}){ret} {{", head.join(", ")).unwrap();
        for k in from..body.regs.len() {
            let start = if taken.contains(&k) { format!(" = p{k}") } else { String::new() };
            writeln!(s, "var r{k}: {}{start};", kind(k)).unwrap();
        }
        self.block(&f, &body.code, &mut s, &name)?;
        if !body.returns.is_empty() {
            writeln!(s, "{}", nothing(&f, &name)).unwrap();
        }
        s += "}\n";
        self.code += &s;
        self.under.pop();
        self.done.insert(key, name.clone());
        Some(name)
    }
    fn block(&mut self, f: &Func, code: &[Inst], s: &mut String, name: &str) -> Option<()> {
        for (k, i) in code.iter().enumerate() {
            if let Inst::Bin(Bin::FAdd | Bin::FSub | Bin::FMul | Bin::FDiv, r, ..) | Inst::Un(Un::Sqrt, r, _) = i {
                // Numbers of 32 bits are rounded after each step, and only then used.
                let rounded = matches!(code.get(k + 1), Some(Inst::Un(Un::Round, _, a)) if a == r);
                let only = || {
                    let mut reads = 0;
                    each(&f.body.code, &mut |i| registers(&mut i.clone(), &mut |a, w| reads += (!w && a == r) as u32));
                    reads == 1
                };
                if !(rounded && only()) && !exact(f, i) {
                    return None;
                }
            }
            self.inst(f, i, s, name)?;
        }
        Some(())
    }
    fn inst(&mut self, f: &Func, i: &Inst, s: &mut String, name: &str) -> Option<()> {
        let stop = nothing(f, name);
        let line = match i {
            Inst::Int(r, n) => format!("r{r} = {};", small(*n)?),
            Inst::Float(r, n) => {
                let x = *n as f32;
                if x as f64 != *n || !x.is_finite() {
                    return None;
                }
                format!("r{r} = {}u;", x.to_bits())
            }
            // Only for runtime functions that the shader doesn't have.
            Inst::Desc(..) => String::new(),
            Inst::Copy(r, a) => format!("r{r} = r{a};"),
            Inst::Bin(op, r, a, b, _) => {
                let call = |f: &str| format!("r{r} = {f}(r{a}, r{b});");
                let plain = |o: &str| format!("r{r} = r{a} {o} r{b};");
                let test = |o: &str| format!("r{r} = select(0, 1, r{a} {o} r{b});");
                let keys = |o: &str| format!("r{r} = select(0, 1, key(r{a}) {o} key(r{b}));");
                match op {
                    Bin::Add | Bin::AddFast => call("int_add"),
                    Bin::Sub | Bin::SubFast => call("int_sub"),
                    Bin::Mul | Bin::MulFast => call("int_mul"),
                    Bin::Div | Bin::DivFast => call("int_div"),
                    Bin::Rem | Bin::RemFast => call("int_rem"),
                    Bin::Left => call("int_left"),
                    Bin::Right => call("int_right"),
                    Bin::And => plain("&"),
                    Bin::Or => plain("|"),
                    Bin::Xor => plain("^"),
                    Bin::Eq => test("=="),
                    Bin::Ne => test("!="),
                    Bin::Lt => test("<"),
                    Bin::Le => test("<="),
                    Bin::Gt => test(">"),
                    Bin::Ge => test(">="),
                    Bin::FAdd => call("add"),
                    Bin::FSub => format!("r{r} = add(r{a}, r{b} ^ SIGN);"),
                    Bin::FMul => call("mul"),
                    Bin::FDiv => call("div"),
                    Bin::FEq => keys("=="),
                    Bin::FNe => keys("!="),
                    Bin::FLt => keys("<"),
                    Bin::FLe => keys("<="),
                    Bin::FGt => keys(">"),
                    Bin::FGe => keys(">="),
                }
            }
            Inst::Un(op, r, a) => match op {
                Un::Not => format!("r{r} = 1 - r{a};"),
                Un::FNeg => format!("r{r} = r{a} ^ SIGN;"),
                Un::FAbs => format!("r{r} = r{a} & REST;"),
                Un::Sqrt => format!("r{r} = root(r{a});"),
                Un::Floor => format!("r{r} = round_down(r{a});"),
                Un::Ceil => format!("r{r} = round_up(r{a});"),
                Un::ToSingle => format!("r{r} = from_int(r{a});"),
                Un::Round => format!("r{r} = r{a};"),
                Un::ToFloat => return None,
            },
            // One of the loop's arguments.
            Inst::Load(r, 0, x) if f.top => {
                let k = x.from as usize / 8;
                let float = x.cell == Cell::Float;
                if self.floats.len() <= k {
                    self.floats.resize(k + 1, false);
                }
                self.floats[k] = float;
                let from = |k: usize| format!("given[ARGS + {k}u]");
                format!("r{r} = {};", if float { from(k) } else { format!("i32({})", from(k)) })
            }
            Inst::Load(r, at, x) => {
                let l = self.place(f, *at)?;
                let word = |more: u32| format!("list{l}[(r{at}_at + {}u) >> 2u]", x.from + more);
                match x.cell {
                    Cell::Single => format!("r{r} = part({});", word(0)),
                    Cell::Int => format!("r{r} = wide({}, {});", word(0), word(4)),
                    Cell::Byte => format!("r{r} = i32(({} >> (((r{at}_at + {}u) & 3u) * 8u)) & 255u);", word(0), x.from),
                    Cell::Float => return None,
                }
            }
            Inst::Store(at, x, r) => {
                if f.top && *at == 0 {
                    return None;
                }
                let l = self.place(f, *at)?;
                self.lists[l].changes = true;
                let word = |more: u32| format!("list{l}[(r{at}_at + {}u) >> 2u]", x.from + more);
                match x.cell {
                    Cell::Single => format!("{} = r{r};", word(0)),
                    Cell::Int => format!("{} = u32(r{r}); {} = u32(r{r} >> 31u);", word(0), word(4)),
                    // Other rounds change other words, as long as an item has its own.
                    Cell::Byte if self.lists[l].size % 4 == 0 => {
                        let by = format!("(((r{at}_at + {}u) & 3u) * 8u)", x.from);
                        format!("{0} = ({0} & ~(255u << {by})) | (u32(r{r}) << {by});", word(0))
                    }
                    _ => return None,
                }
            }
            Inst::Len(r, a) => {
                let l = self.list(f, *a)?;
                format!("r{r} = i32(given[{}u]);", LENGTHS + l)
            }
            Inst::Item(r, list, i, size, _) | Inst::KnownItem(r, list, i, size) => {
                let l = self.list(f, *list)?;
                // Addresses have to stay in one variable.
                if f.defs[r].len() != 1 || self.lists[l].size != 0 && self.lists[l].size != *size {
                    return None;
                }
                self.lists[l].size = *size;
                format!("let r{r}_at = item(r{i}, given[{}u], {size}u);", LENGTHS + l)
            }
            Inst::Call(outs, g, args) => {
                let mut lists = vec![];
                for (k, &a) in args.iter().enumerate() {
                    lists.push(if self.takes_list(*g, k, 0) { Some(self.list(f, a)?) } else { None });
                }
                let some: Vec<String> = args.iter().zip(&lists).filter(|a| a.1.is_none()).map(|a| format!("r{}", a.0)).collect();
                let name = self.func(*g, lists, false)?;
                let call = format!("{name}({})", some.join(", "));
                let set = match &outs[..] {
                    [] => format!("{call};"),
                    [r] => format!("r{r} = {call};"),
                    _ => {
                        let sets: String = outs.iter().enumerate().map(|(k, r)| format!(" r{r} = x.v{k};")).collect();
                        format!("{{ let x = {call};{sets} }}")
                    }
                };
                format!("{set} if (bad < 0) {{ {stop} }}")
            }
            Inst::Runtime(Some(r), "to_int", args) => format!("r{r} = to_int(r{});", args[0]),
            Inst::Runtime(Some(r), "noise", args) => format!("r{r} = noise(r{});", args[0]),
            Inst::Runtime(None, "fail", _) => format!("stop(); {stop}"),
            Inst::Runtime(..) | Inst::Text(..) | Inst::Given(..) | Inst::Cores { .. } => return None,
            Inst::If(c, x, y) => {
                writeln!(s, "if (r{c} != 0) {{").unwrap();
                self.block(f, x, s, name)?;
                if !y.is_empty() {
                    s.push_str("} else {\n");
                    self.block(f, y, s, name)?;
                }
                "}".into()
            }
            Inst::Loop(x) => {
                writeln!(s, "loop {{\nrounds++;\nif (rounds > {LONGEST}u) {{ stop(); }}\nif (bad < 0) {{ {stop} }}").unwrap();
                self.block(f, x, s, name)?;
                "}".into()
            }
            Inst::Break => "break;".into(),
            Inst::Continue => "continue;".into(),
            Inst::Return(rs) => match &rs[..] {
                [] => "return;".into(),
                [r] => format!("return r{r};"),
                rs => format!("return {name}_out({});", rs.iter().map(|r| format!("r{r}")).collect::<Vec<_>>().join(", ")),
            },
        };
        s.push_str(&line);
        s.push('\n');
        Some(())
    }
}
/// Leaves a function that failed.
fn nothing(f: &Func, name: &str) -> String {
    match f.body.returns.len() {
        0 => "return;".into(),
        1 => "return 0;".into(),
        _ => format!("return {name}_out();"),
    }
}
fn small(n: i64) -> Option<String> {
    let n = i32::try_from(n).ok()?;
    Some(if n == i32::MIN { "STOP".into() } else { n.to_string() })
}
/// Whether a product that isn't rounded has all its digits, as in what comes before and after `noise`.
fn exact(f: &Func, i: &Inst) -> bool {
    let &Inst::Bin(Bin::FMul, _, a, b, _) = i else { return false };
    let Some(Inst::Float(_, by)) = f.def(b) else { return false };
    let power = *by > 0.0 && by.to_bits() << 12 == 0;
    // One that gets smaller could lose digits, unless it was a whole number.
    let whole = f.defs.get(&a).is_some_and(|d| d.iter().all(|d| matches!(d, Inst::Un(Un::Floor, ..))));
    power && (*by >= 1.0 || whole && *by > 1e-20)
}

// ---- Running ----

const TOP: &str = include_str!("gpu.wgsl");
const FAST: &str = include_str!("gpu_fast.wgsl");
const SURE: &str = include_str!("gpu_sure.wgsl");

struct Card {
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// The arithmetic that this card gets right.
    math: &'static str,
    /// Nanoseconds for each tick of the card's clock, if it has one to look at.
    tick: Option<f32>,
    name: String,
}
/// What one run took, in milliseconds.
#[derive(Clone, Copy, Default)]
struct Took {
    all: f64,
    /// The part that the card spent computing, if it can tell.
    busy: f64,
}
struct Ready {
    shader: Shader,
    pipeline: Option<wgpu::ComputePipeline>,
    /// Used again as long as they are large enough.
    buffers: Vec<wgpu::Buffer>,
    back: Option<wgpu::Buffer>,
}

fn card() -> Option<&'static Card> {
    static CARD: OnceLock<Option<Card>> = OnceLock::new();
    CARD.get_or_init(|| {
        let c = open();
        match &c {
            Some(c) => eprintln!("gpu: {}, {}", c.name, if c.math == FAST { "its own arithmetic passed the test" } else { "arithmetic with integers only" }),
            None => eprintln!("gpu: there is no graphics card that gives exact results"),
        }
        c
    }).as_ref()
}
fn open() -> Option<Card> {
    // Direct3D compiles these shaders slowly, so it only gets them when there is nothing else.
    let adapter = [wgpu::Backends::VULKAN | wgpu::Backends::METAL, wgpu::Backends::DX12].into_iter().find_map(|backends| {
        let mut how = wgpu::InstanceDescriptor::new_without_display_handle();
        how.backends = backends;
        let options = wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() };
        pollster::block_on(wgpu::Instance::new(how).request_adapter(&options)).ok()
    })?;
    let clock = adapter.features() & wgpu::Features::TIMESTAMP_QUERY;
    let info = adapter.get_info();
    let limits = adapter.limits();
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: clock,
        required_limits: limits,
        ..Default::default()
    })).ok()?;
    let tick = (!clock.is_empty()).then(|| queue.get_timestamp_period());
    let mut card = Card { device, queue, math: FAST, tick, name: format!("{} ({:?}, {:?})", info.name, info.backend, info.device_type) };
    let how = std::env::var("KOOB_GPU").unwrap_or_default();
    if how == "sure" || !card.right() {
        card.math = SURE;
        if !card.right() {
            return None;
        }
    }
    Some(card)
}

/// Numbers of every kind, many of them next to where something changes.
fn hard_numbers(n: usize) -> Vec<u32> {
    let mut x = 1u64;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 16) as u32
    };
    let edges = [0, 1, 2, 0x7fffff, 0x800000, 0x800001, 0x3f800000, 0x3f800001, 0x3f7fffff, 0x7f7fffff, 0x7f7ffffe, 0x4b000000, 0x4b7fffff, 0x4effffff, 0x4f000000, 0x33800000, 0x33800001, 0x3effffff];
    (0..n).map(|_| {
        let r = next();
        let sign = r << 31;
        match r >> 1 & 7 {
            0 => sign | edges[(next() % edges.len() as u32) as usize],
            1 => sign | (next() & 0x7fffff),
            2 => sign | (next() & 0xffffff),
            3 => sign | 0x3f800000 | (next() & 0x7ff),
            4 => sign | 0x3f800000 | (next() & 0x7ff) << 12,
            5 | 6 => sign | (0x30000000 + (next() & 0x1fffffff)),
            _ => next() & 0xff7fffff,
        }
    }).collect()
}
impl Card {
    /// Compares the card's arithmetic with the processor's.
    fn right(&self) -> bool {
        const TESTS: usize = 1 << 17;
        let a = hard_numbers(2 * TESTS);
        // Results of a round: what each operation gave, and whether it said that it isn't sure.
        let mut list = vec![0u32; 32 * TESTS];
        for k in 0..TESTS {
            // Close to each other as often as not, so that differences lose digits.
            let b = if k % 2 == 0 { a[2 * k + 1] } else { a[2 * k] ^ (a[2 * k + 1] & 0x80ffffff) };
            // Infinity and what isn't a number never get this far.
            let b = if f32::from_bits(b).is_finite() { b } else { b ^ 0x40000000 };
            list[32 * k..32 * k + 2].copy_from_slice(&[a[2 * k], b]);
        }
        let ops = ["add(a, b)", "mul(a, b)", "div(a, b)", "root(a)", "round_down(a)", "round_up(a)", "u32(to_int(a))", "from_int(i32(a))",
            "noise(i32(a))", "u32(select(0, 1, key(a) < key(b)))", "u32(int_mul(i32(a) >> (b & 31u), i32(b) >> (a & 31u)))", "u32(int_add(i32(a), i32(b)))", "sure_add(a, b)", "sure_mul(a, b)"];
        let mut code = "@group(0) @binding(2) var<storage, read_write> list0: array<u32>;\n@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3<u32>) {
            if (id.x >= given[1]) { return; }\nlet at = id.x * 32u; let a = list0[at]; let b = list0[at + 1u];\n".to_string();
        for (k, op) in ops.iter().enumerate() {
            writeln!(code, "bad = 0; list0[at + {}u] = {op}; list0[at + {}u] = u32(bad) >> 31u;", 2 + 2 * k, 3 + 2 * k).unwrap();
        }
        code += "}\n";
        let shader = Shader { code, lists: vec![List { arg: 0, size: 128, changes: true }], floats: vec![false] };
        let mut ready = Ready { shader, pipeline: None, buffers: vec![], back: None };
        let bytes = unsafe { std::slice::from_raw_parts_mut(list.as_mut_ptr() as *mut u8, list.len() * 4) };
        if self.run(&mut ready, &[0], 0, TESTS as u32, &mut [(bytes, TESTS)]).is_none() {
            return false;
        }
        let mut wrong = [0; 32];
        for r in list.chunks(32) {
            let (a, b) = (f32::from_bits(r[0]), f32::from_bits(r[1]));
            let (i, j) = (r[0] as i32, r[1] as i32);
            let int = |n: Option<i32>| n.map(|n| n as u32);
            // Without a result, the card has to say so.
            let float = |x: f32| x.is_finite().then(|| x.to_bits());
            let hash = |n: i32| {
                let mut z = (n as i64 as u64).wrapping_add(0x9e3779b97f4a7c15);
                z = (z ^ z >> 30).wrapping_mul(0xbf58476d1ce4e5b9);
                z = (z ^ z >> 27).wrapping_mul(0x94d049bb133111eb);
                ((z ^ z >> 31) >> 40) as f32 / 16777216.0
            };
            let want = [float(a + b), float(a * b), float(a / b), float(a.sqrt()), float(a.floor()), float(a.ceil()),
                int((a.abs() < 2147483648.0).then_some(a as i32)), float(i as f32), float(hash(i)), Some((a < b) as u32),
                int((i >> (r[1] & 31)).checked_mul(j >> (r[0] & 31))), int(i.checked_add(j)), float(a + b), float(a * b)];
            for (k, want) in want.iter().enumerate() {
                let (got, unsure) = (r[2 + 2 * k], r[3 + 2 * k] == 1);
                // Being unsure is never wrong, but only products of ints may be without a need.
                let fine = if unsure { want.is_none() || k == 10 && want.is_some_and(|w| (w as i32).unsigned_abs() > 2_140_000_000) } else { *want == Some(got) };
                if !fine && wrong[k] == 0 && std::env::var_os("KOOB_GPU_TIMES").is_some() {
                    eprintln!("gpu: {} of {:08x} and {:08x} gave {got:08x} (unsure: {unsure}) instead of {want:08x?}", ops[k], r[0], r[1]);
                }
                wrong[k] += !fine as u32;
            }
        }
        wrong.iter().all(|&n| n == 0)
    }
    /// Does rounds `from` up to `from + count` on the card, and changes the lists only if all of them are fine.
    fn run(&self, r: &mut Ready, args: &[u32], from: u32, count: u32, lists: &mut [(&mut [u8], usize)]) -> Option<Took> {
        let start = std::time::Instant::now();
        let d = &self.device;
        let limits = d.limits();
        if r.shader.lists.len() + 2 > limits.max_storage_buffers_per_shader_stage as usize
            || lists.iter().any(|l| l.0.len() as u64 > limits.max_storage_buffer_binding_size.min(limits.max_buffer_size))
        {
            return None;
        }
        let Ready { shader, pipeline, buffers, back } = r;
        let pipeline = pipeline.get_or_insert_with(|| {
            let args = format!("const ARGS: u32 = {}u;\n", LENGTHS + shader.lists.len());
            let source = format!("{TOP}{}{args}{}", self.math, shader.code);
            if std::env::var_os("SHOW_SHADER").is_some() {
                eprintln!("{args}{}", shader.code);
            }
            let module = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(source.into()) });
            // Written out, because a layout that comes from the shader leaves out what it doesn't use.
            let entries: Vec<_> = (0..shader.lists.len() + 2).map(|k| wgpu::BindGroupLayoutEntry {
                binding: k as u32,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: k == 0 || k > 1 && !shader.lists[k - 2].changes },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }).collect();
            let group = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &entries });
            let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&group)], ..Default::default() });
            d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: None, layout: Some(&layout), module: &module, entry_point: Some("main"), compilation_options: Default::default(), cache: None,
            })
        });
        // 0 is what `gpu_fast.wgsl` needs.
        let mut given = vec![0, count, from];
        given.extend(lists.iter().map(|l| l.1 as u32));
        given.extend(args);
        let given: Vec<u8> = given.iter().flat_map(|x| x.to_le_bytes()).collect();
        use wgpu::BufferUsages as Use;
        let changes: Vec<bool> = shader.lists.iter().map(|l| l.changes).collect();
        // Next to what the shader gets: whether it failed, and the times.
        let sizes = [given.len(), 32].into_iter().chain(lists.iter().map(|l| l.0.len())).map(|n| (n as u64).next_multiple_of(4).max(16));
        for (k, size) in sizes.clone().enumerate() {
            if buffers.get(k).is_none_or(|b| b.size() < size) {
                let more = if k == 1 { Use::QUERY_RESOLVE } else { Use::empty() };
                let b = d.create_buffer(&wgpu::BufferDescriptor {
                    label: None, size: if k < 2 { size.max(1024) } else { size }, usage: Use::STORAGE | Use::COPY_DST | Use::COPY_SRC | more, mapped_at_creation: false,
                });
                if k < buffers.len() { buffers[k] = b } else { buffers.push(b) }
            }
        }
        let times = self.tick.map(|_| d.create_query_set(&wgpu::QuerySetDescriptor { label: None, ty: wgpu::QueryType::Timestamp, count: 2 }));
        self.queue.write_buffer(&buffers[0], 0, &given);
        self.queue.write_buffer(&buffers[1], 0, &[0; 4]);
        for (l, b) in lists.iter().zip(&buffers[2..]) {
            let whole = l.0.len() / 4 * 4;
            self.queue.write_buffer(b, 0, &l.0[..whole]);
            if whole < l.0.len() {
                let mut last = [0; 4];
                last[..l.0.len() - whole].copy_from_slice(&l.0[whole..]);
                self.queue.write_buffer(b, whole as u64, &last);
            }
        }
        let entries: Vec<_> = buffers.iter().zip(sizes).enumerate().map(|(k, (b, size))| wgpu::BindGroupEntry {
            binding: k as u32,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: b, offset: 0, size: wgpu::BufferSize::new(if k == 1 { 4 } else { size }) }),
        }).collect();
        let group = d.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &pipeline.get_bind_group_layout(0), entries: &entries });
        let mut e = d.create_command_encoder(&Default::default());
        {
            let writes = times.as_ref().map(|q| wgpu::ComputePassTimestampWrites { query_set: q, beginning_of_pass_write_index: Some(0), end_of_pass_write_index: Some(1) });
            let mut pass = e.begin_compute_pass(&wgpu::ComputePassDescriptor { label: None, timestamp_writes: writes });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            let groups = count.div_ceil(64);
            pass.dispatch_workgroups(groups.min(WIDE), groups.div_ceil(WIDE), 1);
        }
        if let Some(q) = &times {
            e.resolve_query_set(q, 0..2, &buffers[1], 256);
        }
        // Everything that comes back is in one buffer.
        let whole = |l: &(&mut [u8], usize)| (l.0.len() as u64).next_multiple_of(4);
        let total = 32 + lists.iter().zip(&changes).filter(|l| *l.1).map(|l| whole(l.0)).sum::<u64>();
        if back.as_ref().is_none_or(|b| b.size() < total) {
            *back = Some(d.create_buffer(&wgpu::BufferDescriptor { label: None, size: total, usage: Use::MAP_READ | Use::COPY_DST, mapped_at_creation: false }));
        }
        let back = back.as_ref().unwrap();
        e.copy_buffer_to_buffer(&buffers[1], 0, back, 0, 4);
        if times.is_some() {
            e.copy_buffer_to_buffer(&buffers[1], 256, back, 16, 16);
        }
        let mut at = 32;
        for ((l, b), _) in lists.iter().zip(&buffers[2..]).zip(&changes).filter(|l| *l.1) {
            if !l.0.is_empty() {
                e.copy_buffer_to_buffer(b, 0, back, at, whole(l));
                at += whole(l);
            }
        }
        self.queue.submit([e.finish()]);
        let (send, wait) = mpsc::channel();
        let part = back.slice(..total);
        part.map_async(wgpu::MapMode::Read, move |r| send.send(r.is_ok()).unwrap());
        d.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        if !wait.recv().ok()? {
            return None;
        }
        let mut took = Took::default();
        let failed = {
            let bytes = part.get_mapped_range().ok()?;
            let number = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
            if let Some(tick) = self.tick {
                took.busy = number(24).saturating_sub(number(16)) as f64 * tick as f64 / 1e6;
            }
            let failed = bytes[..4] != [0; 4];
            let mut at = 32;
            for (l, _) in lists.iter_mut().zip(&changes).filter(|l| !failed && *l.1) {
                let n = l.0.len();
                l.0.copy_from_slice(&bytes[at..at + n]);
                at += n.next_multiple_of(4);
            }
            failed
        };
        back.unmap();
        took.all = start.elapsed().as_secs_f64() * 1e3;
        (!failed).then_some(took)
    }
}

/// The loops that the card can do, by the address of the function for the processor.
static LOOPS: Mutex<Option<HashMap<usize, Ready>>> = Mutex::new(None);

/// Whether loops should go to the card, as KOOB_GPU says.
pub fn wanted() -> bool {
    std::env::var("KOOB_GPU").is_ok_and(|v| !v.is_empty() && v != "0")
}
extern "C" {
    static mut jit_gpu: Option<extern "C" fn(usize, *const i64, i64, i64, i64) -> i32>;
}
pub fn add(address: *const u8, shader: Shader) {
    unsafe { jit_gpu = Some(rounds) };
    let ready = Ready { shader, pipeline: None, buffers: vec![], back: None };
    LOOPS.lock().unwrap().get_or_insert_default().insert(address as usize, ready);
}
/// Forgets the loops, before their code is freed.
pub fn clear() {
    *LOOPS.lock().unwrap() = None;
}
/// The start of the runtime's `Obj`. The items come after it.
#[repr(C)]
struct Head {
    count: i64,
    len: i64,
    cap: i64,
    desc: i64,
}
/// Does the rounds of a loop, unless this returns 0. Then nothing has changed.
extern "C" fn rounds(f: usize, args: *const i64, n: i64, from: i64, to: i64) -> i32 {
    let mut loops = LOOPS.lock().unwrap();
    let Some(r) = loops.as_mut().and_then(|l| l.get_mut(&f)) else { return 0 };
    let done = (|| {
        let args = unsafe { std::slice::from_raw_parts(args, n as usize) };
        let (first, end) = (u32::try_from(from).ok()?, i32::try_from(to).ok()? as u32);
        let mut given = vec![];
        for (k, &a) in args.iter().enumerate() {
            let list = r.shader.lists.iter().any(|l| l.arg == k);
            given.push(if list {
                0
            } else if r.shader.floats.get(k) == Some(&true) {
                (f64::from_bits(a as u64) as f32).is_finite().then_some((f64::from_bits(a as u64) as f32).to_bits())?
            } else {
                i32::try_from(a).ok()? as u32
            });
        }
        let mut lists = vec![];
        for l in &r.shader.lists {
            let at = args[l.arg] as usize;
            let same = r.shader.lists.iter().any(|m| m.arg != l.arg && args[m.arg] == args[l.arg]);
            let len = unsafe { (*(at as *const Head)).len } as usize;
            if same && r.shader.lists.iter().any(|m| m.changes && args[m.arg] == args[l.arg]) || i32::try_from(len * l.size as usize).is_err() {
                return None;
            }
            // The loop has the only count of a list that it changes, and the others are only read.
            let bytes = unsafe { std::slice::from_raw_parts_mut((at + size_of::<Head>()) as *mut u8, len * l.size as usize) };
            lists.push((bytes, len));
        }
        card()?.run(r, &given, first, end.checked_sub(first)?, &mut lists)
    })();
    if std::env::var_os("KOOB_GPU_TIMES").is_some() {
        match done {
            Some(t) => eprintln!("gpu: {} rounds, {:.4} ms, busy {:.4} ms", to - from, t.all, t.busy),
            None => eprintln!("gpu: gave {} rounds back", to - from),
        }
    }
    done.is_some() as i32
}
