//! Compiles functions straight into memory with Cranelift, so there is no linking step.
use crate::check::{Cell, Program, Slot};
use crate::ir::{self, kind, Body, Calls, Inst, Locs, Lower, Site, NO_CALL, R};
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{
    types::{F32, F32X4, F64, F64X2, I32, I64},
    AbiParam, Block, FuncRef, InstBuilder, InstructionData, MemFlagsData, Opcode, SourceLoc, StackSlotData, StackSlotKind, TrapCode, Type, Value,
};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{FuncId, Linkage, Module, ModuleReloc};
use crate::cgen::choices::{self, Facts};
use crate::opt;
pub(crate) use crate::script::Call;
use crate::script::{Report, Run};
use std::collections::HashMap;
use std::ffi::{c_char, c_void, CStr};
use std::rc::Rc;
use std::sync::{mpsc::Sender, Mutex};

#[path = "pairs.rs"]
mod pairs;
#[cfg(all(live, target_os = "linux"))]
#[path = "hot.rs"]
mod hot;

#[path = "profile.rs"]
pub(crate) mod profile;
use profile::Profile;
#[path = "wide.rs"]
mod wide;
#[path = "conditions.rs"]
mod conditions;
#[path = "late.rs"]
mod late;

pub type Entry = extern "C" fn() -> i64;

extern "C" {
    fn jit_init(argc: i32, argv: *const *const c_char, timers: i32);
    fn jit_run(f: Entry, fakes: *const i64, timeout_ms: i64, memory: i64, out: *mut Report, lines: *const c_void,
        record: unsafe extern "C" fn(*const c_void, &mut Trace, usize) -> i32, trace: &mut Trace) -> i32;
    /// What compiled code uses of the heap that `jit_run` has.
    fn jit_first() -> *mut Run;
    fn jit_symbol(i: i64, address: *mut *const u8) -> *const c_char;
}

// A part may be the first code in a host, or run inside the command.
// Install the signal handlers exactly once, before either can trap.
static START: std::sync::Once = std::sync::Once::new();

/// `args` are what the program sees as its arguments.
pub fn init(args: &[String]) {
    crate::script::shared();
    let list: Vec<*const c_char> = args
        .iter()
        .map(|a| std::ffi::CString::new(a.as_str()).unwrap().into_raw() as *const c_char)
        .collect();
    START.call_once(|| unsafe { jit_init(list.len() as i32, Vec::leak(list).as_ptr(), 1) });
}

/// Embedded calls count steps and never arm the command's wall-clock timer.
pub fn init_script() {
    crate::script::shared();
    START.call_once(|| unsafe { jit_init(0, std::ptr::null(), 0) });
}

pub enum Outcome {
    /// What the function returned, and how many values were never freed.
    Done(i64, i64),
    /// Why it stopped, and where: a file and a line.
    Failed(String, Option<(usize, u32)>),
}

/// The runtime's `Obj` and `Desc`.
#[repr(C)]
struct Literal {
    count: i64,
    len: i64,
    cap: i64,
    desc: *const c_void,
}
#[repr(C)]
struct DescData {
    slots: i64,
    refs: i64,
    size: i64,
    kinds: *const Kind,
    floats: i64,
}
/// The runtime's `SlotKind`: what it is, how far into the item, and a list's description.
type Kind = [i64; 3];

/// Show the first and last six calls. Keep six extra at the start so a page
/// operation can give its place to its caller before we shorten the trace.
/// A trace on a worker may have more calls added on the main thread.
#[derive(Clone, Copy, Default)]
#[repr(C)]
struct Trace {
    count: u32,
    sites: [u32; 18],
}

impl Trace {
    fn push(&mut self, site: u32) {
        let i = self.count as usize;
        if i >= 18 {
            self.sites.copy_within(13..18, 12);
        }
        self.sites[i.min(17)] = site;
        self.count = self.count.saturating_add(1);
    }

    fn append(&mut self, other: &Trace) {
        for (i, &site) in other.sites.iter().take(other.count as usize).enumerate() {
            if i == 12 {
                self.count = self.count.saturating_add(other.count.saturating_sub(18));
            }
            self.push(site);
        }
    }
}

impl Calls {
    /// The calls that a location was copied through, and the one that it is. The outermost comes first.
    /// The optimizer makes sure that the call around a copy is never a copy. Each step goes to an earlier location, or it would never end.
    fn around(&self, mut id: u32) -> impl Iterator<Item = u32> + '_ {
        std::iter::from_fn(move || loop {
            // There is no such place as NO_CALL. A panic in here would end the process.
            let at = match *self.sites.get(id as usize)? {
                Site::Inside(inner, call) if inner < id => {
                    id = inner;
                    call
                }
                _ => std::mem::replace(&mut id, NO_CALL),
            };
            if matches!(self.sites.get(at as usize), Some(Site::Call(_))) {
                return Some(at);
            }
        })
    }
    fn trace(&self, id: u32) -> Trace {
        let count = self.around(id).count();
        let mut t = Trace { count: count as u32, ..Trace::default() };
        for (k, at) in self.around(id).enumerate() {
            let k = count - 1 - k;
            if k < 12 || k + 6 >= count {
                t.sites[if k < 12 { k } else { k + 18 - count.max(18) }] = at;
            }
        }
        t
    }
}

#[test]
fn any_numbers_give_a_trace() {
    // Simple random numbers, also ones that no compiler makes: places after the own one, and no places at all.
    let mut r = 1u64;
    let mut below = |n: u32| {
        r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (r >> 33) as u32 % n
    };
    for _ in 0..200 {
        let any = |k: u32| if k < 50 { k } else { NO_CALL - (k - 50) };
        let sites = (0..40).map(|_| match below(4) {
            0 => Site::Line,
            1 => Site::Call(any(below(60))),
            _ => Site::Inside(any(below(60)), any(below(60))),
        }).collect();
        let calls = Calls { sites, ..Calls::default() };
        let mut all = Trace::default();
        for id in (0..60).map(any) {
            let one = calls.trace(id);
            assert!(one.count <= 40);
            all.append(&one);
        }
        assert!(all.sites.iter().take(all.count as usize).all(|&s| matches!(calls.sites[s as usize], Site::Call(_))));
        all.count = u32::MAX;
        all.append(&all.clone());
        assert_eq!(all.count, u32::MAX);
    }
    // Keep twelve at the start and six at the end of a long way.
    let sites = (0..40).map(|k| if k < 20 { Site::Call(0) } else { Site::Inside(k - 1, k - 20) }).collect();
    let calls = Calls { sites, ..Calls::default() };
    let t = calls.trace(39);
    assert_eq!((t.count, t.sites), (21, [19, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 14, 15, 16, 17, 18, 19]));
}

// Called before the runtime jumps out of generated code. No allocation, locks
// or formatting here, as an arithmetic trap can be handled on another stack.
// Returns whether the address is in generated code.
unsafe extern "C" fn record(code: *const c_void, trace: &mut Trace, pc: usize) -> i32 {
    let code = &*code.cast::<Code>();
    let (Some(calls), Some(id)) = (&code.locs.1, code.source(pc)) else { return 0 };
    trace.append(&calls.trace(id));
    1
}

pub struct Code {
    module: JITModule,
    #[cfg(all(live, target_os = "linux"))]
    _hot: Vec<Option<hot::Binding>>,
    funcs: HashMap<usize, FuncId>,
    tests: Vec<FuncId>,
    calls: Vec<FuncId>,
    /// Where the instructions between two addresses came from. In order, and nothing changes it.
    spans: Vec<(usize, usize, u32)>,
    names: HashMap<usize, String>,
    locs: Locs,
    page_start: usize,
    /// Locations in reusable script functions, ordered by their stable number.
    rows: Vec<(u32, usize, u32)>,
    /// Which thread the code is for, if it has a profile.
    place: Option<i64>,
    // The code refers to these by address.
    _texts: Vec<Box<[u64]>>,
    _kinds: Vec<Box<[Kind]>>,
    descs: HashMap<u32, Box<DescData>>,
}

/// Literals and list descriptions, which have to stay where they are.
#[derive(Default)]
struct Data {
    texts: HashMap<Rc<str>, Box<[u64]>>,
    frozen: Vec<Box<[u64]>>,
    descs: HashMap<u32, Box<DescData>>,
    kinds: Vec<Box<[Kind]>>,
}

impl Data {
    fn text(&mut self, s: &Rc<str>) -> i64 {
        let b = self.texts.entry(s.clone()).or_insert_with(|| {
            let mut b = vec![0u64; 4 + s.len().div_ceil(8)].into_boxed_slice();
            unsafe {
                let len = s.len() as i64;
                let head = Literal { count: -(1 << 62), len, cap: len, desc: std::ptr::null() };
                (b.as_mut_ptr() as *mut Literal).write(head);
                std::ptr::copy_nonoverlapping(s.as_ptr(), b.as_mut_ptr().add(4) as *mut u8, s.len());
            }
            b
        });
        b.as_ptr() as i64
    }
    fn desc(&mut self, p: &Program, list: u32) -> i64 {
        if let Some(d) = self.descs.get(&list) {
            return &**d as *const DescData as i64;
        }
        let slots = p.types.slots(p.types.item(list));
        let layout = p.layout(list);
        let refs = slots.iter().filter(|s| s.is_ref()).count() as i64;
        let d = Box::new(DescData { slots: slots.len() as i64, refs, size: layout.size as i64, kinds: std::ptr::null(), floats: p.floats(list) as i64 });
        let at = &*d as *const DescData as i64;
        // This comes first, since a list can hold structs that hold the same kind of list.
        self.descs.insert(list, d);
        let kinds: Box<[Kind]> = slots
            .iter()
            .zip(&layout.cells)
            .map(|(&s, &(at, cell))| [kind(s, cell), at as i64, if let Slot::List(l) = s { self.desc(p, l) } else { 0 }])
            .collect();
        self.descs.get_mut(&list).unwrap().kinds = kinds.as_ptr();
        self.kinds.push(kinds);
        at
    }
}

impl Code {
    #[cfg(all(live, test, target_os = "linux"))]
    pub(crate) fn promoted(&self) -> Option<usize> {
        self._hot.iter().flatten().find_map(|binding| binding.unit.address())
    }

    fn entry(&self, id: FuncId) -> Entry {
        unsafe { std::mem::transmute(self.module.get_finalized_function(id)) }
    }
    pub fn func(&self, i: usize) -> Entry {
        self.entry(self.funcs[&i])
    }
    /// The `i`th of the tests that were given to `compile`.
    pub fn test(&self, i: usize) -> Entry {
        self.entry(self.tests[i])
    }
    /// How to call the `i`th of the functions given to `compile` from outside.
    pub(crate) fn call(&self, i: usize) -> Call {
        unsafe { std::mem::transmute(self.module.get_finalized_function(self.calls[i])) }
    }
    /// The address of a list type's description.
    pub fn desc(&self, list: u32) -> i64 {
        &*self.descs[&list] as *const DescData as i64
    }
    /// The functions must not be used after this.
    pub fn free(self) {
        unsafe { self.module.free_memory() }
    }
    pub fn run(&self, f: Entry, fakes: &[(u8, i64)], timeout_ms: i64, memory: i64) -> Outcome {
        self.run_with_files(f, fakes, timeout_ms, memory, &[])
    }
    pub fn run_with_files(&self, f: Entry, fakes: &[(u8, i64)], timeout_ms: i64, memory: i64, files: &[String]) -> Outcome {
        let mut state = [0i64; 16];
        for &(e, start) in fakes {
            state[2 * e as usize] = 1;
            state[2 * e as usize + 1] = start;
        }
        // On another one, the time in the runtime would count for the wrong calls.
        assert!(self.place.is_none_or(|p| p == profile::call_place()), "code with a profile runs on the thread that compiled it");
        let mut r = Report::empty();
        let mut trace = Trace::default();
        // Until the texts in the report are read, since they belong to that heap.
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let code = unsafe { jit_run(f, state.as_ptr(), timeout_ms, memory, &mut r, (&raw const *self).cast(), record, &mut trace) };
        if code == 0 {
            return Outcome::Done(r.value, r.leaked);
        }
        let mut why = r.why();
        // For a failed page operation, show the first call in the user's code.
        let found = self.place(&r);
        let mut at = found.filter(|&(file, _)| file < self.page_start);
        if let Some(calls) = &self.locs.1 {
            let mut sites = &trace.sites[..(trace.count as usize).min(trace.sites.len())];
            let mut count = trace.count as usize;
            if found.is_some() && at.is_none() {
                for &site in sites.iter().take(12) {
                    let place = self.locs.0[site as usize];
                    sites = &sites[1..];
                    count -= 1;
                    if place.0 < self.page_start {
                        at = Some(place);
                        break;
                    }
                }
            }
            // A long chain inside the library may already have used up
            // more than six slots. Still mark any gap before the last six.
            let more = count - sites.len().min(12);
            let last = if more > 0 { sites.len() - 6 } else { sites.len() };
            for (k, &site) in sites.iter().enumerate() {
                if more > 0 && (6..last).contains(&k) { continue }
                if k == last {
                    why += &format!("\n  ... {more} call{} omitted ...", if more == 1 { "" } else { "s" });
                }
                let (file, line) = self.locs.0[site as usize];
                let Some(path) = files.get(file) else { continue };
                let Site::Call(f) = calls.sites[site as usize] else { unreachable!() };
                let name = &self.names[&(f as usize)];
                why += &format!("\n  in {name}, called from {path}");
                if file < self.page_start {
                    why += &format!(":{line}");
                }
            }
        }
        Outcome::Failed(why, at)
    }
    fn source(&self, pc: usize) -> Option<u32> {
        let i = self.spans.partition_point(|s| s.1 <= pc);
        self.spans.get(i).filter(|s| s.0 <= pc).map(|s| s.2)
    }
    /// The file and line where a call failed.
    pub(crate) fn place(&self, r: &Report) -> Option<(usize, u32)> {
        let loc = if r.trap != 0 { self.source(r.trap as usize)? as i64 } else { r.loc };
        self.locs.0.get(loc as usize).copied().or_else(|| {
            let id = u32::try_from(loc).ok()?;
            let k = self.rows.binary_search_by_key(&id, |row| row.0).ok()?;
            Some((self.rows[k].1, self.rows[k].2))
        })
    }
}

fn param(float: bool) -> AbiParam {
    AbiParam::new(if float { F64 } else { I64 })
}
/// How a function takes and returns a slot. With 32 bits every number is rounded before it is passed on.
fn slot_type(p: &Program, float: bool) -> Type {
    if !float { I64 } else if p.single { F32 } else { F64 }
}
/// Changes the size of a Float to that of `to`.
fn resize(b: &mut FunctionBuilder, v: Value, to: Type) -> Value {
    match (b.func.dfg.value_type(v), to) {
        (F64, F32) => b.ins().fdemote(F32, v),
        (F32, F64) => b.ins().fpromote(F64, v),
        _ => v,
    }
}

/// What a program that runs the code from inside itself needs.
pub struct Embed {
    pub(crate) kernel: Option<crate::kernel::Kernel>,
    /// The heap that the code uses. It has to stay as long as the code.
    pub(crate) run: *mut Run,
    /// Functions of that program that take the place of some of these, by address.
    pub given: HashMap<usize, i64>,
}

#[cfg(test)]
thread_local! {
    static EXPANDED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static SAVED_INDEX: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static CONTEXTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(live)]
#[test]
fn arithmetic_failure_in_a_part() {
    let mut project = crate::project::Project::open("", false);
    project.add("rules", "function rule(n: int): int { return 10 % n }");
    let script = crate::Script::part(&project, "rule").unwrap();
    assert!(script.call("rule", [0.into()]).is_err());
    assert_eq!(script.call("rule", [3.into()]).unwrap().int(), 1);
}

/// The command has one heap and one place to go back to after a failure, so a second run has to wait.
#[cfg(live)]
#[test]
fn runs_of_the_command_wait_for_each_other() {
    std::thread::scope(|scope| for k in 0..4 {
        scope.spawn(move || {
            let mut project = crate::project::Project::open("", false);
            project.add("main", &format!("function main(): int {{ let xs = [{k}]\nfor (let i = 0; i < 50; i++) xs.push(i)\nreturn xs[{}] }}", if k % 2 == 0 { 50 } else { 51 }));
            project.checked(|p| {
                let main = crate::project::entry(p, "main").unwrap();
                let code = compile(p, &[main], &[], true, None);
                for _ in 0..2000 {
                    match code.run(code.func(main), &[], 0, 0) {
                        Outcome::Done(v, 0) => assert!(k % 2 == 0 && v == 49),
                        Outcome::Failed(why, _) => assert!(k % 2 == 1 && why.contains("no item 51"), "{why}"),
                        _ => panic!("something is left"),
                    }
                }
                code.free();
            }).unwrap();
        });
    });
}

#[cfg(all(live, target_os = "linux"))]
#[test]
fn hot_calls_inside_main_keep_their_failure_trace() {
    use std::time::{Duration, Instant};
    init_script();
    let mut project = crate::project::Project::open("", false);
    // Large enough to stay a separate call. Each run invokes it nine times.
    let mix = "x = (x * 31 + i) % 10007\n".repeat(24);
    let source = format!("function work(n: int): int {{
        let x = 42
        for (let i = 0; i < 10; i++) {{ {mix} }}
        return x % n
    }}
    function main(): int {{
        let answer = 0
        for (let k = 8; k >= 0; k--) answer += work(k)
        return answer
    }}");
    project.add("main", &source);
    project.checked(|p| {
        let main = crate::project::entry(p, "main").unwrap();
        let work = crate::project::entry(p, "work").unwrap();
        let (code, _) = profile::compile(p, &[work, main], &[], true);
        let fail = || match code.run_with_files(code.func(main), &[], 0, 0, &project.file_names()) {
            Outcome::Failed(message, Some(site)) => (message, site),
            _ => panic!("the last call should fail"),
        };
        let before = fail();
        assert!(before.0.contains("in work, called from"), "{before:?}");
        let deadline = Instant::now() + Duration::from_secs(5);
        while code.promoted().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(code.promoted().is_some());
        assert_eq!(fail(), before);
        code.free();
    }).unwrap();
}

#[cfg(live)]
#[test]
fn contexts_are_reused_for_call_wrappers_too() {
    let mut project = crate::project::Project::open("", false);
    let code: String = (0..40).map(|i| format!("function rule{i}(): int {{ return {i} }}\n")).collect();
    project.add("rules", &code);
    CONTEXTS.set(0);
    let script = crate::Script::part(&project, "rule").unwrap();
    assert_eq!(script.call("rule39", []).unwrap().int(), 39);
    // At most five helpers, five waiting jobs, and the one being lowered.
    assert!(CONTEXTS.get() <= 11);
}

/// The program around the compiler can give its threads small stacks, and those that compile still need enough.
#[test]
fn helpers_have_their_own_stack_size() {
    const INNER: &str = "HELPER_STACK_TEST";
    if std::env::var_os(INNER).is_none() {
        // The default is read once in a program, so this needs a new one. Its test is on the main thread.
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "jit::helpers_have_their_own_stack_size", "--test-threads=1"])
            .env(INNER, "1").env("RUST_MIN_STACK", "65536").output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && said.contains("1 passed"), "{}\n{said}{}", out.status, String::from_utf8_lossy(&out.stderr));
        return;
    }
    crate::project::roomy(|| {
        let mut project = crate::project::Project::open("", false);
        let code: String = (0..200).map(|i| format!("function rule{i}(n: int): int {{ return (n + {i}) * 3 - (n & 7) }}\n")).collect();
        project.add("rules", &code);
        let script = crate::Script::part(&project, "rule").unwrap();
        assert_eq!(script.call("rule199", [1.into()]).unwrap().int(), 599);
    });
}

/// The stack of each thread that helps to compile. Cranelift's `simplify` calls itself up to five times, however
/// deep the code is. That takes 0.3 MiB in a normal build, but with address checks and no optimizer one
/// of its frames is 0.5 MiB, and all of them don't fit into the 2 MiB that a thread gets by default.
const HELPER_STACK: usize = 8 << 20;

/// `embed` adds what is needed to call each function from outside.
pub fn compile(p: &Program, funcs: &[usize], tests: &[usize], optimize: bool, embed: Option<Embed>) -> Code {
    compile_inner(p, funcs, tests, optimize, embed, None, false)
}

pub(crate) fn script(p: &Program, funcs: &[usize], embed: Embed, hot: bool) -> Code {
    compile_inner(p, funcs, &[], true, Some(embed), None, hot)
}

fn compile_inner(p: &Program, funcs: &[usize], tests: &[usize], optimize: bool, embed: Option<Embed>, mut profile: Option<&mut Profile>, _hot: bool) -> Code {
    let callable = embed.is_some();
    let mut embed = embed;
    let kernel = embed.as_mut().and_then(|e| e.kernel.take());
    let (run, given) = embed.map_or_else(|| (unsafe { jit_first() }, HashMap::new()), |e| (e.run, e.given));
    let mut flags = settings::builder();
    let mut set = |k, v| flags.set(k, v).unwrap();
    set("opt_level", if optimize { "speed" } else { "none" });
    set("enable_verifier", if cfg!(debug_assertions) { "true" } else { "false" });
    set("is_pic", "false");
    set("use_colocated_libcalls", "false");
    if !callable && cfg!(target_arch = "aarch64") {
        set("preserve_frame_pointers", "true");
    }
    set("enable_probestack", "true");
    set("probestack_strategy", "inline");
    set("enable_multi_ret_implicit_sret", "true");
    // Where each block starts.
    set("machine_code_cfg_info", if profile.is_some() { "true" } else { "false" });
    let isa = cranelift_native::builder().unwrap().finish(settings::Flags::new(flags)).unwrap();
    let mut jit = JITBuilder::with_isa(isa.clone(), cranelift_module::default_libcall_names());
    for i in 0.. {
        let mut address = std::ptr::null();
        let name = unsafe { jit_symbol(i, &mut address) };
        if name.is_null() {
            break;
        }
        jit.symbol(unsafe { CStr::from_ptr(name) }.to_str().unwrap(), address);
    }
    let mut module = JITModule::new(jit);
    let config = module.target_config();
    let sig = |m: &JITModule, params: &[bool], returns: &[bool]| {
        let mut s = m.make_signature();
        s.params = params.iter().map(|&f| param(f)).collect();
        s.returns = returns.iter().map(|&f| param(f)).collect();
        s
    };

    let mut ids = Ids { funcs: HashMap::new(), runtime: HashMap::new() };
    let mut runtime = ir::runtime_functions();
    runtime.push(("fail_index", vec![false; 3], None));
    runtime.push(("out_of_steps", vec![false], None));
    runtime.push(("out_of_stack", vec![false], None));
    runtime.push(("given", vec![false; 4], None));
    runtime.push(("cores", vec![false; 7], None));
    if profile.is_some() { runtime.push(("call_place", vec![], Some(false))); }
    for (name, params, ret) in runtime {
        let s = sig(&module, &params, ret.as_slice());
        let id = module.declare_function(&format!("rt_{name}"), Linkage::Import, &s).unwrap();
        ids.runtime.insert(name, id);
    }
    let profiling = profile.is_some();
    let mut locs = Locs::default();
    if !callable {
        locs.1 = Some(Calls { profiling, ..Calls::default() });
    }
    let host = (!given.is_empty()).then_some(&given);
    // Number locations by function, as in a native build. Adding a rule
    // earlier in the file then leaves both code and embedded checks alone.
    let promote = cfg!(all(live, target_os = "linux")) && _hot && std::env::var_os("SKIP_HOT").is_none();
    // Cranelift reserves the high bit for relative locations.
    let mut blocks = (promote && callable).then(|| crate::cgen::Blocks::<31>::after(funcs.len()));
    let mut seen = HashMap::new();
    let bodies: Vec<Body> = funcs.iter().map(|&i| {
        if let Some(pr) = &mut profile { pr.function(p, &mut locs, i); }
        if let Some(blocks) = &mut blocks {
            let name = p.funcs[i].1.name;
            let n = seen.entry(name).and_modify(|n| *n += 1).or_insert(0);
            let key = blake3::hash(format!("{} {n}", p.names.get(name)).as_bytes());
            blocks.lower(p, i, u64::from_le_bytes(key.as_bytes()[..8].try_into().unwrap()), host)
        } else {
            Lower::with_host(p, &mut locs, i, host)
        }
    }).collect();
    let mut test_bodies: Vec<Body> = tests.iter().map(|&i| {
        if let Some(pr) = &mut profile { pr.test(p, &mut locs, i); }
        Lower::test(p, &mut locs, i)
    }).collect();
    if let Some(pr) = &mut profile { pr.calls(&locs, &bodies, &test_bodies); }
    // Show a named argument where the parameter is called. Leave out only
    // the call that forwards to it, before the optimizer copies any code.
    if let Some(calls) = &mut locs.1 {
        for (&i, body) in funcs.iter().zip(&bodies) {
            let Some(&name) = calls.wrappers.get(&i) else { continue };
            for inst in &body.code {
                if let Inst::Call(_, f, _, site) = inst {
                    if p.funcs[*f].1.name == name {
                        calls.sites[*site as usize] = Site::Line;
                        break;
                    }
                }
            }
        }
    }
    let called = funcs;
    let rows = kernel.is_some();
    let (bodies, kept) = if let Some(kernel) = kernel {
        locs = kernel.locs;
        (kernel.bodies, kernel.funcs)
    } else {
        opt::with_memo(p, &mut locs, funcs, bodies, &mut test_bodies, |_| tests.is_empty(), !callable, None, |_, _| false)
    };
    if let Some(pr) = &mut profile { pr.first_call = locs.0.len() as u32; }
    let funcs = &kept[..];
    debug_assert!(!profiling || bodies.iter().chain(&test_bodies).all(|b| b.origins.is_empty() || b.origins.len() == b.regs.len()));
    let helped = profile.as_mut().map_or_else(Default::default, |pr| pr.on_helpers(funcs, &bodies, &test_bodies));
    // Only code that runs inside another program counts its steps. Windows can't stop a loop
    // from outside, so there the others look whether their time is up.
    let watch = if callable { Watch::Count } else if cfg!(windows) { Watch::Look } else { Watch::Nothing };
    let mut lines = vec![None; funcs.len() + tests.len()];
    if callable {
        for (k, &i) in funcs.iter().enumerate() {
            locs.0.push((p.funcs[i].0, p.funcs[i].1.line));
            lines[k] = Some(locs.0.len() as i64 - 1);
        }
    }
    let signature = |m: &JITModule, b: &Body| {
        let mut s = m.make_signature();
        s.params = b.regs[..b.params].iter().map(|&f| AbiParam::new(slot_type(p, f))).collect();
        s.returns = b.returns.iter().map(|&f| AbiParam::new(slot_type(p, f))).collect();
        s
    };
    for (&i, b) in funcs.iter().zip(&bodies) {
        let s = if rows && i == funcs[0] { sig(&module, &[false; 3], &[]) } else { signature(&module, b) };
        ids.funcs.insert(i, module.declare_function(&format!("f{i}"), Linkage::Local, &s).unwrap());
    }
    let mut test_ids = vec![];
    for (&i, b) in tests.iter().zip(&test_bodies) {
        let s = signature(&module, b);
        test_ids.push(module.declare_function(&format!("t{i}"), Linkage::Local, &s).unwrap());
    }

    let quick_push = !profiling && std::env::var_os("SKIP_INLINE_PUSH").is_none();
    #[cfg(all(live, target_os = "linux"))]
    let _hot = if promote {
        hot::prepare(p, funcs, &bodies, locs.1.as_ref(), &lines)
    } else { vec![] };
    let mut data = Data::default();
    // Allocate every object before filling in pointers to the other objects.
    for object in &p.tables.objects {
        let mut words = vec![0u64; 4 + object.words.len()].into_boxed_slice();
        let len = object.len as i64;
        let desc = object.list.map_or(0, |l| data.desc(p, l)) as *const c_void;
        unsafe { (words.as_mut_ptr() as *mut Literal).write(Literal { count: -(1 << 62), len, cap: len, desc }) };
        words[4..].copy_from_slice(&object.words);
        data.frozen.push(words);
    }
    for (i, object) in p.tables.objects.iter().enumerate() {
        for &(k, to) in &object.refs {
            data.frozen[i][4 + k] = data.frozen[to].as_ptr() as u64;
        }
    }
    let mut fcx = FunctionBuilderContext::new();
    let all: Vec<FuncId> = funcs.iter().map(|i| ids.funcs[i]).chain(test_ids.iter().copied()).collect();
    // Cranelift takes most of the time, and can work on many functions at once.
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
    let helpers = (all.len() / 8).min(cores - 1);
    let (send, waiting) = std::sync::mpsc::sync_channel::<(FuncId, Context)>(helpers);
    let waiting = Mutex::new(waiting);
    // Used contexts go back, because making and dropping them is slow.
    let (give_back, spare) = std::sync::mpsc::channel::<Context>();
    let context = || spare.try_recv().unwrap_or_else(|_| {
        #[cfg(test)]
        CONTEXTS.set(CONTEXTS.get() + 1);
        Context::new()
    });
    let compile_one = |id: FuncId, mut cx: Context, give_back: &Sender<Context>| {
        cx.compile(&*isa, &mut Default::default()).unwrap();
        let buffer = &cx.compiled_code().unwrap().buffer;
        let placed = buffer.get_srclocs_sorted().iter().filter(|s| !s.loc.as_abs().is_default());
        let spans: Vec<_> = placed.map(|s| (s.start, s.end, s.loc.as_abs().bits())).collect();
        let relocs: Vec<_> = buffer.relocs().iter().map(|r| ModuleReloc::from_mach_reloc(r, &cx.func, id)).collect();
        let blocks = profiling.then(|| {
            let code = cx.compiled_code().unwrap();
            (code.bb_starts.clone(), code.bb_edges.clone())
        });
        let result = (id, buffer.min_alignment as u64, buffer.data().to_vec(), relocs, spans, blocks);
        cx.clear();
        let _ = give_back.send(cx);
        result
    };
    let work = |give_back: Sender<Context>| {
        let mut done = vec![];
        loop {
            let next = waiting.lock().unwrap().recv();
            let Ok((id, cx)) = next else { return done };
            done.push(compile_one(id, cx, &give_back));
        }
    };
    let mut calls = vec![];
    let mut compiled = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..helpers).map(|_| give_back.clone()).map(|g| {
            std::thread::Builder::new().stack_size(HELPER_STACK).spawn_scoped(scope, || work(g)).expect("a thread to compile in")
        }).collect();
        // When the queue fills, help compile instead of building up contexts. With no
        // helpers the queue has no slots and this thread compiles every function.
        let mut done = vec![];
        let mut submit = |id, cx| {
            use std::sync::mpsc::TrySendError::{Disconnected, Full};
            if let Err(Full((id, cx)) | Disconnected((id, cx))) = send.try_send((id, cx)) {
                done.push(compile_one(id, cx, &give_back));
            }
        };
        for (k, ((&id, body), &line)) in all.iter().zip(bodies.iter().chain(&test_bodies)).zip(&lines).enumerate() {
            let mut cx = context();
            // Only Rust can call a borrowed entry. Generate its final ABI
            // directly, avoiding a second frame and call for every window.
            let row = rows && k == 0;
            cx.func.signature = if row { sig(&module, &[false; 3], &[]) } else { signature(&module, body) };
            let mut b = FunctionBuilder::new(&mut cx.func, &mut fcx);
            let entry = b.create_block();
            b.append_block_params_for_function_params(entry);
            b.switch_to_block(entry);
            #[cfg(all(live, target_os = "linux"))]
            if let Some(Some(binding)) = _hot.get(k) {
                if binding.unit.dispatch(&mut b, entry, run, binding.lines.as_ptr()) {
                    b.seal_all_blocks();
                    b.finalize(config);
                    submit(id, cx);
                    continue;
                }
            }
            let once = if watch == Watch::Count { crate::budget::body(body) } else { None };
            let body = once.as_ref().unwrap_or(body);
            let vars: Vec<Variable> = (0..body.regs.len()).map(|k| b.declare_var(if body.is_single(k as R) { F32 } else if body.regs[k] { F64 } else { I64 })).collect();
            let output = row.then(|| b.block_params(entry)[1]);
            for k in 0..body.params {
                let v = if row {
                    let from = b.block_params(entry)[0];
                    b.ins().load(I64, MemFlagsData::trusted(), from, k as i32 * 8)
                } else { b.block_params(entry)[k] };
                let v = if body.regs[k] { resize(&mut b, v, if body.is_single(k as R) { F32 } else { F64 }) } else { v };
                b.def_var(vars[k], v);
            }
            // Cranelift keeps locations as the distance from the first one, and takes -1 for none.
            // From 0, no location is that.
            b.func.params.ensure_base_srcloc(SourceLoc::new(0));
            let pairs = funcs.get(k).filter(|&&i| i >= p.funcs.len()).map(|_| pairs::Uses::new(body));
            let guards = optimize && profile.is_none();
            let mut g = Gen { b, output, pairs, module: &mut module, p, ids: &ids, data: &mut data, refs: HashMap::new(), vars, body, literals: None, uses: None, extra: 384, frames: HashMap::new(), guards, choices: None, loops: vec![], line, watch, quick_push, counted: false, until: false, left: None, left_at: 0, lengths: HashMap::new(), run, profile: profile.as_deref_mut(), place: None };
            if funcs.get(k).is_some_and(|i| helped.contains(i)) && profile::calls_runtime(body) {
                g.find_place();
            }
            g.stack(&body.code);
            g.step(None);
            g.late(&body.code);
            // Every way through the body has returned by now.
            g.b.ins().trap(TrapCode::unwrap_user(1));
            g.b.seal_all_blocks();
            g.b.finalize(config);
            submit(id, cx);
        }
        if rows { calls.push(ids.funcs[&funcs[0]]); }
        for (&i, body) in funcs.iter().zip(&bodies).filter(|_| callable && !rows) {
            let mut cx = context();
            cx.func.signature = sig(&module, &[false; 3], &[]);
            let mut b = FunctionBuilder::new(&mut cx.func, &mut fcx);
            let entry = b.create_block();
            b.append_block_params_for_function_params(entry);
            b.switch_to_block(entry);
            let (from, to) = (b.block_params(entry)[0], b.block_params(entry)[1]);
            let kind = |f: bool| if f { F64 } else { I64 };
            let args: Vec<Value> = (0..body.params).map(|k| {
                let v = b.ins().load(kind(body.regs[k]), MemFlagsData::trusted(), from, k as i32 * 8);
                resize(&mut b, v, slot_type(p, body.regs[k]))
            }).collect();
            let f = module.declare_func_in_func(ids.funcs[&i], b.func);
            let c = b.ins().call(f, &args);
            for (k, v) in b.inst_results(c).to_vec().into_iter().enumerate() {
                let v = resize(&mut b, v, F64);
                b.ins().store(MemFlagsData::trusted(), v, to, k as i32 * 8);
            }
            b.ins().return_(&[]);
            b.seal_all_blocks();
            b.finalize(config);
            let id = module.declare_function(&format!("c{i}"), Linkage::Local, &cx.func.signature).unwrap();
            calls.push(id);
            submit(id, cx);
        }
        drop(send);
        done.extend(work(give_back));
        threads.into_iter().for_each(|t| done.extend(t.join().unwrap()));
        done
    });
    for (id, alignment, bytes, relocs, spans, blocks) in &mut compiled {
        if let (Some(pr), Some((blocks, edges))) = (&mut profile, blocks.take()) {
            pr.blocks.insert(*id, blocks);
            pr.edges.insert(*id, edges);
            pr.sources.push((*id, bytes.len() as u32, spans.clone()));
            for (_, _, loc) in spans { *loc = pr.trace_site(*loc); }
        }
        module.define_function_bytes(*id, *alignment, bytes, relocs).unwrap();
    }
    module.finalize_definitions().unwrap();
    let mut placed: Vec<_> = compiled.into_iter().map(|c| (module.get_finalized_function(c.0) as usize, c.4)).collect();
    placed.sort_unstable_by_key(|f| f.0);
    let mut spans = Vec::with_capacity(placed.iter().map(|f| f.1.len()).sum());
    for (base, part) in placed {
        spans.extend(part.into_iter().map(|(lo, hi, loc)| (base + lo as usize, base + hi as usize, loc)));
    }
    let mut names = HashMap::new();
    if let Some(calls) = &locs.1 {
        names.extend(called.iter().map(|&f| {
            let n = *calls.wrappers.get(&f).unwrap_or(&p.funcs[f].1.name);
            // What the compiler wrote for a page: the handlers, and `handle`, which chooses one.
            let made = p.names.get(n).strip_prefix(crate::syntax::MADE);
            let name = made.map_or_else(|| p.names.plain(n), |rest| format!("Page{rest}"));
            // Nobody wrote these two names.
            (f, if name == "function" || made.is_some_and(|rest| rest.starts_with(".On")) { "callback".into() } else { name })
        }));
    }
    if callable {
        for l in 0..p.types.list_count() {
            data.desc(p, l);
        }
    }
    let mut rows = blocks.map_or_else(Vec::new, |b| b.rows);
    rows.sort_unstable_by_key(|row| row.0);
    let _texts = data.texts.into_values().chain(data.frozen).collect();
    Code {
        #[cfg(all(live, target_os = "linux"))]
        _hot,
        page_start: p.page_start,
        module, rows, funcs: ids.funcs, tests: test_ids, calls, spans, names, locs, place: profile.map(|p| p.place), _texts, _kinds: data.kinds, descs: data.descs,
    }
}

struct Ids {
    funcs: HashMap<usize, FuncId>,
    runtime: HashMap<&'static str, FuncId>,
}

struct Gen<'x, 'p, 'a> {
    b: FunctionBuilder<'x>,
    output: Option<Value>,
    module: &'x mut JITModule,
    p: &'p Program<'a>,
    ids: &'x Ids,
    data: &'x mut Data,
    refs: HashMap<FuncId, FuncRef>,
    vars: Vec<Variable>,
    pairs: Option<pairs::Uses>,
    body: &'x Body,
    literals: Option<Vec<Option<i64>>>,
    uses: Option<Rc<conditions::Uses>>,
    /// How much more code short loops may add to this function.
    extra: usize,
    /// Whether small choices may run without a branch, and what that needs to know, once there is one.
    guards: bool,
    choices: Option<Facts>,
    /// The lists that have a place in the frame, and how many items are in it.
    frames: HashMap<R, i64>,
    /// Where `continue` and `break` go.
    loops: Vec<(Block, Block)>,
    /// The location of the function, if its steps count.
    line: Option<i64>,
    watch: Watch,
    quick_push: bool,
    /// Whether the rounds of the next loop are counted already.
    counted: bool,
    /// Whether the next loop counts its steps where it is left.
    until: bool,
    /// Where the steps are, from `Borrow` to the end of the loop after it.
    left: Option<R>,
    /// How many loops are around that one.
    left_at: usize,
    /// Lists whose length can't change, as in `frames`, but which are elsewhere: constant tables.
    lengths: HashMap<R, i64>,
    run: *mut Run,
    profile: Option<&'x mut Profile>,
    /// Where the thread keeps the number of the runtime call that it is in, if this function can run on any.
    place: Option<Value>,
}

/// What a function does in each call and in each round of a loop, to stop when it takes too long.
#[derive(Clone, Copy, PartialEq)]
enum Watch {
    Nothing,
    Count,
    Look,
}

#[path = "scan.rs"]
mod scan;

const HEADER: i32 = 32;

// Keep an extra value live across growth only in straight runs of code.
// A loop exit is fine. Other branches can put more pressure on registers.
fn direct_pushes(code: &[Inst]) -> bool {
    code.iter().all(|x| match x {
        Inst::If(_, yes, no) => matches!((&yes[..], &no[..]), ([], [Inst::Break]) | ([Inst::Break], [])),
        _ => true,
    })
}

// Match after reservation, which can replace the whole sequence with extend.
// A spread may save the returned list only after writing its new item.
fn pushed_index(new: R, rest: &[Inst]) -> Option<(R, usize)> {
    let (saved, count) = match rest.first()? {
        Inst::Copy(dst, src) if *src == new => (*dst, 1),
        Inst::Store(_, _, src) if *src == new => (new, 1),
        Inst::Runtime(_, "last", ..) => (new, 0),
        _ => return None,
    };
    let [Inst::Runtime(Some(index), "last", of, _), Inst::KnownItem(_, list, slot, size), ..] = &rest[count..] else { return None };
    // Wider records already keep several values live across the call to grow.
    let same = |r| r == new || r == saved;
    (same(of[0]) && same(*list) && slot == index && *size <= 8).then_some((*index, count))
}

impl Gen<'_, '_, '_> {
    /// What is in a register. A Float has 64 bits, also if the register has 32.
    fn get(&mut self, r: R) -> Value {
        let v = self.b.use_var(self.vars[r as usize]);
        if self.body.is_single(r) { self.b.ins().fpromote(F64, v) } else { v }
    }
    /// What is in a register, the way a function takes and returns it.
    fn slot(&mut self, r: R) -> Value {
        let v = self.b.use_var(self.vars[r as usize]);
        if self.body.regs[r as usize] { resize(&mut self.b, v, slot_type(self.p, true)) } else { v }
    }
    /// The same for several registers at once, but with 32 bits if they all have that.
    fn get_all<const N: usize>(&mut self, rs: [R; N]) -> [Value; N] {
        if rs.iter().all(|&r| self.body.is_single(r)) {
            return rs.map(|r| self.b.use_var(self.vars[r as usize]));
        }
        rs.map(|r| self.get(r))
    }
    /// A Float can have either size, whatever the register has.
    fn set(&mut self, r: R, v: Value) {
        let v = if self.body.regs[r as usize] { resize(&mut self.b, v, if self.body.is_single(r) { F32 } else { F64 }) } else { v };
        self.b.def_var(self.vars[r as usize], v);
    }
    fn call(&mut self, id: FuncId, args: &[Value], outs: &[R]) {
        let (m, b) = (&mut *self.module, &mut self.b);
        let r = *self.refs.entry(id).or_insert_with(|| m.declare_func_in_func(id, b.func));
        let c = self.b.ins().call(r, args);
        for (i, &o) in outs.iter().enumerate() {
            let v = self.b.inst_results(c)[i];
            self.set(o, v);
        }
    }
    /// For a function that several threads can run at once. Each has its own number, so the function asks where that is.
    fn find_place(&mut self) {
        let f = self.module.declare_func_in_func(self.ids.runtime["call_place"], self.b.func);
        let c = self.b.ins().call(f, &[]);
        self.place = Some(self.b.inst_results(c)[0]);
    }
    /// With a profile, says which runtime call comes next, for the samples in there, or with 0 that it is over.
    /// On a processor from before SSE4.1, `floor` and `ceil` are calls too, but have no number, so their time has no name.
    fn next_call(&mut self, number: i64) {
        let Some(own) = self.profile.as_ref().map(|p| p.place) else { return };
        let at = self.place.unwrap_or_else(|| self.b.ins().iconst(I64, own));
        let n = self.b.ins().iconst(I64, number);
        // Volatile, because a signal reads it. Cranelift leaves out stores that it thinks nobody needs.
        self.b.ins().store(MemFlagsData::trusted().with_volatile(true), n, at, 0);
    }
    /// Counts a call or a round of a loop, and fails when there were too many.
    fn step(&mut self, at: Option<u32>) {
        if self.watch == Watch::Nothing {
            return;
        }
        let line = at.map(i64::from).or(self.line).unwrap_or(-1);
        let flags = MemFlagsData::trusted();
        let at = self.b.ins().iconst(I64, unsafe { &raw const (*self.run).steps } as i64);
        let n = self.b.ins().load(I64, flags, at, 0);
        let n = if self.watch == Watch::Count {
            let n = self.b.ins().iadd_imm_s(n, -1);
            self.b.ins().store(flags, n, at, 0);
            n
        } else {
            n
        };
        let over = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, n, 0);
        self.stop_if(over, "out_of_steps", line);
    }
    /// The same in a register. It is never below 0 in front of this, so taking 1 from 0 is the only time it borrows.
    fn step_in(&mut self, r: R, at: Option<u32>) {
        let (n, one) = (self.get(r), self.b.ins().iconst(I64, 1));
        let (n, over) = self.b.ins().usub_overflow(n, one);
        self.set(r, n);
        self.stop_if(over, "out_of_steps", at.map(i64::from).or(self.line).unwrap_or(-1));
    }
    /// Takes a step for a round of a loop, where the steps are now.
    fn round(&mut self, at: Option<u32>) {
        if let Some(r) = self.left { self.step_in(r, at) } else { self.step(at) }
    }
    fn set_steps(&mut self, n: Value) {
        if let Some(r) = self.left { self.set(r, n) } else { self.keep_steps(n) }
    }
    fn keep_steps(&mut self, n: Value) {
        let at = self.b.ins().iconst(I64, unsafe { &raw const (*self.run).steps } as i64);
        self.b.ins().store(MemFlagsData::trusted(), n, at, 0);
    }
    fn steps(&mut self) -> Value {
        if let Some(r) = self.left { return self.get(r); }
        let at = self.b.ins().iconst(I64, unsafe { &raw const (*self.run).steps } as i64);
        self.b.ins().load(I64, MemFlagsData::trusted(), at, 0)
    }
    /// Counts all rounds of a loop, and the look at its limit after the last one.
    fn rounds(&mut self, i: Value, end: Value) {
        let (line, flags) = (self.line.unwrap_or(-1), MemFlagsData::trusted());
        let at = self.b.ins().iconst(I64, unsafe { &raw const (*self.run).steps } as i64);
        let steps = self.b.ins().load(I64, flags, at, 0);
        let n = self.bin(ir::Bin::Distance, end, i);
        // The difference can need all 64 bits, without a sign.
        let over = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, n, steps);
        let left = self.b.ins().isub(steps, n);
        let left = self.b.ins().iadd_imm_s(left, -1);
        let none = self.b.ins().iconst(I64, -1);
        let left = self.b.ins().select(over, none, left);
        self.b.ins().store(flags, left, at, 0);
        self.stop_if(over, "out_of_steps", line);
    }
    /// Fails if the stack is almost full. A function that calls no other can't fill it.
    fn stack(&mut self, code: &[Inst]) {
        let Some(line) = self.line.filter(|_| opt::has_calls(code)) else { return };
        let at = self.b.ins().iconst(I64, unsafe { &raw const (*self.run).stack_end } as i64);
        let end = self.b.ins().load(I64, MemFlagsData::trusted(), at, 0);
        let here = self.b.ins().get_stack_pointer(I64);
        let over = self.b.ins().icmp(IntCC::UnsignedLessThan, here, end);
        self.stop_if(over, "out_of_stack", line);
    }
    fn stop_if(&mut self, over: Value, how: &str, line: i64) {
        let (bad, after) = (self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(bad);
        self.b.ins().brif(over, bad, &[], after, &[]);
        self.b.switch_to_block(bad);
        if how == "out_of_steps" && self.left.is_some() {
            // Whoever called this can ask how many steps it took, and that is all of them.
            let none = self.b.ins().iconst(I64, -1);
            self.keep_steps(none);
        }
        let line = self.b.ins().iconst(I64, line);
        self.call(self.ids.runtime[how], &[line], &[]);
        self.b.ins().trap(TrapCode::unwrap_user(1));
        self.b.switch_to_block(after);
    }
    fn dead(&mut self) {
        let b = self.b.create_block();
        self.b.switch_to_block(b);
    }
    // Same guard as rt_push. A single owner and a spare slot are both
    // necessary. Shared lists, literals and full blocks go to the runtime.
    fn push(&mut self, args: &[Value], out: R) -> Value {
        let (list, flags) = (args[0], MemFlagsData::trusted());
        let count = self.b.ins().load(I64, flags, list, 0);
        let len = self.b.ins().load(I64, flags, list, 8);
        let cap = self.b.ins().load(I64, flags, list, 16);
        let unique = self.b.ins().icmp_imm_s(IntCC::Equal, count, 1);
        let room = self.b.ins().icmp(IntCC::UnsignedLessThan, len, cap);
        let fits = self.b.ins().band(unique, room);
        let (append, grow, after) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        self.b.set_cold_block(grow);
        self.b.ins().brif(fits, append, &[], grow, &[]);
        self.b.switch_to_block(append);
        let next = self.b.ins().iadd_imm_s(len, 1);
        self.b.ins().store(flags, next, list, 8);
        self.set(out, list);
        self.b.ins().jump(after, &[]);
        self.b.switch_to_block(grow);
        self.call(self.ids.runtime["push"], args, &[out]);
        self.b.ins().jump(after, &[]);
        self.b.switch_to_block(after);
        len
    }
    fn item(&mut self, list: Value, i: Value, size: u32) -> Value {
        #[cfg(test)]
        if self.loops.is_empty() {
            scan::OUTSIDE.set(scan::OUTSIDE.get() + 1);
        }
        let offset = self.b.ins().imul_imm_s(i, size as i64);
        let at = self.b.ins().iadd(list, offset);
        self.b.ins().iadd_imm_s(at, HEADER as i64)
    }
    /// A loop or an arm of an `if`. What has no location at its start gets the first one that comes there, and not that of the code in
    /// front, which can run a lot less often.
    fn part(&mut self, code: &[Inst]) {
        if self.profile.is_some() {
            if let Some(loc) = profile::first_place(code, self.body) { self.b.set_srcloc(SourceLoc::new(loc)); }
        }
        self.late(code);
    }
    /// The body of a function, a loop or an arm, with each field read where it is needed.
    fn late(&mut self, code: &[Inst]) {
        // The two halves of a pair have to stay next to each other.
        let moved = if self.guards && self.pairs.is_none() { late::block(code, &self.uses()) } else { None };
        self.code(moved.as_deref().unwrap_or(code));
    }
    fn code(&mut self, code: &[Inst]) {
        let direct = std::cell::LazyCell::new(|| direct_pushes(code));
        let mut tests = if self.profile.is_none() && code.iter().any(|i| matches!(i, Inst::If(..))) { self.uses().tests(code) } else { vec![] };
        let mut at = 0;
        while at < code.len() {
            if let Some(n) = self.pairs.as_ref().and_then(|uses| uses.width(&code[at..])) {
                self.pair(&code[at..at + n]);
                at += 2 * n;
            } else if let Some((_, end, test)) = tests.pop_if(|t| t.0 == at) {
                self.inst(&code[end], Some(&test));
                at = end + 1;
            } else if at > 0 && matches!(code[at], Inst::Loop(..)) && self.expand(&code[at - 1], &code[at]) {
                at += 1;
            } else if let Inst::Runtime(Some(out), "push", args, site) = &code[at] {
                // Extra blocks for individual pushes cost too much outside loops.
                if self.quick_push && !self.loops.is_empty() {
                    let args = self.get_all([args[0], args[1]]);
                    let previous = self.b.srcloc();
                    self.b.set_srcloc(SourceLoc::new(*site));
                    let len = self.push(&args, *out);
                    self.b.set_srcloc(previous);
                    if let Some((index, saved)) = pushed_index(*out, &code[at + 1..]).filter(|_| *direct) {
                        // Only the integer survives growth. Save and index the new pointer.
                        if saved == 1 { self.inst(&code[at + 1], None); }
                        self.set(index, len);
                        #[cfg(test)]
                        SAVED_INDEX.set(SAVED_INDEX.get() + 1);
                        at += saved + 1;
                    }
                } else {
                    self.inst(&code[at], None);
                }
                at += 1;
            } else {
                self.inst(&code[at], None);
                at += 1;
            }
        }
    }
    // Leave the shared IR intact. The native compiler chooses its own unrolling,
    // and profiling and pre-counted loops need their original control flow.
    fn expand(&mut self, init: &Inst, inst: &Inst) -> bool {
        let Inst::Loop(code, at) = inst else { return false };
        if !self.guards || self.counted || self.until || self.extra == 0 || code.len() > 32 {
            return false;
        }
        let head = usize::from(matches!(code.first(), Some(Inst::Int(..))));
        let [Inst::Bin(ir::Bin::Lt, c, i, end, _), Inst::If(test, yes, no), work @ .., Inst::Copy(dst, next)]
            = &code[head..] else { return false };
        if c != test || !yes.is_empty() || !matches!(no[..], [Inst::Break]) || i != dst {
            return false;
        }
        let Some(by) = work.iter().find_map(|x| match x {
            Inst::Bin(ir::Bin::AddFast | ir::Bin::Add, r, a, b, _) if r == next && a == i => Some(*b),
            _ => None,
        }) else { return false };
        // The initializer and final copy must be the only writes to i.
        // No path through the round can change its step or limit.
        let uses = self.uses();
        if uses.writes[*next as usize] != 1 || uses.writes[*i as usize] != 2 {
            return false;
        }
        let body = self.body;
        let numbers = self.literals.get_or_insert_with(|| {
            let mut values = vec![None; body.regs.len()];
            opt::each(&body.code, &mut |x| if let Inst::Int(r, n) = *x {
                if uses.writes[r as usize] == 1 { values[r as usize] = Some(n); }
            });
            values
        });
        let start = match *init {
            Inst::Int(r, n) if r == *i => Some(n),
            Inst::Copy(r, a) if r == *i => numbers[a as usize],
            _ => None,
        };
        let (Some(mut n), Some(end), Some(by)) = (start, numbers[*end as usize], numbers[by as usize]) else { return false };
        if by <= 0 { return false }
        let mut turns = 0;
        while n < end {
            if turns == 8 { return false }
            let Some(next) = n.checked_add(by) else { return false };
            n = next;
            turns += 1;
        }
        if turns < 2 { return false }
        // Reads stay in order, even those in short-circuited conditions. No
        // speculative loads, stores, calls or jumps out of an expanded round.
        let mut plain = true;
        opt::each(work, &mut |x| plain &= matches!(x, Inst::Bin(..) | Inst::Un(..) | Inst::Copy(..)
            | Inst::Int(..) | Inst::Float(..) | Inst::If(..) | Inst::KnownItem(..) | Inst::Item(..) | Inst::Load(..)));
        let cost = opt::size(code) * (turns - 1);
        if !plain || cost > 128 || cost > self.extra { return false }
        self.extra -= cost;
        #[cfg(test)]
        EXPANDED.set(EXPANDED.get() + turns);
        for turn in 0..=turns {
            self.round(*at);
            self.code(&code[..head + 1]);
            if turn != turns { self.part(&code[head + 2..]); }
        }
        true
    }
    /// Run complete groups of vectors. A worker can start at an odd index,
    /// so even an aligned list needs unaligned vector loads and stores.
    fn packed_loop(&mut self, index: R, end: R, cell: Cell, ops: &[ir::Packed]) {
        use ir::Packed::*;
        let flags = MemFlagsData::new().with_notrap();
        let vector = if cell == Cell::Single { F32X4 } else { F64X2 };
        let groups = if ops.len() <= 12 { 4 } else { 1 };
        let width = groups * (16 / cell.size()) as i64;
        let (start, end) = (self.get(index), self.get(end));
        let n = self.bin(ir::Bin::Distance, end, start);
        let whole = self.b.ins().band_imm_s(n, -width);
        let stop = self.b.ins().iadd(start, whole);
        let (head, body, after) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let mut values = vec![end; ops.len()];
        for (k, op) in ops.iter().enumerate() {
            let v = match *op {
                Splat(r) => self.get(r),
                Number(n) => self.b.ins().f64const(n),
                _ => continue,
            };
            let v = if cell == Cell::Single { self.b.ins().fdemote(F32, v) } else { v };
            values[k] = self.b.ins().splat(vector, v);
        }
        self.b.ins().jump(head, &[]);
        self.b.switch_to_block(head);
        self.step(None);
        let i = self.get(index);
        let full = self.b.ins().icmp(IntCC::SignedLessThan, i, stop);
        self.b.ins().brif(full, body, &[], after, &[]);
        self.b.switch_to_block(body);
        for group in 0..groups {
            let offset = (16 * group) as i32;
            for (k, op) in ops.iter().enumerate() {
                values[k] = match *op {
                    Load(r) => {
                        let list = self.get(r);
                        let at = self.item(list, i, cell.size());
                        self.b.ins().load(vector, flags, at, offset)
                    }
                    Bin(op, a, b, loc) => {
                        if self.profile.is_some() && loc != 0 {
                            self.b.set_srcloc(SourceLoc::new(loc));
                        }
                        self.bin(op, values[a], values[b])
                    }
                    Store(r, v) => {
                        let list = self.get(r);
                        let at = self.item(list, i, cell.size());
                        self.b.ins().store(flags, values[v], at, offset);
                        continue;
                    }
                    Splat(_) | Number(_) => continue,
                };
            }
        }
        let next = self.b.ins().iadd_imm_s(i, width);
        self.set(index, next);
        self.b.ins().jump(head, &[]);
        self.b.switch_to_block(after);
    }
    fn inst(&mut self, i: &Inst, test: Option<&conditions::Test>) {
        if let Some(pr) = &mut self.profile {
            if let Some(loc) = pr.location(i, self.body) {
                self.b.set_srcloc(SourceLoc::new(loc));
            }
        }
        let flags = MemFlagsData::trusted();
        match i {
            Inst::Int(r, n) => {
                let v = self.b.ins().iconst(I64, *n);
                self.set(*r, v);
            }
            Inst::Float(r, n) => {
                let v = if self.body.is_single(*r) { self.b.ins().f32const(*n as f32) } else { self.b.ins().f64const(*n) };
                self.set(*r, v);
            }
            Inst::Table(r, i, k) => {
                let tables = &self.p.tables;
                let v = if tables.ready {
                    let id = tables.values[*i][*k] as usize;
                    let at = self.data.frozen[id].as_ptr();
                    if self.uses().writes[*r as usize] == 1 {
                        self.lengths.insert(*r, self.p.tables.objects[id].len as i64);
                    }
                    self.b.ins().iconst(I64, at as i64)
                } else {
                    let at = self.b.ins().iconst(I64, tables.values[*i].as_ptr() as i64);
                    let kind = if self.body.regs[*r as usize] { F64 } else { I64 };
                    self.b.ins().load(kind, flags, at, 8 * *k as i32)
                };
                self.set(*r, v);
            }
            Inst::Text(r, s) => {
                let at = self.data.text(s);
                let v = self.b.ins().iconst(I64, at);
                self.set(*r, v);
            }
            Inst::Cores { f, args, from, to, outs, counts, alone, tree, parallel } => {
                let size = 8 * (args.len() + outs.len()).max(1) as u32;
                let slot = self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, size, 3));
                let at = self.b.ins().stack_addr(I64, slot, 0);
                for (k, &r) in args.iter().enumerate() {
                    let v = self.get(r);
                    self.b.ins().store(flags, v, at, 8 * k as i32);
                }
                let f = self.module.declare_func_in_func(self.ids.funcs[f], self.b.func);
                // The only compiled code that the runtime can call: nothing else gives it an address. `--profile` relies on that, see `call`
                // in runtime.c. It never has an `Inst::Given`, which could run a script, because only `embed` makes those.
                let (from, to) = (self.get(*from), self.get(*to));
                let after = parallel.map(|r| {
                    let condition = self.get(r);
                    let (share, local, after) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
                    self.b.ins().brif(condition, share, &[], local, &[]);
                    self.b.switch_to_block(local);
                    self.b.ins().call(f, &[at, from, to]);
                    self.b.ins().jump(after, &[]);
                    self.b.switch_to_block(share);
                    after
                });
                let f = self.b.ins().func_addr(I64, f);
                let (n, m) = (self.b.ins().iconst(I64, args.len() as i64), self.b.ins().iconst(I64, outs.len() as i64));
                let counts = self.b.ins().iconst(I64, *counts as i64 | (*alone as i64) << 1 | (*tree as i64) << 2);
                self.call(self.ids.runtime["cores"], &[f, at, n, m, from, to, counts], &[]);
                if let Some(after) = after {
                    self.b.ins().jump(after, &[]);
                    self.b.switch_to_block(after);
                }
                for (k, &r) in outs.iter().enumerate() {
                    let kind = if self.body.regs[r as usize] { F64 } else { I64 };
                    let v = self.b.ins().load(kind, flags, at, 8 * (args.len() + k) as i32);
                    self.set(r, v);
                }
            }
            Inst::Given(outs, f, args, site) => {
                let size = 8 * (args.len() + outs.len()).max(1) as u32;
                let slot = self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, size, 3));
                let from = self.b.ins().stack_addr(I64, slot, 0);
                for (k, &r) in args.iter().enumerate() {
                    let v = self.get(r);
                    self.b.ins().store(flags, v, from, 8 * k as i32);
                }
                let to = self.b.ins().iadd_imm_s(from, 8 * args.len() as i64);
                let loc = if *site == NO_CALL { self.line.unwrap_or(0) } else { *site as i64 };
                let (f, line) = (self.b.ins().iconst(I64, *f), self.b.ins().iconst(I64, loc));
                self.call(self.ids.runtime["given"], &[f, from, to, line], &[]);
                for (k, &r) in outs.iter().enumerate() {
                    let kind = if self.body.regs[r as usize] { F64 } else { I64 };
                    let mut v = self.b.ins().load(kind, flags, to, 8 * k as i32);
                    if self.p.single && kind == F64 && !self.body.is_single(r) {
                        v = self.b.ins().fdemote(F32, v);
                        v = self.b.ins().fpromote(F64, v);
                    }
                    self.set(r, v);
                }
            }
            Inst::Desc(r, l) => {
                let at = self.data.desc(self.p, *l);
                let v = self.b.ins().iconst(I64, at);
                self.set(*r, v);
            }
            Inst::Stack { r, list, room, size, header, varies } => {
                let bytes = HEADER as i64 + (room * size + 7) / 8 * 8 + 16 * *varies as i64;
                let slot = self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, bytes as u32, 4));
                let mut at = self.b.ins().stack_addr(I64, slot, 0);
                if *varies {
                    at = self.b.ins().bor_imm_s(at, 16);
                } else {
                    self.frames.insert(*r, *room);
                }
                if *header {
                    let one = self.b.ins().iconst(I64, 1);
                    let room = self.b.ins().iconst(I64, *room);
                    let desc = self.data.desc(self.p, *list);
                    let desc = self.b.ins().iconst(I64, desc);
                    for (k, v) in [one, room, room, desc].into_iter().enumerate() {
                        self.b.ins().store(flags, v, at, 8 * k as i32);
                    }
                }
                self.set(*r, at);
            }
            Inst::Copy(r, a) => {
                let [v] = self.get_all([*a]);
                self.set(*r, v);
            }
            Inst::Bin(op, r, a, b, loc) => {
                let compares = matches!(op, ir::Bin::FMin | ir::Bin::FMax | ir::Bin::FEq | ir::Bin::FNe | ir::Bin::FLt | ir::Bin::FLe | ir::Bin::FGt | ir::Bin::FGe);
                let [a, b] = if compares || self.body.is_single(*r) { self.get_all([*a, *b]) } else if op.takes_ints() { [self.scalar(*a), self.scalar(*b)] } else { [self.get(*a), self.get(*b)] };
                if self.profile.is_none() { self.b.set_srcloc(SourceLoc::new(*loc)); }
                let v = self.bin(*op, a, b);
                if self.profile.is_none() { self.b.set_srcloc(SourceLoc::default()); }
                self.set(*r, v);
            }
            Inst::Un(op, r, a) => {
                let a = if self.body.is_single(*r) { self.get_all([*a])[0] } else { self.get(*a) };
                let has = self.b.func.dfg.value_type(a);
                let i = self.b.ins();
                let v = match op {
                    ir::Un::Round if has == F32 => a,
                    ir::Un::Round => i.fdemote(F32, a),
                    ir::Un::ToSingle => i.fcvt_from_sint(F32, a),
                    ir::Un::Not => i.bxor_imm_u(a, 1),
                    ir::Un::FNeg => i.fneg(a),
                    ir::Un::FAbs => i.fabs(a),
                    ir::Un::Sqrt => i.sqrt(a),
                    ir::Un::Floor => i.floor(a),
                    ir::Un::Ceil => i.ceil(a),
                    ir::Un::ToFloat => i.fcvt_from_sint(F64, a),
                    ir::Un::LowestBit => i.ctz(a),
                    ir::Un::CountBits => i.popcnt(a),
                    ir::Un::HighestBit => {
                        let zeros = i.clz(a);
                        let most = self.b.ins().iconst(I64, 63);
                        self.b.ins().isub(most, zeros)
                    }
                };
                self.set(*r, v);
            }
            Inst::Load(r, at, s) => {
                let (at, o) = (self.get(*at), s.from as i32);
                let v = match s.cell {
                    Cell::Int => self.b.ins().load(I64, flags, at, o),
                    Cell::Float => self.b.ins().load(F64, flags, at, o),
                    Cell::Byte => self.b.ins().uload8(I64, flags, at, o),
                    Cell::Single => self.b.ins().load(F32, flags, at, o),
                };
                self.set(*r, v);
            }
            Inst::Store(at, s, r) => {
                let (at, o, [mut v]) = (self.get(*at), s.from as i32, self.get_all([*r]));
                if s.cell == Cell::Byte {
                    self.b.ins().istore8(flags, v, at, o);
                    return;
                }
                if s.cell == Cell::Single && !self.body.is_single(*r) {
                    v = self.b.ins().fdemote(F32, v);
                }
                self.b.ins().store(flags, v, at, o);
            }
            Inst::Len(r, a) => {
                let a = self.get(*a);
                let v = self.b.ins().load(I64, flags, a, 8);
                self.set(*r, v);
            }
            Inst::Item(r, list, index, slots, loc) | Inst::Row(r, list, index, _, slots, loc) => {
                let borrowed = if let Inst::Row(_, _, _, len, ..) = i { Some(self.get(*len)) } else { None };
                let frame = self.frames.get(list).or(self.lengths.get(list)).copied();
                let (list, i) = (self.get(*list), self.get(*index));
                let len = borrowed.unwrap_or_else(|| match frame {
                    Some(n) => self.b.ins().iconst(I64, n),
                    None => self.b.ins().load(I64, flags, list, 8),
                });
                let ok = self.b.ins().icmp(IntCC::UnsignedLessThan, i, len);
                let (bad, after) = (self.b.create_block(), self.b.create_block());
                self.b.set_cold_block(bad);
                self.b.ins().brif(ok, after, &[], bad, &[]);
                self.b.switch_to_block(bad);
                self.b.set_srcloc(SourceLoc::new(*loc));
                let loc = self.b.ins().iconst(I64, *loc as i64);
                self.call(self.ids.runtime["fail_index"], &[i, len, loc], &[]);
                self.b.set_srcloc(SourceLoc::default());
                self.b.ins().trap(TrapCode::unwrap_user(1));
                self.b.switch_to_block(after);
                let v = if borrowed.is_some() {
                    let offset = self.b.ins().imul_imm_s(i, *slots as i64);
                    self.b.ins().iadd(list, offset)
                } else {
                    self.item(list, i, *slots)
                };
                self.set(*r, v);
            }
            Inst::KnownItem(r, list, i, slots) => {
                let (list, i) = (self.get(*list), self.get(*i));
                let v = self.item(list, i, *slots);
                self.set(*r, v);
            }
            Inst::Call(outs, f, args, site) => {
                let args: Vec<Value> = args.iter().map(|&a| self.slot(a)).collect();
                let previous = self.b.srcloc();
                self.b.set_srcloc(SourceLoc::new(*site));
                self.call(self.ids.funcs[f], &args, outs);
                self.b.set_srcloc(previous);
            }
            Inst::Runtime(Some(r), "to_int", args, _) if self.profile.is_none() => {
                // Zero for what is no number, and the nearest Int for what is too large, as in the runtime.
                let [a] = self.get_all([args[0]]);
                let v = self.b.ins().fcvt_to_sint_sat(I64, a);
                self.set(*r, v);
            }
            Inst::Runtime(out, name, args, site) => {
                let args: Vec<Value> = args.iter().map(|&a| self.get(a)).collect();
                if let ("last", Some(r)) = (*name, *out) {
                    // Pop and pushes without a saved index.
                    let len = self.b.ins().load(I64, flags, args[0], 8);
                    let last = self.b.ins().iadd_imm_s(len, -1);
                    self.set(r, last);
                    return;
                }
                if *name == "copy_words" {
                    if let Some(n) = self.constant(args[2]).filter(|&n| n <= 16) {
                        for k in 0..n as i32 {
                            let v = self.b.ins().load(I64, flags, args[1], HEADER + 8 * k);
                            self.b.ins().store(flags, v, args[0], HEADER + 8 * k);
                        }
                        return;
                    }
                }
                if *name == "shorten" {
                    self.b.ins().store(flags, args[1], args[0], 8);
                    self.set(out.unwrap(), args[0]);
                    return;
                }
                if *name == "retain" {
                    let n = self.b.ins().load(I64, flags, args[0], 0);
                    // Threads share some literals, which have counts below 0.
                    let shared = self.watch == Watch::Count || !self.p.tables.objects.is_empty();
                    let after = shared.then(|| {
                        let (counts, after) = (self.b.create_block(), self.b.create_block());
                        let literal = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, n, 0);
                        self.b.ins().brif(literal, after, &[], counts, &[]);
                        self.b.switch_to_block(counts);
                        after
                    });
                    let n = self.b.ins().iadd_imm_s(n, 1);
                    self.b.ins().store(flags, n, args[0], 0);
                    if let Some(after) = after {
                        self.b.ins().jump(after, &[]);
                        self.b.switch_to_block(after);
                    }
                    return;
                }
                let previous = self.b.srcloc();
                if self.profile.is_none() { self.b.set_srcloc(SourceLoc::new(*site)); }
                if *name == "unique" && !self.loops.is_empty() && self.profile.is_none() {
                    let count = self.b.ins().load(I64, flags, args[0], 0);
                    let alone = self.b.ins().icmp_imm_s(IntCC::Equal, count, 1);
                    let (copy, after) = (self.b.create_block(), self.b.create_block());
                    self.b.set_cold_block(copy);
                    self.set(out.unwrap(), args[0]);
                    self.b.ins().brif(alone, after, &[], copy, &[]);
                    self.b.switch_to_block(copy);
                    self.call(self.ids.runtime["unique"], &args, out.as_slice());
                    self.b.ins().jump(after, &[]);
                    self.b.switch_to_block(after);
                } else if *name == "fail" {
                    // Arithmetic that always fails. It stops here as any other does, so that Windows can show the calls, too.
                    // Not `trap`: Cranelift moves that to the branch before it, which has no location.
                    let yes = self.b.ins().iconst(I64, 1);
                    self.b.ins().trapnz(yes, TrapCode::INTEGER_OVERFLOW);
                } else {
                    if self.watch == Watch::Count && *site != NO_CALL && ir::TAKE_STEPS.contains(name) {
                        let at = self.b.ins().iconst(I64, unsafe { &raw const (*self.run).place } as i64);
                        let place = self.b.ins().iconst(I64, *site as i64);
                        self.b.ins().store(MemFlagsData::trusted(), place, at, 0);
                    }
                    let number = self.profile.as_ref().map_or(0, |p| p.last_call());
                    self.next_call(number);
                    self.call(self.ids.runtime[name], &args, out.as_slice());
                    self.next_call(0);
                }
                self.b.set_srcloc(previous);
            }
            // An operand before this one may jump straight to an arm, so only a whole condition fits.
            Inst::If(..) if test.is_none() && self.guarded(i) => {}
            Inst::If(c, a, z) => {
                let (x, y, after) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
                // What comes after it runs as often as what came before, and an arm perhaps never.
                let place = self.b.srcloc();
                self.jump(test.unwrap_or(&conditions::Test::Is(*c)), x, y);
                self.b.switch_to_block(x);
                self.part(a);
                self.b.ins().jump(after, &[]);
                self.b.set_srcloc(place);
                self.b.switch_to_block(y);
                self.part(z);
                self.b.ins().jump(after, &[]);
                self.b.set_srcloc(place);
                self.b.switch_to_block(after);
            }
            Inst::Wide { i, end, cell, ops } => self.packed_loop(*i, *end, *cell, ops),
            Inst::Rounds(i, end) => {
                if self.watch == Watch::Count {
                    self.counted = true;
                    let (i, end) = (self.get(*i), self.get(*end));
                    self.rounds(i, end);
                }
            }
            Inst::Until(r, i, end) => {
                self.until = true;
                let (i, end) = (self.get(*i), self.get(*end));
                let steps = self.steps();
                let n = self.bin(ir::Bin::Distance, end, i);
                let over = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, n, steps);
                let last = self.b.ins().iadd(i, steps);
                let v = self.b.ins().select(over, last, end);
                self.set(*r, v);
            }
            Inst::Spent(first, i, limit, at) => {
                let (first, i) = (self.get(*first), self.get(*i));
                let steps = self.steps();
                let n = self.b.ins().isub(i, first);
                let left = self.b.ins().isub(steps, n);
                let left = self.b.ins().iadd_imm_s(left, -1);
                self.set_steps(left);
                if *limit {
                    let over = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, left, 0);
                    self.stop_if(over, "out_of_steps", at.map(i64::from).or(self.line).unwrap_or(-1));
                }
            }
            Inst::Borrow(r) => {
                let steps = self.steps();
                self.set(*r, steps);
                (self.left, self.left_at) = (Some(*r), self.loops.len());
            }
            Inst::Settle(r) => {
                let v = self.get(*r);
                self.keep_steps(v);
            }
            Inst::Loop(code, at) => {
                let until = std::mem::take(&mut self.until);
                if self.profile.is_none() && !self.scan(code) {
                    self.wide(code);
                }
                let (head, after) = (self.b.create_block(), self.b.create_block());
                self.b.ins().jump(head, &[]);
                self.b.switch_to_block(head);
                if !std::mem::take(&mut self.counted) && !until {
                    self.round(*at);
                }
                self.loops.push((head, after));
                let place = self.b.srcloc();
                self.b.set_srcloc(SourceLoc::default());
                self.part(code);
                self.loops.pop();
                if self.loops.len() == self.left_at { self.left = None; }
                self.b.ins().jump(head, &[]);
                self.b.set_srcloc(place);
                self.b.switch_to_block(after);
            }
            Inst::Break => {
                self.b.ins().jump(self.loops.last().unwrap().1, &[]);
                self.dead();
            }
            Inst::Continue => {
                self.b.ins().jump(self.loops.last().unwrap().0, &[]);
                self.dead();
            }
            Inst::Return(rs) => {
                if let Some(out) = self.output {
                    let v = self.get(rs[0]);
                    self.b.ins().store(flags, v, out, 0);
                    self.b.ins().return_(&[]);
                } else {
                    let v: Vec<Value> = rs.iter().map(|&r| self.slot(r)).collect();
                    self.b.ins().return_(&v);
                }
                self.dead();
            }
        }
    }
    /// A small choice in a loop does the work of both arms and selects one result, if one test of its number
    /// shows that neither arm can fail. Otherwise only the chosen arm runs, with its checks where they were.
    fn guarded(&mut self, i: &Inst) -> bool {
        if self.loops.is_empty() || !self.guards || !choices::likely(i) {
            return false;
        }
        if self.choices.is_none() {
            self.choices = Facts::new(self.body);
        }
        let Some(choice) = self.choices.as_ref().and_then(|f| f.choice(i)) else { return false };
        if self.body.regs[choice.dst as usize] {
            return false;
        }
        let (fast, slow, after) = (self.b.create_block(), self.b.create_block(), self.b.create_block());
        let (x, low) = (self.get(choice.x), self.b.ins().iconst(I64, choice.low));
        let from = self.b.ins().isub(x, low);
        let width = self.b.ins().iconst(I64, choice.high.abs_diff(choice.low) as i64);
        let fits = self.b.ins().icmp(IntCC::UnsignedLessThanOrEqual, from, width);
        self.b.set_cold_block(slow);
        self.b.ins().brif(fits, fast, &[], slow, &[]);
        self.b.switch_to_block(fast);
        self.code(&choice.fast);
        let (test, yes, no) = (self.get(choice.test), self.get(choice.yes), self.get(choice.no));
        let one = self.b.ins().select(test, yes, no);
        self.set(choice.dst, one);
        self.b.ins().jump(after, &[]);
        self.b.switch_to_block(slow);
        // The same instructions again, this time with the branch and all checks.
        self.guards = false;
        self.inst(i, None);
        self.guards = true;
        self.b.ins().jump(after, &[]);
        self.b.switch_to_block(after);
        true
    }
    fn constant(&self, v: Value) -> Option<i64> {
        let dfg = &self.b.func.dfg;
        let made_by = dfg.value_def(dfg.resolve_aliases(v)).inst()?;
        let InstructionData::UnaryImm { opcode: Opcode::Iconst, imm } = dfg.insts[made_by] else { return None };
        Some(imm.bits())
    }
    /// The smaller or larger of `x` and a constant, without the branches that `fmin` and `fmax` need for NaN and
    /// the two zeros. One instruction of x86 and one choice of ARM give `x` when the two are equal or `x` is NaN.
    fn limit(&mut self, min: bool, x: Value, k: Value) -> Option<Value> {
        let dfg = &self.b.func.dfg;
        let made_by = dfg.value_def(dfg.resolve_aliases(k)).inst()?;
        let n = match dfg.insts[made_by] {
            InstructionData::UnaryIeee64 { opcode: Opcode::F64const, imm } => imm.as_f64(),
            InstructionData::UnaryIeee32 { opcode: Opcode::F32const, imm } => imm.as_f32() as f64,
            _ => return None,
        };
        // The smaller of 0 and -0 is -0, which `x` might not be.
        if n.is_nan() || min && n == 0.0 && n.is_sign_negative() {
            return None;
        }
        let test = if min { self.b.ins().fcmp(FloatCC::LessThan, k, x) } else { self.b.ins().fcmp(FloatCC::LessThan, x, k) };
        let v = self.b.ins().select(test, k, x);
        // The larger of -0 and 0 is 0, and -0 + 0 is, too. Any other number stays the same.
        Some(if !min && n == 0.0 && n.is_sign_positive() { self.b.ins().fadd(v, k) } else { v })
    }
    /// k, if `v` is known to be 2^k and k isn't 0.
    fn power(&self, v: Value) -> Option<u32> {
        let n = self.constant(v)?;
        (n > 1 && n.count_ones() == 1).then(|| n.trailing_zeros())
    }
    /// `a >> k` with a mask that takes away the k copies of the sign is one shift that brings in zeros.
    fn unsigned_shift(&mut self, a: Value, mask: Value) -> Option<Value> {
        let mask = self.constant(mask)? as u64;
        let dfg = &self.b.func.dfg;
        let made_by = dfg.value_def(dfg.resolve_aliases(a)).inst()?;
        let InstructionData::Binary { opcode: Opcode::Sshr, args: [x, by] } = dfg.insts[made_by] else { return None };
        let k = self.constant(by).filter(|k| (1..64).contains(k))?;
        (mask == u64::MAX >> k).then(|| self.b.ins().ushr_imm_u(x, k))
    }
    fn bin(&mut self, op: ir::Bin, a: Value, b: Value) -> Value {
        use ir::Bin::*;
        let power = self.power(b);
        if op == And {
            if let Some(v) = self.unsigned_shift(a, b) { return v; }
        }
        let low = op == And && self.constant(b) == Some(0xffff_ffff);
        if let FMin | FMax = op {
            for (x, k) in [(a, b), (b, a)] {
                if let Some(v) = self.limit(op == FMin, x, k) { return v; }
            }
        }
        if op == MulFast {
            // One addition of x and x * 2, 4 or 8 is faster than a multiplication, and wraps to the same bits.
            for (x, n) in [(a, b), (b, a)] {
                let Some(n @ (3 | 5 | 9)) = self.constant(n) else { continue };
                let more = self.b.ins().ishl_imm_u(x, (n - 1).trailing_zeros() as i64);
                return self.b.ins().iadd(x, more);
            }
        }
        let i = self.b.ins();
        let v = match op {
            Add | Sub | Mul => {
                let (r, over) = match op {
                    Add => i.sadd_overflow(a, b),
                    Sub => i.ssub_overflow(a, b),
                    _ => i.smul_overflow(a, b),
                };
                self.b.ins().trapnz(over, TrapCode::INTEGER_OVERFLOW);
                return r;
            }
            Div | DivFast | Rem | RemFast if power.is_some() => {
                let k = power.unwrap();
                // Rounds toward zero, as `sdiv` does: a negative number first needs 2^k - 1 more.
                let sign = self.b.ins().sshr_imm_u(a, 63);
                let more = self.b.ins().ushr_imm_u(sign, 64 - k as i64);
                let up = self.b.ins().iadd(a, more);
                if let Div | DivFast = op {
                    return self.b.ins().sshr_imm_u(up, k as i64);
                }
                let whole = self.b.ins().band_imm_s(up, -(1i64 << k));
                return self.b.ins().isub(a, whole);
            }
            Distance => {
                let any = i.icmp(IntCC::SignedGreaterThan, a, b);
                let n = self.b.ins().isub(a, b);
                let zero = self.b.ins().iconst(I64, 0);
                return self.b.ins().select(any, n, zero);
            }
            AddFast | AddWrap => return i.iadd(a, b),
            SubFast | SubWrap => return i.isub(a, b),
            MulFast | MulWrap => return i.imul(a, b),
            // The lowest half is a move, where the mask would be read from memory each time.
            And if low => {
                let half = i.ireduce(I32, a);
                return self.b.ins().uextend(I64, half);
            }
            And => return i.band(a, b),
            Or => return i.bor(a, b),
            Xor => return i.bxor(a, b),
            Left => return i.ishl(a, b),
            Right => return i.sshr(a, b),
            Div | DivFast => return i.sdiv(a, b),
            Rem => {
                // Signed remainder alone accepts MIN % -1. Division traps
                // there and at zero, and the product fits whenever it succeeds.
                let quotient = i.sdiv(a, b);
                let whole = self.b.ins().imul(quotient, b);
                return self.b.ins().isub(a, whole);
            }
            RemFast => return i.srem(a, b),
            FAdd => return i.fadd(a, b),
            FSub => return i.fsub(a, b),
            FMul => return i.fmul(a, b),
            FDiv => return i.fdiv(a, b),
            FMin => return i.fmin(a, b),
            FMax => return i.fmax(a, b),
            Eq => i.icmp(IntCC::Equal, a, b),
            Ne => i.icmp(IntCC::NotEqual, a, b),
            Lt => i.icmp(IntCC::SignedLessThan, a, b),
            Le => i.icmp(IntCC::SignedLessThanOrEqual, a, b),
            Gt => i.icmp(IntCC::SignedGreaterThan, a, b),
            Ge => i.icmp(IntCC::SignedGreaterThanOrEqual, a, b),
            FEq => i.fcmp(FloatCC::Equal, a, b),
            FNe => i.fcmp(FloatCC::NotEqual, a, b),
            FLt => i.fcmp(FloatCC::LessThan, a, b),
            FLe => i.fcmp(FloatCC::LessThanOrEqual, a, b),
            FGt => i.fcmp(FloatCC::GreaterThan, a, b),
            FGe => i.fcmp(FloatCC::GreaterThanOrEqual, a, b),
        };
        self.b.ins().uextend(I64, v)
    }
}

#[test]
fn pushed_index_requires_the_returned_list() {
    assert!(direct_pushes(&[Inst::If(0, vec![], vec![Inst::Break])]));
    assert!(!direct_pushes(&[Inst::If(0, vec![Inst::Continue], vec![])]));
    assert!(!direct_pushes(&[Inst::If(0, vec![Inst::Copy(1, 2)], vec![])]));
    let last = |r| Inst::Runtime(Some(4), "last", vec![r], NO_CALL);
    let save = || Inst::Copy(1, 3);
    let item = || Inst::KnownItem(5, 3, 4, 8);
    assert_eq!(pushed_index(3, &[last(3), item()]), Some((4, 0)));
    assert_eq!(pushed_index(3, &[last(1), item()]), None);
    assert_eq!(pushed_index(3, &[save(), last(3), item()]), Some((4, 1)));
    assert_eq!(pushed_index(3, &[save(), last(1), item()]), Some((4, 1)));
    assert_eq!(pushed_index(3, &[save(), last(3), Inst::KnownItem(5, 3, 4, 24)]), None);
    assert_eq!(pushed_index(3, &[save(), last(2), item()]), None);
    assert_eq!(pushed_index(3, &[Inst::Copy(3, 1), last(3), item()]), None);
    assert_eq!(pushed_index(3, &[save(), save(), last(3), item()]), None);
}

#[cfg(live)]
#[test]
fn pushed_index_survives_growth_and_detachment() {
    init_script();
    let mut project = crate::project::Project::open("", false);
    project.add("main", "function main(): int {
        let xs: int[] = []
        for (let i = 0; i < 64; i++) xs.push(i)
        let rows = [xs, xs]
        let other: int[] = []
        for (let i = 0; i < 4096; i++) {
            rows[0].push(i)
            other = [...other, i + 1]
        }
        return rows[0][4159] + rows[1].length + other[4095]
    }");
    project.checked(|p| {
        let main = crate::project::entry(p, "main").unwrap();
        SAVED_INDEX.set(0);
        let code = compile(p, &[main], &[], true, None);
        // Reservation removes the first push. The nested write and spread remain.
        assert_eq!(SAVED_INDEX.get(), 2);
        match code.run(code.func(main), &[], 0, 16384) {
            Outcome::Failed(why, _) => assert!(why.contains("ran out of memory"), "{why}"),
            _ => panic!("growth must respect the memory limit"),
        }
        assert!(matches!(code.run(code.func(main), &[], 0, 0), Outcome::Done(8255, 0)));
        code.free();
    }).unwrap();
}

#[cfg(live)]
#[test]
fn expand_only_small_fixed_loops() {
    let mut project = crate::project::Project::open("", false);
    project.add("loops", "
        function shifts(x: int): int {
            let h = 0
            for (let i = 0; i < 64; i += 8) h = (h ^ (x >> i & 255)) *% 31
            return h
        }
        function offsets(x: int): int {
            let h = 0
            const ds = [3, -2, 8, -7]
            for (const d of ds) if (d < x) h = h * 10 + d
            return h
        }
        function early(x: int): int {
            let h = 0
            for (let i = 0; i < 4; i++) { if (i == x) break; h += i }
            return h
        }
        function changing(x: int): int {
            let h = 0
            for (let i = 0; i < 4; i++) { if (i == x) i++; h += i }
            return h
        }
        function long(x: int): int {
            let h = x
            for (let i = 0; i < 9; i++) h ^= i
            return h
        }
        function varying(x: int): int {
            let h = 0
            for (let i = 0; i < x; i++) h += i
            return h
        }
        function overflow(x: int): int {
            let h = x
            for (let i = 9223372036854775802; i < 9223372036854775807; i += 2) h ^= i
            return h
        }");
    project.checked(|p| {
        for (name, turns) in [("shifts", 8), ("offsets", 4), ("early", 0), ("changing", 0), ("long", 0), ("varying", 0), ("overflow", 0)] {
            let i = crate::project::entry(p, name).unwrap();
            EXPANDED.set(0);
            compile(p, &[i], &[], false, None).free();
            assert_eq!(EXPANDED.get(), 0);
            compile(p, &[i], &[], true, None).free();
            assert_eq!(EXPANDED.get(), turns, "{name}");
        }
    }).unwrap();
    let mut s = crate::Script::part(&project, "shifts").unwrap();
    s.limit = 9;
    assert!(s.call("shifts", [(-1).into()]).err().unwrap().contains("too long"));
    s.limit = 10;
    let expected = (0..8).fold(0_i64, |h, _| (h ^ 255).wrapping_mul(31));
    assert_eq!(s.call("shifts", [(-1).into()]).unwrap().int(), expected);
    let s = crate::Script::part(&project, "offsets").unwrap();
    assert_eq!(s.call("offsets", [4.into()]).unwrap().int(), 273);
}
