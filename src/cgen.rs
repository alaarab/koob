//! Writes a program as C, for clang to optimize: native executables, and WebAssembly.
use crate::check::{Cell, Global, Program, Slot, Ty};
use crate::opt;
use crate::ir::{kind, runtime_functions, Bin, Body, Inst, Locs, Lower, Un, R};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write;
use crate::page::Page;
use crate::web::Game;
use std::rc::Rc;

#[path = "choices.rs"]
pub(crate) mod choices;

pub const RUNTIME: &str = include_str!("runtime.c");
/// What a `Part` uses of the runtime that the program around it has. Its functions follow.
const PART: &str = r#"
typedef union { int64_t i; double f; } Slot;
_Noreturn void rt_fail(int64_t, int64_t);
_Noreturn void rt_fail_index(int64_t, int64_t, int64_t);
_Noreturn void rt_out_of_steps(int64_t);
_Noreturn void rt_out_of_stack(int64_t);
void rt_given(int64_t, int64_t, int64_t, int64_t);
void rt_free(int64_t);
#ifdef __wasm__
// The browser watches the stack.
#define CHECK_STACK(line)
#else
#define CHECK_STACK(line) if (__builtin_expect((uintptr_t)__builtin_frame_address(0) < run->stack_end, 0)) rt_out_of_stack(line);
#endif
// GCC can't take three of six fields out of several items at once, but it can if each field has a
// pointer that it knows nothing about.
#if defined(__GNUC__) && !defined(__clang__)
#define APART(p) __asm__("" : "+r"(p));
#else
#define APART(p)
#endif
#define COUNT_ROUNDS(i, end, line) if (__builtin_expect((end > i ? (uint64_t)end - (uint64_t)i : 0) >= (uint64_t)run->steps, 0)) { run->steps = -1; rt_out_of_steps(line); } \
    run->steps -= (end > i ? end - i : 0) + 1;
#define COUNT_STEP(line) if (__builtin_expect(--run->steps < 0, 0)) rt_out_of_steps(line);
"#;
/// These do the usual case without a call, where the loop around it can reuse the length.
/// The runtime still handles growth, sharing, shifting, references and errors.
const QUICK: &str = r#"
static inline void quick_retain(int64_t x) { keep(OBJ(x)); }
static inline void quick_release(int64_t x) { if (let_go(OBJ(x))) rt_free(x); }
static inline void quick_copy_words(int64_t to, int64_t from, int64_t n) { __builtin_memcpy(SLOTS(OBJ(to)), SLOTS(OBJ(from)), n * 8); }
static inline int64_t quick_unique(int64_t x, int64_t d) { return OBJ(x)->count == 1 ? x : rt_unique(x, d); }
static inline int64_t quick_last(int64_t x) { return OBJ(x)->len - 1; }
static inline int64_t quick_push(int64_t x, int64_t d) {
    Obj *o = OBJ(x);
    if (__builtin_expect(o->count != 1 || o->len == o->cap, 0)) return rt_push(x, d);
    o->len++;
    return x;
}
static inline int64_t quick_remove(int64_t x, int64_t i, int64_t loc) {
    Obj *o = OBJ(x);
    if (i < 0 || i != o->len - 1 || o->desc->refs) return rt_remove(x, i, loc);
    o->len--;
    return x;
}
"#;

pub enum Target {
    /// Exports what the page calls to run this game.
    Web(Game),
    /// The same for a page made of HTML.
    Page(Page),
    /// A part of a program in Rust, which gives the code these functions.
    Part(Vec<usize>),
}

impl Target {
    /// Whether this function is called from outside.
    fn needs(&self, i: usize) -> bool {
        match self {
            Target::Web(g) => [Some(g.start), Some(g.update), Some(g.draw), g.sound].contains(&Some(i)),
            Target::Page(p) => [p.start, p.view, p.next].contains(&i) || p.memo.contains(&i),
            Target::Part(_) => true,
        }
    }
}

struct Out<'a> {
    tables: &'a crate::tables::Tables,
    used: BTreeSet<usize>,
    code: String,
    /// The functions with more arguments than a browser can take individually.
    packed: HashSet<usize>,
    /// The functions whose calls first look at what is known.
    memo: HashSet<usize>,
    texts: Vec<Rc<str>>,
    /// The kinds of lists that have a description here, whose number is the place in this.
    lists: Vec<u32>,
    /// What functions are called here, if not by their number.
    names: Rc<HashMap<usize, String>>,
    /// A native function that does a range of iterations.
    worker: bool,
    /// Whether the rounds of the next loop are counted already.
    counted: bool,
    /// Whether the next loop counts its steps where it is left.
    until: bool,
    /// Where the steps are, from `Borrow` to the end of the loop after it.
    left: Option<R>,
    /// Whether the next loop is the one after `Borrow`.
    borrowed: bool,
    /// Which registers of the function are pointers to an item.
    places: Vec<bool>,
    /// The numbers of registers that only ever hold one, and the numbers that others are set to.
    numbers: HashMap<R, i64>,
    starts: HashMap<R, Vec<Option<i64>>>,
    /// The lists that have a place in the frame, and how many items are in it.
    frames: HashMap<R, i64>,
    /// Those whose fields have a pointer each in the loop that is being written.
    apart: Vec<R>,
    /// Whether the code is a `Part`, which counts its steps.
    part: bool,
    /// The place of the function that is being written.
    line: String,
    hot: bool,
    /// A live page reads its numbers from an array.
    live: bool,
    single: bool,
    choices: Option<choices::Facts>,
}

/// See `Out::some_rounds`.
fn numbers(b: &Body) -> (HashMap<R, i64>, HashMap<R, Vec<Option<i64>>>) {
    let (mut numbers, mut writes) = (HashMap::new(), vec![0u32; b.regs.len()]);
    writes[..b.params].fill(1);
    opt::each(&b.code, &mut |i| {
        opt::registers(&mut crate::cores::shallow(i), &mut |r, w| writes[*r as usize] += w as u32);
        if let Inst::Int(r, n) = i {
            numbers.insert(*r, *n);
        }
    });
    numbers.retain(|&r, _| writes[r as usize] == 1);
    let mut starts: HashMap<R, Vec<Option<i64>>> = HashMap::new();
    opt::each(&b.code, &mut |i| if let Inst::Copy(r, a) = i {
        starts.entry(*r).or_default().push(numbers.get(a).copied());
    });
    (numbers, starts)
}
fn c_type(float: bool) -> &'static str {
    if float { "double" } else { "int64_t" }
}
fn reg_type(b: &Body, r: usize) -> &'static str {
    if b.is_single(r as R) { "float" } else { c_type(b.regs[r]) }
}
fn ret_type(r: &[bool]) -> String {
    match r {
        [] => "void".into(),
        [f] => c_type(*f).into(),
        _ => format!("struct ret_{}", r.iter().map(|&f| if f { 'f' } else { 'i' }).collect::<String>()),
    }
}
/// A callback that changes its copy of the state takes a count of its own.
fn keep_state(p: &Program, f: usize) -> String {
    let (_, ty, owned) = p.signatures[f].params[0];
    if !owned {
        return String::new();
    }
    p.types.slots(ty).iter().enumerate().filter(|(_, slot)| slot.is_ref()).map(|(i, _)| format!("    rt_retain(s{i});\n")).collect()
}

fn part_header(s: &mut String) {
    s.push_str("#define PART\n");
    s.push_str(RUNTIME.split("// ---- Failing ----").next().unwrap());
    s.push_str(PART);
    for (name, params, ret) in runtime_functions() {
        let params: Vec<&str> = params.iter().map(|&f| c_type(f)).collect();
        let params = if params.is_empty() { "void".into() } else { params.join(", ") };
        if !["empty_list", "fail", "fail_index", "cores"].contains(&name) {
            writeln!(s, "{} rt_{name}({params});", ret.map_or("void", c_type)).unwrap();
        }
    }
}

fn invoke(i: usize, b: &Body, first: &str) -> String {
    let args: Vec<String> = std::iter::once(first.to_string()).chain((0..b.params).map(|k| if b.regs[k] { format!("((const Slot *)a)[{k}].f") } else { format!("a[{k}]") })).collect();
    let call = format!("f{i}({})", args.join(", "));
    let set = |k: usize, v: &str| if b.returns[k] { format!(" ((Slot *)r)[{k}].f = {v};") } else { format!(" r[{k}] = {v};") };
    match b.returns.len() {
        0 => format!(" {call};"),
        1 => set(0, &call),
        n => format!(" {} x = {call};{}", ret_type(&b.returns), (0..n).map(|k| set(k, &format!("x.v{k}"))).collect::<String>()),
    }
}

/// One loop from the same optimized body that the JIT saw. The enclosing
/// version supplies its heap and step location, even after a reload.
#[cfg(all(live, target_os = "linux"))]
pub(crate) fn hot(p: &Program, group: &[(usize, &Body)], count: bool) -> String {
    let mut o = Out::new(p);
    o.hot = true;
    o.part = count;
    o.names = Rc::new(group.iter().enumerate().map(|(k, &(i, _))| (i, format!("f{k}"))).collect());
    // Define callees before the functions that call them.
    for (k, &(i, body)) in group.iter().enumerate().rev() {
        o.line = format!("lines[{k}]");
        o.func(i, body);
    }
    let mut s = String::new();
    o.shapes(group.iter().map(|&(_, b)| b), &mut s);
    o.data(p, &mut s);
    s.push_str(&o.code);
    let body = invoke(0, group[0].1, "run, lines");
    writeln!(s, "void enter(const int64_t *a, int64_t *r, Run *run, const int64_t *lines) {{{body} }}").unwrap();
    s
}

#[cfg(all(live, target_os = "linux"))]
pub(crate) fn hot_header(bindings: &str) -> String {
    let mut s = String::new();
    part_header(&mut s);
    s.push_str(bindings);
    s.push_str(QUICK);
    s
}

/// Returns the C code, and the table that turns a location's number into a file and line.
pub fn generate(p: &Program, funcs: &[usize], target: Target, inside: &[String]) -> (String, Locs) {
    let kernel = lower(p, funcs, &target, None, |_, _| false);
    emit(p, target, kernel, inside)
}

pub(crate) fn lower(p: &Program, funcs: &[usize], target: &Target, numbers: Option<&mut Vec<u64>>, separate: impl Fn(usize, &Body) -> bool) -> crate::kernel::Kernel {
    let mut locs = Locs::default();
    let host = match target {
        Target::Part(given) => Some(given.iter().enumerate().map(|(k, &i)| (i, k as i64)).collect()),
        _ => None,
    };
    let mut bodies: Vec<Body> = funcs.iter().map(|&i| Lower::with_host(p, &mut locs, i, host.as_ref())).collect();
    // In play, a function returning a number can read it from the page.
    // Do this before inlining so a different value doesn't change its callers.
    if let Some(numbers) = numbers {
        for b in &mut bodies {
            if b.params != 0 { continue; }
            let [value, Inst::Return(out), ..] = &mut b.code[..] else { continue };
            let (r, bits) = match *value {
                Inst::Int(r, n) => (r, n as u64),
                Inst::Float(r, n) => (r, n.to_bits()),
                _ => continue,
            };
            if out[..] == [r] {
                *value = Inst::Given(vec![r], numbers.len() as i64, vec![], crate::ir::NO_CALL);
                numbers.push(bits);
            }
        }
    }
    let memo = if let Target::Page(page) = target { Some(&page.memo) } else { None };
    let (bodies, funcs) = opt::with_memo(p, &mut locs, funcs, bodies, &mut [], |i| target.needs(i), false, memo, separate);
    crate::kernel::Kernel { bodies, funcs, locs }
}

pub(crate) fn emit(p: &Program, target: Target, kernel: crate::kernel::Kernel, inside: &[String]) -> (String, Locs) {
    pieces(p, target, kernel, inside, None)
}

// Either NaN wins. For equal zeros, the sign decides.
fn extreme(op: Bin, x: &str, y: &str) -> String {
    let (compare, invert) = if op == Bin::FMin { ("<", "") } else { (">", "!") };
    format!("{x} != {x} || {x} {compare} {y} || ({x} == {y} && {invert}__builtin_signbit({x})) ? {x} : {y}")
}

/// Offsets in the single C file. Keep the declarations and literals identical
/// in every group, so a change to their layout invalidates every user.
#[derive(Default)]
pub(crate) struct Groups {
    pub(crate) direct: bool,
    pub(crate) settings: bool,
    pub(crate) texts: HashMap<String, usize>,
    declarations: usize,
    functions: usize,
    memo: usize,
    ends: Vec<usize>,
}

impl Groups {
    pub(crate) fn sources(&self, code: &str, settings: &str) -> Vec<String> {
        if self.ends.is_empty() { return vec![]; }
        let mut header = String::new();
        part_header(&mut header);
        header.push_str("extern const volatile Slot settings[];\n");
        header.push_str(&code[self.declarations..self.memo]);
        let mut from = self.functions;
        let mut files = vec![];
        for &end in &self.ends {
            files.push(format!("{header}{}", &code[from..end]));
            from = end;
        }
        files[0].push_str(settings);
        files.push(format!("#define LIVE\n{}{}", &code[..self.functions], &code[from..]));
        files
    }
}

pub(crate) fn pieces(p: &Program, target: Target, kernel: crate::kernel::Kernel, inside: &[String], mut groups: Option<&mut Groups>) -> (String, Locs) {
    let live = groups.is_some();
    let crate::kernel::Kernel { bodies, funcs, mut locs } = kernel;
    let funcs = &funcs;
    let mut o = Out::new(p);
    if let Target::Page(p) = &target {
        o.memo = p.memo.clone();
    }
    // A browser accepts up to 1000 parameters. Leave room for the return address
    // of a struct and the runtime pointer. A Part can be built into a wasm program too.
    o.packed.extend(funcs.iter().zip(&bodies).filter_map(|(&i, b)| (b.params > 998).then_some(i)));
    o.part = matches!(target, Target::Part(_));
    o.live = live;
    // Stable boundaries when the size of a body changes.
    // A direct base needs all its objects. Leave one of eight slots for the runtime.
    let direct = groups.as_ref().is_some_and(|g| g.direct);
    let parts = if direct { 7 } else { 12 };
    let width = funcs.len().div_ceil(parts).max(1);
    if o.part {
        o.lists = (0..p.types.list_count()).collect();
    }
    let mut used = HashSet::new();
    let mut helpers = HashMap::new();
    let mut extremes = HashSet::new();
    if direct {
        for (name, params, ret) in runtime_functions() {
            helpers.insert(name, (params, ret));
        }
    }
    // Export each helper with its first caller. Changing the call then
    // changes that group without rebuilding the runtime.
    let mut export = |code: &mut String, name: &'static str| {
        if !used.insert(name) || !direct { return; }
        let Some((params, ret)) = helpers.remove(name) else { return };
        let params = params.iter().enumerate().map(|(k, &f)| format!("{} a{k}", c_type(f))).collect::<Vec<_>>();
        let args = (0..params.len()).map(|k| format!("a{k}")).collect::<Vec<_>>().join(", ");
        let result = ret.map_or("void", c_type);
        let params = if params.is_empty() { "void".into() } else { params.join(", ") };
        writeln!(code, r#"__attribute__((export_name("rule_rt_{name}"))) {result} rule_rt_{name}({params}) {{ return rt_{name}({args}); }}"#).unwrap();
    };
    for (k, (&i, b)) in funcs.iter().zip(&bodies).enumerate() {
        if live {
            opt::each(&b.code, &mut |i| match *i {
                Inst::Runtime(_, "sin" | "cos", ..) => {
                    export(&mut o.code, "sin");
                    export(&mut o.code, "cos");
                }
                Inst::Runtime(_, "rect", ..) => {
                    export(&mut o.code, "rect");
                    export(&mut o.code, "line");
                }
                Inst::Runtime(_, "circle", ..) => {
                    export(&mut o.code, "circle");
                    export(&mut o.code, "rect");
                }
                Inst::Runtime(_, name, ..) => export(&mut o.code, name),
                Inst::Bin(op @ (Bin::FMin | Bin::FMax), ..) if direct && extremes.insert(op) => {
                    let name = if op == Bin::FMin { "rule_min" } else { "rule_max" };
                    let value = extreme(op, "x", "y");
                    writeln!(o.code, r#"__attribute__((export_name("{name}"))) double {name}(double x, double y) {{ return {value}; }}"#).unwrap();
                }
                _ => {}
            });
        }
        if o.part {
            o.line = locs.0.len().to_string();
            locs.0.push((p.funcs[i].0, p.funcs[i].1.line));
        }
        // A caller must keep the call even if the current body returns
        // a constant, ignores arguments or never returns.
        if direct && b.params <= 998 {
            writeln!(o.code, "__attribute__((weak, noinline, export_name(\"rule{i}\")))").unwrap();
        }
        o.func(i, b);
        if let Some(g) = &mut groups {
            if (k + 1) % width == 0 || k + 1 == funcs.len() {
                g.ends.push(o.code.len());
            }
        }
    }

    let mut s = String::from(if matches!(target, Target::Page(_)) { "#define PAGE\n" } else { "" });
    if !p.tables.objects.is_empty() { s.push_str("#define TABLES\n"); }
    if o.part {
        part_header(&mut s);
        s.push_str(QUICK);
    } else {
        if live {
            // Skip parsing whole families of helpers when no one calls them.
            let calls = |names: &[&str]| names.iter().any(|n| used.contains(n));
            if !calls(&["slice", "slice_eq", "find"]) { s.push_str("#define NO_TEXT_SEARCH\n"); }
            if !calls(&["show"]) { s.push_str("#define NO_SHOW\n"); }
            if !calls(&["sort", "sort_by"]) { s.push_str("#define NO_SORT\n"); }
            if !calls(&["sin", "cos"]) { s.push_str("#define NO_TRIG\n"); }
            if !calls(&["exp", "ln", "pow"]) { s.push_str("#define NO_POWERS\n"); }
            if !calls(&["find_int", "find_text", "known", "insert"]) { s.push_str("#define NO_MAPS\n"); }
        }
        s.push_str(RUNTIME);
        if live {
            s.push_str("\ntypedef union { int64_t i; double f; } Slot;\nextern const volatile Slot settings[];\n");
        }
    }
    if let Some(g) = groups.as_ref().filter(|g| g.direct) {
        // Keep exactly the helpers that a replacement body can call.
        for op in ["add", "sub", "mul"] {
            let check = if op == "mul" { op.to_string() } else { format!("__builtin_{op}") };
            writeln!(s, r#"__attribute__((export_name("rule_{op}"))) int64_t rule_{op}(int64_t a, int64_t b, int loc) {{
    int64_t result;
    if ({check}_overflow(a, b, &result)) rt_fail(ARITHMETIC, loc);
    return result;
}}"#).unwrap();
        }
        for (op, sign) in [("div", "/"), ("rem", "%")] {
            writeln!(s, r#"__attribute__((export_name("rule_{op}"))) int64_t rule_{op}(int64_t a, int64_t b, int loc) {{
    if (b == 0 || (b == -1 && a == INT64_MIN)) rt_fail(ARITHMETIC, loc);
    return a {sign} b;
}}"#).unwrap();
        }
        s.push_str(r#"_Static_assert(sizeof(Obj) == 32 && __builtin_offsetof(Obj, len) == 8, "list layout");
__attribute__((export_name("rule_index"))) void rule_index(int64_t i, int64_t n, int loc) {
    if ((uint64_t)i >= (uint64_t)n) rt_fail_index(i, n, loc);
}
"#);
        if g.settings {
            s.push_str(r#"__attribute__((export_name("rule_setting"))) int64_t rule_setting(int i) { return settings[i + 4].i; }
"#);
        }
    }
    s.push_str("\n// ---- The program ----\n\n");
    if let Some(g) = &mut groups { g.declarations = s.len(); }
    o.shapes(bodies.iter(), &mut s);
    let root = match &target {
        Target::Page(app) => Some(app.start),
        Target::Web(game) => Some(game.start),
        Target::Part(_) => None,
    };
    let page = matches!(target, Target::Page(_));
    let save = root.map(|i| {
        let ty = p.signatures[i].ret;
        let (info, lists) = crate::script::save::web(p, inside, ty);
        let desc = lists.into_iter().map(|l| format!("&d{},", o.list(l))).collect::<String>();
        (ty, info, desc)
    });
    o.data(p, &mut s);
    for (&i, b) in funcs.iter().zip(&bodies) {
        o.declare(&mut s, i, b);
    }
    if let Target::Page(page) = &target {
        let memo = || funcs.iter().zip(&bodies).filter(|(i, _)| page.memo.contains(i));
        if live {
            for (&i, b) in memo() {
                let params = b.regs[..b.params].iter().map(|&f| c_type(f)).collect::<Vec<_>>().join(", ");
                writeln!(s, "{} m{i}({params});", ret_type(&b.returns)).unwrap();
            }
        }
        if let Some(g) = &mut groups { g.memo = s.len(); }
        memo().for_each(|(&i, b)| s += &remember(p, i, b, live));
    } else if let Some(g) = &mut groups { g.memo = s.len(); }
    if let Some(g) = &mut groups {
        g.functions = s.len();
        for end in &mut g.ends { *end += s.len(); }
    }
    s.push_str(&o.code);
    // Only the runtime piece defines these accessors. Each points at
    // permanent data already present in this build.
    if let Some(g) = groups.as_mut().filter(|g| g.direct) {
        if !o.texts.is_empty() {
            s.push_str("__attribute__((export_name(\"rule_text\"))) int64_t rule_text(int i) {\n    static const Obj *const texts[] = {");
            for (i, text) in o.texts.iter().enumerate() {
                g.texts.insert(text.to_string(), i);
                write!(s, "&t{i}.o,").unwrap();
            }
            s.push_str("};\n    return VAL(texts[i]);\n}\n");
        }
        for (i, l) in o.lists.iter().enumerate() {
            writeln!(s, r#"__attribute__((export_name("rule_list{l}"))) int64_t rule_list{l}(void) {{ return VAL(&d{i}); }}"#).unwrap();
        }
    }
    if let Target::Page(_) = target {
        check_layouts(p);
    }
    match target {
        Target::Part(_) => {
            for (i, b) in funcs.iter().zip(&bodies) {
                let body = invoke(*i, b, "run");
                writeln!(s, "static void c{i}(const int64_t *a, int64_t *r, Run *run) {{{body} }}").unwrap();
            }
            let calls: Vec<String> = funcs.iter().map(|i| format!("c{i}")).collect();
            let descs: String = (0..o.lists.len()).map(|l| format!("&d{l}, ")).collect();
            writeln!(s, "static const Call calls[] = {{{}}};\nstatic const Desc *const descs[] = {{{descs}NULL}};", calls.join(", ")).unwrap();
        }
        Target::Page(Page { start, view, next, memo }) => {
            let find = |f: usize| &bodies[funcs.iter().position(|&i| i == f).unwrap()];
            let state = &find(start).returns;
            let n = state.len();
            for (i, &f) in state.iter().enumerate() {
                writeln!(s, "static {} s{i};", c_type(f)).unwrap();
            }
            let all = (0..n).map(|i| format!("s{i}")).collect::<Vec<_>>().join(", ");
            let set = |call: String| match n {
                1 => format!("    s0 = {call};\n"),
                _ => format!("    {} r = {call};\n{}", ret_type(state), (0..n).map(|i| format!("    s{i} = r.v{i};\n")).collect::<String>()),
            };
            let keep = keep_state(p, view);
            writeln!(s, "static void drop_old(void);\nstatic void show(void) {{\n{keep}    {} h = f{view}({all});\n    show_page((Html){{h.v0, h.v1, h.v2}});\n    drop_old();\n}}", ret_type(&find(view).returns)).unwrap();
            s.push_str("static void drop_old(void) {\n");
            for i in funcs.iter().filter(|i| memo.contains(i)) {
                writeln!(s, "    drop{i}();").unwrap();
            }
            s.push_str("}\n");
            writeln!(s, "__attribute__((export_name(\"open\"))) void web_open(void) {{\n{}    show();\n}}", set(format!("f{start}()"))).unwrap();
            s.push_str("__attribute__((export_name(\"event\"))) void web_event(int path, int value, int checked, int key, double x, double y) {\n");
            s.push_str("    int64_t on = find_handlers((const int *)given.at, path);\n    rt_retain(on);\n");
            s.push_str("    int64_t v = text_from(given.at + path * 4, value), k = text_from(given.at + path * 4 + value, key);\n");
            s.push_str(&set(format!("f{next}({all}, on, v, checked, k, x, y)")));
            s.push_str("    rt_release(on), rt_release(v), rt_release(k);\n    show();\n}\n");
        }
        Target::Web(Game { start, update, draw, sound }) => {
            let find = |f: usize| &bodies[funcs.iter().position(|&i| i == f).unwrap()];
            let state = &find(start).returns;
            let own = p.signatures[update].params[0].2;
            let ty = p.signatures[start].ret;
            let n = state.len();
            for (i, &f) in state.iter().enumerate() {
                writeln!(s, "static {} s{i};", c_type(f)).unwrap();
            }
            let set = |call: String| {
                if n == 1 {
                    return format!("    s0 = {call};\n");
                }
                let sets: String = (0..n).map(|i| format!("    s{i} = r.v{i};\n")).collect();
                format!("    {} r = {call};\n{sets}", ret_type(state))
            };
            let all: Vec<String> = (0..n).map(|i| format!("s{i}")).collect();
            writeln!(s, "__attribute__((export_name(\"start\"))) void web_start(void) {{\n{}}}", set(format!("f{start}()"))).unwrap();
            // The rest of update's parameters are the input's slots and the time step.
            let rest = &find(update).regs[n..find(update).params];
            let params: Vec<String> = rest.iter().enumerate().map(|(i, &f)| format!("{} a{i}", if f { "double" } else { "int" })).collect();
            let args: Vec<String> = all.iter().cloned().chain(rest.iter().enumerate().map(|(i, &f)| if f && p.single { format!("(double)(float)a{i}") } else { format!("a{i}") })).collect();
            writeln!(s, "__attribute__((export_name(\"update\"))) void web_update({}) {{", params.join(", ")).unwrap();
            let refs: Vec<usize> = (0..n).filter(|&i| p.types.slots(ty)[i].is_ref()).collect();
            if !own {
                refs.iter().for_each(|i| writeln!(s, "    int64_t old{i} = s{i};").unwrap());
            }
            s.push_str(&set(format!("f{update}({})", args.join(", "))));
            if !own {
                refs.iter().for_each(|i| writeln!(s, "    rt_release(old{i});").unwrap());
            }
            if let Some(f) = sound {
                s.push_str(&keep_state(p, f));
                writeln!(s, "    f{f}({});", all.join(", ")).unwrap();
            }
            let keep = keep_state(p, draw);
            writeln!(s, "}}\n__attribute__((export_name(\"draw\"))) void web_draw(void) {{\n    if (shapes) shapes->len = 0;\n{keep}    f{draw}({});\n    host_frame(shapes ? BYTES(shapes) : 0, shapes ? shapes->len : 0, background);\n}}", all.join(", ")).unwrap();
            // The state's hash lets a test in the browser compare itself with a native run.
            writeln!(s, "__attribute__((export_name(\"state_hash\"))) int64_t web_hash(void) {{\n    int64_t h = 0;").unwrap();
            for (i, k) in p.types.slots(ty).iter().enumerate() {
                let name = match k {
                    Slot::Int | Slot::Byte => "int",
                    Slot::Float => "float",
                    Slot::Text => "text",
                    Slot::List(_) => "list",
                };
                writeln!(s, "    h = rt_hash_{name}(h, s{i});").unwrap();
            }
            s.push_str("    return h;\n}\n");
        }
    }
    if let Some((ty, info, desc)) = save {
        web_state(&mut s, &p.types.slots(ty), &info, &desc, page);
    }
    (s, locs)
}

/// How many instructions a piece of an executable has at least, before the next can start, and at most, if its functions aren't larger.
/// A program that isn't larger than one piece can be stays whole. The tests make pieces small with PIECE.
const PIECE: (usize, usize) = (4_000, 16_000);

fn limits() -> (usize, usize) {
    std::env::var("PIECE").ok().and_then(|n| n.parse().ok()).map_or(PIECE, |n: usize| (n, 4 * n))
}
/// A piece has a copy of its own of what its loops call in other pieces, so that clang can put it into the loop. That's for functions with up to
/// so many instructions, and for so many instructions in all.
const COPIED: (usize, usize) = (200, 2_000);
/// How many places in the source a block of `Blocks` has.
const BLOCK: usize = 1 << 12;

/// Which places in the source each function has: blocks of numbers that depend on its name, so that they stay when others change.
#[derive(Default)]
pub(crate) struct Blocks<const BITS: u32> {
    taken: HashSet<usize>,
    pub(crate) rows: Vec<(u32, usize, u32)>,
}
impl<const BITS: u32> Blocks<BITS> {
    /// A script keeps dense location numbers for step and stack checks.
    #[cfg(host_jit)]
    pub(crate) fn after(entries: usize) -> Self {
        Self { taken: (0..entries.div_ceil(BLOCK)).collect(), rows: vec![] }
    }

    pub(crate) fn lower(&mut self, p: &Program, i: usize, name: u64, given: Option<&HashMap<usize, i64>>) -> Body {
        // The highest numbers mean that there is no place.
        let all = (1 << BITS) / BLOCK - 1;
        let (mut at, mut blocks) = (name as usize % all, 1);
        loop {
            while at + blocks > all || (at..at + blocks).any(|k| self.taken.contains(&k)) {
                at = if at + blocks >= all { 0 } else { at + 1 };
            }
            let first = (at * BLOCK) as u32;
            let mut locs = Locs(vec![], None, first);
            let body = Lower::with_host(p, &mut locs, i, given);
            let need = locs.0.len().div_ceil(BLOCK).max(1);
            if need <= blocks {
                self.taken.extend(at..at + blocks);
                self.rows.extend(locs.0.iter().enumerate().map(|(k, l)| (first + k as u32, l.0, l.1)));
                return body;
            }
            blocks = need;
        }
    }
}

/// The C code of an executable that calls `main`: one file, or several for a large program. What clang makes of them belongs together.
/// An edit changes only the files of the functions that it reaches, and the first one, which has the lines.
pub fn native(p: &Program, funcs: &[usize], main: usize, files: &[String]) -> Vec<String> {
    let mut seen = HashMap::new();
    let mut names = HashMap::new();
    let hash = |s: &str| u64::from_le_bytes(blake3::hash(s.as_bytes()).as_bytes()[..8].try_into().unwrap());
    for &i in funcs {
        let (file, f) = &p.funcs[i];
        let name = format!("{} {}", files.get(*file).map_or("", |f| f), p.named(f.name, Global::Func(i)));
        // Functions without a name of their own count.
        let n = seen.entry(name.clone()).and_modify(|n| *n += 1).or_insert(0);
        names.insert(i, hash(&format!("{name} {n}")));
    }
    let mut blocks = Blocks::<32>::default();
    let bodies = funcs.iter().map(|&i| blocks.lower(p, i, names[&i], None)).collect();
    let (bodies, funcs) = opt::program(p, &mut Locs::default(), funcs, bodies, &mut [], |i| i == main, true);
    let optimize = std::env::var_os("SKIP_OPTIMIZER").is_none();

    // The rounds of a loop that cores share come after the function that has the loop.
    let place: HashMap<usize, usize> = funcs.iter().enumerate().map(|(k, &f)| (f, k)).collect();
    // A loop that is written once for each length of a list has several calls of the same rounds, which are still one function.
    let mut order: Vec<Vec<usize>> = vec![];
    let mut ordered = HashSet::new();
    for (k, _) in funcs.iter().enumerate().filter(|f| names.contains_key(f.1)) {
        let mut group = vec![k];
        let mut at = 0;
        while let Some(&k) = group.get(at) {
            opt::each(&bodies[k].code, &mut |i| match i {
                Inst::Cores { f, .. } if ordered.insert(*f) => group.push(place[f]),
                _ => {}
            });
            at += 1;
        }
        order.push(group);
    }
    let limits = limits();
    let several = bodies.iter().map(|b| opt::size(&b.code)).sum::<usize>() > limits.1;
    let mut pieces: Vec<Vec<usize>> = vec![vec![]];
    let mut size = 0;
    for group in order {
        let own: usize = group.iter().map(|&k| opt::size(&bodies[k].code)).sum();
        // Where a piece ends depends on names, so after an edit most of them end where they did.
        let ends = size >= limits.0 && names[&funcs[group[0]]] % 4 == 0;
        if several && size > 0 && (ends || size + own > limits.1) {
            pieces.push(vec![]);
            size = 0;
        }
        size += own;
        pieces.last_mut().unwrap().extend(group);
    }

    let mut home = vec![0; funcs.len()];
    pieces.iter().enumerate().for_each(|(n, piece)| piece.iter().for_each(|&k| home[k] = n));
    let called = |k: usize| {
        let mut all = BTreeSet::new();
        opt::each(&bodies[k].code, &mut |i| if let Inst::Call(_, f, ..) | Inst::Cores { f, .. } = i { all.insert(place[f]); });
        all
    };
    fn in_loops(code: &[Inst], inside: bool, f: &mut impl FnMut(usize)) {
        for i in code {
            match i {
                Inst::Loop(x, _) => in_loops(x, true, f),
                Inst::If(_, x, y) => [x, y].into_iter().for_each(|x| in_loops(x, inside, f)),
                Inst::Call(_, g, ..) if inside => f(*g),
                _ => {}
            }
        }
    }
    let mut outside = HashSet::from([place[&main]]);
    let mut copied = vec![];
    for (n, piece) in pieces.iter().enumerate() {
        let (mut copies, mut left) = (vec![], COPIED.1);
        for &k in piece {
            // All of what cores share are rounds of a loop.
            in_loops(&bodies[k].code, !names.contains_key(&funcs[k]), &mut |f| {
                let (to, size) = (place[&f], opt::size(&bodies[place[&f]].code));
                if home[to] != n && size <= COPIED.0.min(left) && !copies.contains(&to) {
                    left -= size;
                    copies.push(to);
                }
            });
        }
        for &k in piece.iter().chain(&copies) {
            outside.extend(called(k).into_iter().filter(|to| home[*to] != n && !copies.contains(to)));
        }
        copied.push(copies);
    }
    let mut written = HashMap::new();
    for piece in &pieces {
        let mut last = (0, 0);
        for &k in piece {
            last = if let Some(n) = names.get(&funcs[k]) { (*n, 0) } else { (last.0, last.1 + 1) };
            written.insert(funcs[k], if last.1 == 0 { format!("f_{:x}", last.0) } else { format!("f_{:x}_{}", last.0, last.1) });
        }
    }
    let written = Rc::new(written);
    // Clang puts a function that is called in one place right there, and works the numbers that it always gets into it. A loop that makes
    // lists is written twice, as shared rounds and as it was for when one fails. That second call must not change this. Without such
    // numbers a large function is often faster by itself.
    let mut lone = HashSet::new();
    if !several {
        let mut sites = vec![0; funcs.len()];
        let mut shared = vec![];
        for b in &bodies {
            opt::each(&b.code, &mut |i| match i {
                Inst::Call(_, f, ..) => sites[place[f]] += 1,
                Inst::Cores { f, alone: true, .. } => shared.push(place[f]),
                _ => {}
            });
        }
        for k in shared {
            let mut fixed = HashSet::new();
            opt::each(&bodies[k].code, &mut |i| if let Inst::Int(r, _) | Inst::Float(r, _) = i { fixed.insert(*r); });
            opt::each(&bodies[k].code, &mut |i| if let Inst::Call(_, f, args, _) = i {
                if args.iter().any(|r| fixed.contains(r)) {
                    lone.insert(place[f]);
                }
            });
        }
        lone.retain(|&k: &usize| sites[k] == 2);
    }

    let code = |s: &mut String, n: usize| {
        let mut o = Out::new(p);
        o.names = written.clone();
        let seen = |k: usize| several && outside.contains(&k) && !copied[n].contains(&k);
        let mut heads = BTreeSet::new();
        for &k in pieces[n].iter().chain(&copied[n]) {
            o.worker = funcs[k] >= p.funcs.len();
            heads.insert(k);
            heads.extend(called(k));
            let start = o.code.len();
            if optimize { o.choices = choices::Facts::new(&bodies[k]); }
            o.func(funcs[k], &bodies[k]);
            if seen(k) {
                o.code.replace_range(start..start + "static ".len(), "");
            } else if !several && lone.contains(&k) {
                o.code.insert_str(start, "__attribute__((always_inline)) inline ");
            }
        }
        o.shapes(heads.iter().map(|&k| &bodies[k]), s);
        o.data(p, s);
        // In the order of their names, because their numbers change with other functions.
        let mut heads: Vec<(String, bool)> = heads.into_iter().map(|k| (o.head(funcs[k], &bodies[k]), seen(k))).collect();
        heads.sort_unstable();
        for (head, seen) in &heads {
            writeln!(s, "{};", if *seen { &head["static ".len()..] } else { head }).unwrap();
        }
        s.push_str(&o.code);
    };
    const PROGRAM: &str = "\n// ---- The program ----\n\n";
    let mut tables = String::from(if p.tables.objects.is_empty() { "" } else { "#define TABLES\n" });
    let mut alone = false;
    bodies.iter().for_each(|b| opt::each(&b.code, &mut |i| alone |= matches!(i, Inst::Cores { alone: true, .. })));
    if alone {
        tables.push_str("#define OWN_HEAPS\n");
    }
    let mut s = format!("{tables}{}{RUNTIME}{PROGRAM}", if several { "#define PIECES\n" } else { "" });
    let first = place[&main];
    if several {
        writeln!(s, "{};", &{ let mut o = Out::new(p); o.names = written.clone(); o.head(main, &bodies[first]) }["static ".len()..]).unwrap();
    } else {
        code(&mut s, 0);
    }
    let rows: String = blocks.rows.iter().map(|l| format!("{{{},{},{}}},", l.0, l.1, l.2)).collect();
    let files: String = files.iter().map(|f| format!("{f:?},")).collect();
    writeln!(s, "static const int64_t locs[][3] = {{{rows}{{0,0,0}}}};\nstatic const char *const files[] = {{{files}}};").unwrap();
    s.push_str("int main(int argc, char **argv) {\n    arg_count = argc - 1, arg_list = argv + 1;\n    rt_locs = locs, rt_files = files;\n    watch_stack();\n");
    let left = "#ifdef CHECK_MEMORY\n    if (first.live) fprintf(stderr, \"%lld values were left in memory\\n\", (long long)first.live), exit(99);\n#endif\n";
    let call = &written[&main];
    if p.signatures[main].ret == Ty::Int {
        writeln!(s, "    int64_t code = {call}();\n{left}    write_out();\n    return (int)code;\n}}").unwrap();
    } else {
        writeln!(s, "    {call}();\n{left}    write_out();\n    return 0;\n}}").unwrap();
    }
    let mut all = vec![s];
    if several {
        all.extend((0..pieces.len()).map(|n| {
            let mut s = format!("{tables}#define PIECE\n{RUNTIME}{PROGRAM}");
            code(&mut s, n);
            s
        }));
    }
    all
}

/// The registers that only ever hold the address of an item, to load from it or store to it. C
/// compilers do several rounds of a loop at once only if they see such an address as a pointer.
fn places(b: &Body) -> Vec<bool> {
    let mut places = vec![false; b.regs.len()];
    opt::each(&b.code, &mut |i| {
        if let Inst::Item(r, ..) | Inst::KnownItem(r, ..) = i {
            places[*r as usize] = true;
        }
    });
    opt::each(&b.code, &mut |i| {
        let mut others = |r: &R| places[*r as usize] = false;
        match i {
            Inst::Load(r, ..) => others(r),
            Inst::Store(_, _, r) => others(r),
            Inst::Item(_, l, i, ..) | Inst::KnownItem(_, l, i, _) => [l, i].into_iter().for_each(others),
            Inst::If(c, ..) => others(c),
            Inst::Loop(..) => {}
            i => opt::registers(&mut i.clone(), &mut |r, _| others(r)),
        }
    });
    places
}

/// The fields that a counted loop reads and that get a pointer each: the item, its list, and where in
/// the item the field is. Only for items that GCC can't take apart itself. If the loop also stores
/// something, this would hide that a store and a load are of the same item.
fn apart(code: &[Inst], b: &Body, places: &[bool]) -> Vec<(R, R, u32)> {
    let inside = opt::written(code);
    let mut writes = vec![0; b.regs.len()];
    opt::each(&b.code, &mut |i| {
        if !matches!(i, Inst::If(..) | Inst::Loop(..)) {
            opt::written(std::slice::from_ref(i)).iter().for_each(|&r| writes[r as usize] += 1);
        }
    });
    let mut items = std::collections::BTreeMap::new();
    let mut stores = false;
    opt::each(code, &mut |i| match i {
        Inst::KnownItem(r, l, _, size) if places[*r as usize] && writes[*r as usize] == 1 && !inside.contains(l) => {
            items.insert(*r, (*l, *size, BTreeSet::new(), false));
        }
        Inst::Load(_, at, s) => {
            if let Some((_, size, fields, hard)) = items.get_mut(at) {
                let count = *size / s.cell.size();
                *hard |= count != 3 && !count.is_power_of_two();
                fields.insert(s.from);
            }
        }
        Inst::Store(..) => stores = true,
        _ => {}
    });
    items.retain(|_, i| i.3 && !stores);
    items.into_iter().flat_map(|(r, (l, _, fields, _))| fields.into_iter().map(move |from| (r, l, from))).collect()
}

impl<'a> Out<'a> {
    /// Whether a loop is known to have more rounds than are worth writing out, but so few that clang might. With more it never does,
    /// and then it may still take two or four rounds at once.
    fn some_rounds(&self, code: &[Inst]) -> bool {
        let Some(Inst::Bin(Bin::Lt | Bin::Le | Bin::Gt | Bin::Ge, _, a, b, _)) = code.iter().find(|i| matches!(i, Inst::Bin(..))) else { return false };
        let (i, limit) = if self.numbers.contains_key(b) { (a, b) } else { (b, a) };
        let (Some(&limit), Some(starts)) = (self.numbers.get(limit), self.starts.get(i)) else { return false };
        // The next number comes from an addition, so it isn't among them.
        starts.iter().flatten().any(|s| (9..=64).contains(&s.abs_diff(limit)))
    }
    fn new(p: &'a Program) -> Out<'a> {
        Out {
            tables: &p.tables, used: BTreeSet::new(),
            worker: false,
            code: String::new(), packed: HashSet::new(), memo: HashSet::new(), texts: vec![], lists: vec![], names: Rc::default(), counted: false, until: false, left: None, borrowed: false, places: vec![], numbers: HashMap::new(), starts: HashMap::new(), frames: HashMap::new(), apart: vec![],
            part: false, line: String::new(), hot: false, live: false, single: p.single, choices: None,
        }
    }
    fn name(&self, i: usize) -> String {
        self.names.get(&i).cloned().unwrap_or_else(|| format!("f{i}"))
    }
    /// The functions of a `Part` hand on a pointer to what they need of the heap.
    /// The runtime can also reach run->steps through the active heap while
    /// hashing or comparing lists, so this pointer must allow aliasing.
    fn declare(&self, s: &mut String, i: usize, b: &Body) {
        if self.packed.contains(&i) {
            let fields: String = (0..b.params).map(|k| format!("{} r{k}; ", reg_type(b, k))).collect();
            writeln!(s, "struct args{i} {{ {fields}}};").unwrap();
            // This also packs calls from the entry points that pass the page's state.
            let run = if self.part { "run, " } else { "" };
            writeln!(s, "#define f{i}({run}...) packed{i}({run}(struct args{i}){{__VA_ARGS__}})").unwrap();
        }
        writeln!(s, "{};", self.head(i, b)).unwrap();
    }
    fn head(&self, i: usize, b: &Body) -> String {
        let local = if self.live { "" } else { "static " };
        if self.packed.contains(&i) {
            let run = if self.part { "Run *run, " } else { "" };
            return format!("{local}{} packed{i}({run}struct args{i} args)", ret_type(&b.returns));
        }
        let run = if self.hot { Some("Run *run, const int64_t *lines") } else { self.part.then_some("Run *run") };
        let params: Vec<String> = run.map(String::from).into_iter().chain((0..b.params).map(|k| format!("{} r{k}", reg_type(b, k)))).collect();
        let params = if params.is_empty() { "void".into() } else { params.join(", ") };
        format!("{local}{} {}({params})", ret_type(&b.returns), self.name(i))
    }
    /// The structs that functions return which have several results.
    fn shapes<'b>(&self, bodies: impl Iterator<Item = &'b Body>, s: &mut String) {
        let shapes: BTreeSet<&Vec<bool>> = bodies.map(|b| &b.returns).filter(|r| r.len() > 1).collect();
        for r in shapes {
            let fields: String = r.iter().enumerate().map(|(i, &f)| format!("{} v{i}; ", c_type(f))).collect();
            writeln!(s, "{} {{ {fields}}};", ret_type(r)).unwrap();
        }
    }
    /// The number of the description of a kind of list.
    fn list(&mut self, l: u32) -> usize {
        self.lists.iter().position(|&x| x == l).unwrap_or_else(|| {
            self.lists.push(l);
            self.lists.len() - 1
        })
    }
    /// The texts, and the descriptions of lists, that the code so far uses.
    fn data(&mut self, p: &Program, s: &mut String) {
        // Only emit the reachable part of a table in each compilation unit.
        let mut used = std::mem::take(&mut self.used);
        let mut todo: Vec<_> = used.iter().copied().collect();
        while let Some(i) = todo.pop() {
            let obj = &p.tables.objects[i];
            if let Some(l) = obj.list { self.list(l); }
            for &(_, to) in &obj.refs {
                if used.insert(to) { todo.push(to); }
            }
        }
        // Every kind of list that these lists hold needs a description too.
        let mut rows = String::new();
        let mut i = 0;
        while let Some(&l) = self.lists.get(i) {
            let (slots, layout) = (p.types.slots(p.types.item(l)), p.layout(l));
            let kinds: Vec<String> = slots
                .iter()
                .zip(&layout.cells)
                .map(|(&s, &(at, cell))| {
                    let inner = if let Slot::List(l) = s { format!("&d{}", self.list(l)) } else { "NULL".into() };
                    format!("{{{}, {at}, {{{inner}}}}}", kind(s, cell))
                })
                .collect();
            let refs = slots.iter().filter(|s| s.is_ref()).count();
            writeln!(rows, "static const SlotKind k{i}[] = {{{}}};", kinds.join(", ")).unwrap();
            writeln!(rows, "static const Desc d{i} = {{{}, {refs}, {}, k{i}, {}}};", slots.len(), layout.size, p.floats(l) as u8).unwrap();
            i += 1;
        }
        for i in 0..self.lists.len() {
            writeln!(s, "static const Desc d{i};").unwrap();
        }
        s.push_str(&rows);
        // A pointer can be 32 bits on the web, but its slot always takes eight.
        if !used.is_empty() {
            s.push_str("typedef union { uint64_t bits; const void *ptr; } Word;\n");
        }
        for &i in &used {
            let obj = &p.tables.objects[i];
            writeln!(s, "static const struct Table{i} {{ Obj header; Word data[{}]; }} table{i};", obj.words.len().max(1)).unwrap();
        }
        for &i in &used {
            let obj = &p.tables.objects[i];
            let n = obj.len;
            let d = obj.list.map_or("NULL".into(), |l| format!("&d{}", self.list(l)));
            let mut words: Vec<_> = obj.words.iter().map(|w| format!("{{0x{w:x}ULL}}")).collect();
            for &(k, to) in &obj.refs {
                words[k] = format!("{{.ptr=&table{to}}}");
            }
            if words.is_empty() { words.push("{0}".into()); }
            writeln!(s, "static const struct Table{i} table{i} = {{{{FOREVER, {n}, {n}, {{{d}}}}}, {{{}}}}};", words.join(",")).unwrap();
        }
        for (i, t) in self.texts.iter().enumerate() {
            let n = t.len();
            let bytes: Vec<String> = t.bytes().map(|b| b.to_string()).collect();
            let body = if n == 0 { "0".into() } else { bytes.join(",") };
            writeln!(s, "static struct {{ Obj o; uint8_t b[{}]; }} t{i} = {{{{FOREVER, {n}, {n}, {{NULL}}}}, {{{body}}}}};", n.max(1)).unwrap();
        }
    }
    /// Where the steps that are left are counted.
    fn steps(&self) -> String {
        self.left.map_or("run->steps".into(), |r| format!("r{r}"))
    }
    fn func(&mut self, i: usize, b: &Body) {
        let once = if self.part { crate::budget::body(b) } else { None };
        let b = once.as_ref().unwrap_or(b);
        writeln!(self.code, "{} {{", self.head(i, b)).unwrap();
        if self.packed.contains(&i) {
            for k in 0..b.params {
                writeln!(self.code, "{} r{k} = args.r{k};", reg_type(b, k)).unwrap();
            }
        }
        self.places = places(b);
        (self.numbers, self.starts) = numbers(b);
        self.frames.clear();
        for kind in ["int64_t", "double", "float", "char"] {
            let is = |&k: &usize| kind == if self.places[k] { "char" } else { reg_type(b, k) };
            let star = if kind == "char" { "*" } else { "" };
            let v: Vec<String> = (b.params..b.regs.len()).filter(is).map(|k| format!("{star}r{k} = 0")).collect();
            if !v.is_empty() {
                writeln!(self.code, "{kind} {};", v.join(", ")).unwrap();
            }
        }
        if self.part {
            let check = if opt::has_calls(&b.code) { format!("CHECK_STACK({}) ", self.line) } else { String::new() };
            writeln!(self.code, "{check}COUNT_STEP({})", self.line).unwrap();
        }
        self.block(&b.code, b, false);
        self.code.push_str("__builtin_unreachable();\n}\n");
    }
    fn cast(&self, at: R) -> &'static str {
        if self.places[at as usize] { "" } else { "(uintptr_t)" }
    }
    fn value(&self, r: R) -> &'static str {
        if self.places[r as usize] { "" } else { "VAL" }
    }
    fn block(&mut self, mut code: &[Inst], b: &Body, in_loop: bool) {
        // A flat match can become thousands of nested ifs. Keep the other
        // branch and what comes after it off the compiler's call stack.
        let mut pending = vec![];
        loop {
            while let Some((i, rest)) = code.split_first() {
                code = rest;
                if in_loop && self.guarded(i, b) { continue; }
                if let Inst::If(c, yes, no) = i {
                    writeln!(self.code, "if (r{c}) {{").unwrap();
                    pending.push((no.as_slice(), rest));
                    code = yes;
                } else {
                    self.inst(i, b);
                }
            }
            let Some((other, rest)) = pending.pop() else { break };
            if other.is_empty() {
                self.code.push_str("}\n");
                code = rest;
            } else {
                self.code.push_str("} else {\n");
                pending.push((&[], rest));
                code = other;
            }
        }
    }
    fn inst(&mut self, i: &Inst, b: &Body) {
        let list = |v: &[R]| v.iter().map(|r| format!("r{r}")).collect::<Vec<_>>().join(", ");
        let pass = |v: &[R]| {
            let prefix = if self.hot { "run, lines" } else if self.part { "run" } else { return list(v) };
            if v.is_empty() { prefix.into() } else { format!("{prefix}, {}", list(v)) }
        };
        let line = match i {
            Inst::Int(r, n) if *n == i64::MIN => format!("r{r} = -INT64_C({}) - 1;", i64::MAX),
            Inst::Int(r, n) => format!("r{r} = INT64_C({n});"),
            Inst::Float(r, n) if n.is_nan() => format!("r{r} = ((union {{ uint64_t bits; double value; }}){{0x{:x}ULL}}).value;", n.to_bits()),
            Inst::Float(r, n) if n.is_finite() => format!("r{r} = {n:e};"),
            Inst::Float(r, n) => format!("r{r} = {}__builtin_inf();", if *n < 0.0 { "-" } else { "" }),
            Inst::Table(r, i, k) => {
                let id = self.tables.values[*i][*k] as usize;
                self.used.insert(id);
                format!("r{r} = VAL(&table{id});")
            }
            Inst::Text(r, s) => {
                let k = self.texts.iter().position(|t| t == s).unwrap_or_else(|| {
                    self.texts.push(s.clone());
                    self.texts.len() - 1
                });
                format!("r{r} = VAL(&t{k});")
            }
            Inst::Desc(r, l) => {
                let d = self.list(*l);
                format!("r{r} = VAL(&d{d});")
            }
            Inst::Stack { r, list, room, size, header, varies } => {
                // Clang follows the address of an item back to the array, so it knows what a store can't change.
                let (d, bytes) = (self.list(*list), (room * size + 7) / 8 * 8);
                writeln!(self.code, "_Alignas(16) struct {{ Obj o; char b[{}]; }} s{r};", bytes + 16 * *varies as i64).unwrap();
                if !varies {
                    self.frames.insert(*r, *room);
                }
                let at = if *varies { format!("r{r} = VAL(&s{r}) | 16;") } else { format!("r{r} = VAL(&s{r});") };
                if *header { format!("{at} *OBJ(r{r}) = (Obj){{1, {room}, {room}, {{&d{d}}}}};") } else { at }
            }
            Inst::Copy(r, a) => format!("r{r} = r{a};"),
            Inst::Bin(op, r, x, y, loc) => {
                let over = |f: &str| {
                    let f = if f == "mul" { "mul".into() } else { format!("__builtin_{f}") };
                    format!("if (__builtin_expect({f}_overflow(r{x}, r{y}, &r{r}), 0)) rt_fail(ARITHMETIC, {loc});")
                };
                let plain = |s: &str| format!("r{r} = r{x} {s} r{y};");
                // Without this, C works with 32 bits if both sides have them.
                let wide = if b.is_single(*x) && b.is_single(*y) && !b.is_single(*r) { "(double)" } else { "" };
                let float = |s: &str| format!("r{r} = {wide}r{x} {s} r{y};");
                let check = format!("if (__builtin_expect(r{y} == 0 || (r{y} == -1 && r{x} == INT64_MIN), 0)) rt_fail(ARITHMETIC, {loc});");
                match op {
                    Bin::Add => over("add"),
                    Bin::Sub => over("sub"),
                    Bin::Mul => over("mul"),
                    Bin::Div => format!("{check} {}", plain("/")),
                    Bin::Rem => format!("{check} {}", plain("%")),
                    Bin::AddFast => plain("+"),
                    Bin::SubFast => plain("-"),
                    Bin::Distance => format!("r{r} = r{x} > r{y} ? (int64_t)((uint64_t)r{x} - (uint64_t)r{y}) : 0;"),
                    Bin::AddWrap => format!("r{r} = (int64_t)((uint64_t)r{x} + (uint64_t)r{y});"),
                    Bin::SubWrap => format!("r{r} = (int64_t)((uint64_t)r{x} - (uint64_t)r{y});"),
                    Bin::MulWrap => format!("r{r} = (int64_t)((uint64_t)r{x} * (uint64_t)r{y});"),
                    Bin::MulFast => plain("*"),
                    Bin::DivFast => plain("/"),
                    Bin::RemFast => plain("%"),
                    Bin::And => plain("&"),
                    Bin::Or => plain("|"),
                    Bin::Xor => plain("^"),
                    Bin::Left => format!("r{r} = (int64_t)((uint64_t)r{x} << r{y});"),
                    Bin::Right => plain(">>"),
                    Bin::Eq | Bin::FEq => plain("=="),
                    Bin::Ne | Bin::FNe => plain("!="),
                    Bin::Lt | Bin::FLt => plain("<"),
                    Bin::Le | Bin::FLe => plain("<="),
                    Bin::Gt | Bin::FGt => plain(">"),
                    Bin::Ge | Bin::FGe => plain(">="),
                    Bin::FAdd => float("+"),
                    Bin::FSub => float("-"),
                    Bin::FMul => float("*"),
                    Bin::FDiv => float("/"),
                    Bin::FMin | Bin::FMax => format!("r{r} = {};", extreme(*op, &format!("r{x}"), &format!("r{y}"))),
                }
            }
            Inst::Un(op, r, a) => match op {
                Un::Not => format!("r{r} = !r{a};"),
                Un::FNeg => format!("r{r} = -r{a};"),
                Un::FAbs => format!("r{r} = __builtin_fabs(r{a});"),
                Un::Sqrt if b.is_single(*r) => format!("r{r} = __builtin_sqrtf(r{a});"),
                Un::Sqrt => format!("r{r} = __builtin_sqrt(r{a});"),
                Un::Floor => format!("r{r} = __builtin_floor(r{a});"),
                Un::Ceil => format!("r{r} = __builtin_ceil(r{a});"),
                Un::ToFloat => format!("r{r} = (double)r{a};"),
                // C leaves both open for 0.
                Un::LowestBit => format!("r{r} = r{a} ? __builtin_ctzll(r{a}) : 64;"),
                Un::HighestBit => format!("r{r} = r{a} ? 63 - __builtin_clzll(r{a}) : -1;"),
                Un::CountBits => format!("r{r} = __builtin_popcountll(r{a});"),
                Un::ToSingle | Un::Round => format!("r{r} = (double)(float)r{a};"),
            },
            Inst::Load(r, at, s) if self.apart.contains(at) => format!("r{r} = *({} *)(r{at}_{} + r{at}_at);", cell_type(s.cell), s.from),
            Inst::KnownItem(r, l, i, n) if self.apart.contains(r) => format!("r{r} = BYTES(OBJ(r{l})) + r{i} * {n}; r{r}_at = r{i} * {n};"),
            Inst::Load(r, at, s) => format!("r{r} = *({} *){}(r{at} + {});", cell_type(s.cell), self.cast(*at), s.from),
            Inst::Store(at, s, r) => format!("*({} *){}(r{at} + {}) = r{r};", cell_type(s.cell), self.cast(*at), s.from),
            Inst::Len(r, a) => format!("r{r} = OBJ(r{a})->len;"),
            Inst::Row(r, data, i, len, n, loc) => format!(
                "if (__builtin_expect((uint64_t)r{i} >= (uint64_t)r{len}, 0)) rt_fail_index(r{i}, r{len}, {loc}); r{r} = VAL((const char *)(uintptr_t)r{data} + r{i} * {n});"
            ),
            Inst::KnownItem(r, l, i, n) if self.frames.contains_key(l) => format!("r{r} = {}(s{l}.b + r{i} * {n});", self.value(*r)),
            Inst::Item(r, l, i, n, loc) if self.frames.contains_key(l) => {
                let len = self.frames[l];
                format!("if (__builtin_expect((uint64_t)r{i} >= {len}, 0)) rt_fail_index(r{i}, {len}, {loc}); r{r} = {}(s{l}.b + r{i} * {n});", self.value(*r))
            }
            Inst::Item(r, l, i, n, loc) => format!(
                "if (__builtin_expect((uint64_t)r{i} >= (uint64_t)OBJ(r{l})->len, 0)) rt_fail_index(r{i}, OBJ(r{l})->len, {loc}); r{r} = {}(BYTES(OBJ(r{l})) + r{i} * {n});", self.value(*r)
            ),
            Inst::KnownItem(r, l, i, n) => format!("r{r} = {}(BYTES(OBJ(r{l})) + r{i} * {n});", self.value(*r)),
            Inst::Call(_, f, args, _) if self.memo.contains(f) => {
                let Inst::Call(outs, ..) = i else { unreachable!() };
                let sets: String = outs.iter().enumerate().map(|(i, r)| format!(" r{r} = x.v{i};")).collect();
                format!("{{ struct ret_iii x = m{f}({});{sets} }}", list(args))
            }
            Inst::Call(outs, f, args, _) => match &outs[..] {
                [] => format!("{}({});", self.name(*f), pass(args)),
                [r] => format!("r{r} = {}({});", self.name(*f), pass(args)),
                _ => {
                    let kinds: Vec<bool> = outs.iter().map(|&r| b.regs[r as usize]).collect();
                    let sets: String = outs.iter().enumerate().map(|(i, r)| format!(" r{r} = x.v{i};")).collect();
                    format!("{{ {} x = {}({});{sets} }}", ret_type(&kinds), self.name(*f), pass(args))
                }
            },
            Inst::Runtime(out, name, args, site) => {
                let mut set = out.map_or(String::new(), |r| format!("r{r} = "));
                if (self.part || self.hot) && *site != crate::ir::NO_CALL && crate::ir::TAKE_STEPS.contains(name) {
                    set.insert_str(0, &format!("run->place = {site}; "));
                }
                let quick = (self.part || self.hot) && ["retain", "release", "unique", "copy_words", "last", "push", "remove"].contains(name);
                let how = if quick { "quick" } else { "rt" };
                format!("{set}{how}_{name}({});", list(args))
            }
            Inst::Given(outs, f, ..) if self.live => {
                let r = outs[0];
                let field = if b.regs[r as usize] { "f" } else { "i" };
                // The first four words identify the initializer in the linked module.
                format!("r{r} = settings[{}].{field};", f + 4)
            }
            Inst::Given(outs, f, args, site) => {
                let part = |r: &R| if b.regs[*r as usize] { 'f' } else { 'i' };
                let n = args.len();
                let sets: String = args.iter().enumerate().map(|(k, r)| format!(" a[{k}].{} = r{r};", part(r))).collect();
                let gets: String = outs.iter().enumerate().map(|(k, r)| {
                    let round = if self.single && b.regs[*r as usize] { "(double)(float)" } else { "" };
                    format!(" r{r} = {round}a[{}].{};", n + k, part(r))
                }).collect();
                let loc = if *site == crate::ir::NO_CALL { self.line.clone() } else { site.to_string() };
                format!("{{ Slot a[{}];{sets} rt_given(run->given[{f}], VAL(a), VAL(a + {n}), {});{gets} }}", n + outs.len() + 1, loc)
            }
            Inst::Cores { f, args, from, to, outs, counts, alone, tree, parallel } => {
                let part = |r: &R| if b.regs[*r as usize] { 'f' } else { 'i' };
                let sets: String = args.iter().enumerate().map(|(k, r)| format!(" a[{k}].{} = r{r};", part(r))).collect();
                let n = args.len();
                let gets: String = outs.iter().enumerate().map(|(k, r)| format!(" r{r} = a[{}].{};", n + k, part(r))).collect();
                let counts = *counts as u8 | (*alone as u8) << 1 | (*tree as u8) << 2;
                let name = self.name(*f);
                let direct = parallel.map_or_else(String::new, |r| format!(" if (!r{r}) {name}(VAL(a), r{from}, r{to}); else"));
                format!("{{ Slot a[{}];{sets}{direct} rt_cores(VAL({name}), VAL(a), {n}, {}, r{from}, r{to}, {counts});{gets} }}", n + outs.len() + 1, outs.len())
            }
            Inst::If(..) => unreachable!("handled by block"),
            Inst::Wide { i, end, cell, ops } => {
                use crate::ir::Packed::*;
                let lanes = 16 / cell.size();
                let width = lanes * if ops.len() <= 12 { 4 } else { 1 };
                let kind = if *cell == Cell::Single { "float" } else { "double" };
                let splat = |v: String| vec![v; lanes as usize].join(", ");
                writeln!(self.code, "if (r{i} < r{end}) {{").unwrap();
                writeln!(self.code, "int64_t stop = r{end} - (int64_t)(((uint64_t)r{end} - (uint64_t)r{i}) % {width});").unwrap();
                writeln!(self.code, "for (; r{i} < stop; r{i} += {width}) for (int j = 0; j < {width}; j += {lanes}) {{").unwrap();
                writeln!(self.code, "typedef {kind} Vector __attribute__((vector_size(16)));").unwrap();
                for (k, op) in ops.iter().enumerate() {
                    let at = |r| format!("BYTES(OBJ(r{r})) + (r{i} + j) * {}", cell.size());
                    let line = match *op {
                        Load(r) => format!("Vector v{k}; __builtin_memcpy(&v{k}, {}, 16);", at(r)),
                        Store(r, v) => format!("__builtin_memcpy({}, &v{v}, 16);", at(r)),
                        Splat(r) => format!("Vector v{k} = {{{}}};", splat(format!("r{r}"))),
                        Number(n) => format!("Vector v{k} = {{{}}};", splat(format!("{n:e}"))),
                        Bin(op, a, b, _) => {
                            use crate::ir::Bin::*;
                            let sign = match op { FAdd => "+", FSub => "-", FMul => "*", FDiv => "/", _ => unreachable!() };
                            format!("Vector v{k} = v{a} {sign} v{b};")
                        }
                    };
                    writeln!(self.code, "{line}").unwrap();
                }
                "}\n}".into()
            }
            Inst::Rounds(..) if !self.part => return,
            Inst::Rounds(i, end) => {
                self.counted = true;
                format!("COUNT_ROUNDS(r{i}, r{end}, {})", self.line)
            }
            Inst::Until(r, i, end) => {
                self.until = true;
                let steps = self.steps();
                format!("r{r} = (r{end} > r{i} ? (uint64_t)r{end} - (uint64_t)r{i} : 0) >= (uint64_t){steps} ? r{i} + {steps} : r{end};")
            }
            Inst::Spent(first, i, limit, _) => {
                let steps = self.steps();
                let over = if *limit { format!(" if (__builtin_expect({steps} < 0, 0)) {{ run->steps = -1; rt_out_of_steps({}); }}", self.line) } else { String::new() };
                format!("{steps} -= r{i} - r{first} + 1;{over}")
            }
            Inst::Borrow(r) => {
                (self.left, self.borrowed) = (Some(*r), true);
                format!("r{r} = run->steps;")
            }
            Inst::Settle(r) => format!("run->steps = r{r};"),
            Inst::Loop(code, _) => {
                let until = std::mem::take(&mut self.until);
                let own = std::mem::take(&mut self.borrowed);
                let counted = std::mem::take(&mut self.counted);
                let fields = if counted { apart(code, b, &self.places) } else { vec![] };
                self.code.push_str("{\n");
                for (r, list, from) in &fields {
                    writeln!(self.code, "char *r{r}_{from} = BYTES(OBJ(r{list})) + {from}; APART(r{r}_{from})").unwrap();
                }
                let mut items: Vec<R> = fields.iter().map(|f| f.0).collect();
                items.dedup();
                items.iter().for_each(|r| writeln!(self.code, "int64_t r{r}_at = 0;").unwrap());
                let outer = std::mem::replace(&mut self.apart, items);
                // Two records share the pointer advance and loop test. Keep
                // the hint off number vectors, large bodies and nested loops.
                if self.worker && code.iter().any(|i| matches!(i, Inst::KnownItem(_, _, _, size) if *size > 8)) {
                    let (mut stores, mut small) = (false, opt::size(code) <= 48);
                    opt::each(code, &mut |i| match i {
                        Inst::Store(..) => stores = true,
                        Inst::Loop(..) | Inst::Call(..) | Inst::Runtime(..) => small = false,
                        _ => {}
                    });
                    if stores && small {
                        self.code.push_str("#pragma clang loop unroll_count(2)\n");
                    }
                }
                // Copies of a loop for each round of the one around it take clang several times as long with every round, up to days.
                let mut nested = false;
                opt::each(code, &mut |i| nested |= matches!(i, Inst::Loop(..)));
                if nested && self.some_rounds(code) {
                    self.code.push_str("#pragma clang loop unroll(disable)\n");
                }
                self.code.push_str("for (;;) {\n");
                if self.part && !counted && !until {
                    match self.left {
                        Some(r) => writeln!(self.code, "if (__builtin_expect(--r{r} < 0, 0)) {{ run->steps = -1; rt_out_of_steps({}); }}", self.line).unwrap(),
                        None => writeln!(self.code, "COUNT_STEP({})", self.line).unwrap(),
                    }
                }
                self.block(code, b, true);
                self.apart = outer;
                if own { self.left = None; }
                "}\n}".into()
            }
            Inst::Break => "break;".into(),
            Inst::Continue => "continue;".into(),
            Inst::Return(v) => match &v[..] {
                [] => "return;".into(),
                [r] => format!("return r{r};"),
                _ => format!("return ({}){{{}}};", ret_type(&b.returns), list(v)),
            },
        };
        self.code.push_str(&line);
        self.code.push('\n');
    }
}

/// A function `m` for the function `f`, which only calls it for new arguments, and a function
/// `drop` that forgets what the page doesn't have any more.
fn remember(p: &Program, i: usize, b: &Body, live: bool) -> String {
    let local = if live { "" } else { "static " };
    let slots: Vec<Slot> = p.signatures[i].params.iter().flat_map(|q| p.types.slots(q.1)).collect();
    let each = |f: &dyn Fn(usize, Slot) -> String| slots.iter().enumerate().map(|(k, &s)| f(k, s)).collect::<String>();
    let fields = each(&|k, s| format!("{} a{k}; ", c_type(s == Slot::Float)));
    let params: Vec<String> = slots.iter().enumerate().map(|(k, &s)| format!("{} a{k}", c_type(s == Slot::Float))).collect();
    let args: Vec<String> = (0..slots.len()).map(|k| format!("a{k}")).collect();
    let same = each(&|k, s| match s {
        Slot::Int | Slot::Byte => format!(" && e->a{k} == a{k}"),
        Slot::Float => format!(" && from_float(e->a{k}) == from_float(a{k})"),
        Slot::Text => format!(" && rt_text_eq(e->a{k}, a{k})"),
        Slot::List(_) => format!(" && rt_list_same(e->a{k}, a{k})"),
    });
    let keep = each(&|k, s| format!(" to->a{k} = a{k};{}", if s.is_ref() { format!(" rt_retain(a{k});") } else { String::new() }));
    let release = each(&|k, s| if s.is_ref() { format!(" rt_release(e->a{k});") } else { String::new() });
    let (ret, params, args) = (ret_type(&b.returns), params.join(", "), args.join(", "));
    format!(
        "typedef struct {{ {fields}{ret} r; }} K{i};
static Memo k{i};
{local}__attribute__((noinline)) {ret} m{i}({params}) {{
    K{i} *old = (K{i} *)k{i}.old.at;
    int64_t n = k{i}.old.used / sizeof(K{i});
    for (int t = 0;; t++) {{
        int64_t i = memo_place(&k{i}, t, n);
        if (i < 0) break;
        K{i} *e = old + i;
        if (i < n && e->r.v0{same}) {{
            K{i} *to = pile_more(&k{i}.new, sizeof(K{i}));
            *to = *e, e->r.v0 = 0;
            k{i}.next = k{i}.lost = i + 1;
            rt_retain(to->r.v0), rt_retain(to->r.v2);
            return to->r;
        }}
    }}
    k{i}.next++;
    {ret} r = f{i}({args});
    K{i} *to = pile_more(&k{i}.new, sizeof(K{i}));
   {keep} to->r = r;
    rt_retain(r.v0), rt_retain(r.v2);
    return r;
}}
static void drop{i}(void) {{
    // Without a call, what the component is in didn't change either.
    if (!k{i}.new.used) return;
    K{i} *e = (K{i} *)k{i}.old.at, *end = e + k{i}.old.used / sizeof(K{i});
    for (; e < end; e++) if (e->r.v0) {{{release} rt_release(e->r.v0), rt_release(e->r.v2); }}
    Pile p = k{i}.old;
    k{i}.old = k{i}.new, k{i}.new = p, k{i}.new.used = 0;
    k{i}.next = k{i}.lost = 0, k{i}.looks = 2 * (k{i}.old.used / sizeof(K{i})) + 100;
}}
"
    )
}

/// Makes sure that the runtime knows how a page's parts are stored.
fn check_layouts(p: &Program) {
    let at = |t: Ty| {
        let Ty::List(l) = p.types.list_of(t) else { unreachable!() };
        let l = p.layout(l);
        (l.size, l.cells.iter().map(|c| c.0).collect::<Vec<_>>())
    };
    let find = |n: &str| p.by_name[&p.names.find_builtin(n).or_else(|| p.names.find(n)).unwrap()];
    let (Global::Struct(html), Global::Enum(part)) = (find("Html"), find("HtmlPart")) else { unreachable!() };
    assert_eq!(at(Ty::Struct(html)), (24, vec![0, 8, 16]));
    assert_eq!(at(Ty::Enum(part)), (40, vec![32, 0, 8, 16, 24]));
}

/// The C type of a slot in a list.
fn cell_type(cell: Cell) -> &'static str {
    match cell {
        Cell::Int => "int64_t",
        Cell::Float => "double",
        Cell::Single => "float",
        Cell::Byte => "uint8_t",
    }
}

/// A save borrows the state. A restore owns a fresh value until every byte
/// has checked out, so an error can release it and leave the program alone.
fn web_state(s: &mut String, slots: &[Slot], info: &[u8], desc: &str, page: bool) {
    let data = info.iter().map(u8::to_string).collect::<Vec<_>>().join(",");
    writeln!(s, "static const uint8_t schema[] = {{{data}}};\nstatic const Desc *columns[] = {{{desc}NULL}};").unwrap();
    writeln!(s, "static int64_t state[{}];", slots.len().max(1)).unwrap();
    s.push_str(r#"
#define EXPORT(name) __attribute__((export_name(#name)))
EXPORT(state_info) const void *state_info(void) { return schema; }
EXPORT(state_size) int state_size(void) { return sizeof schema; }
EXPORT(state_text) Obj *state_text(int n) { return text_new(n); }
EXPORT(state_list) Obj *state_list(int i, int n) {
    const Desc *d = columns[i];
    Obj *o = OBJ(rt_list(VAL(d), n));
    if (n) memset(BYTES(o), 0, n * d->size);
    for (int k = 0; k < d->slots; k++) if (IS_REF(d->kinds[k].kind))
        for (int j = 0; j < n; j++) REF(ITEM(o, d, j), d->kinds[k]) = VAL(&rt_empty);
    return o;
}
EXPORT(state_begin) int64_t *state_begin(int fresh) {
"#);
    for (i, slot) in slots.iter().enumerate() {
        let empty = if slot.is_ref() { "VAL(&rt_empty)" } else { "0" };
        let get = if *slot == Slot::Float { format!("from_float(s{i})") } else { format!("s{i}") };
        writeln!(s, "    state[{i}] = fresh ? {empty} : {get};").unwrap();
    }
    s.push_str("    return state;\n}\nEXPORT(state_end) void state_end(int commit) {\n");
    for (i, slot) in slots.iter().enumerate() {
        if slot.is_ref() {
            writeln!(s, "    rt_release(commit ? s{i} : state[{i}]);").unwrap();
        }
        let get = if *slot == Slot::Float { format!("as_float(state[{i}])") } else { format!("state[{i}]") };
        writeln!(s, "    if (commit) s{i} = {get};").unwrap();
    }
    if page { s.push_str("    if (commit) show();\n"); }
    s.push_str("}\n");
}
