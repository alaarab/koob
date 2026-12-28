//! A second implementation for frequently called loops. The JIT keeps
//! running while a single worker builds and publishes these functions.
use super::*;
use crate::cgen;
use cranelift_codegen::ir::AtomicRmwOp;
use std::fmt::Write;
use std::fs::File;
use std::io::{Read, Write as _};
use std::os::fd::{AsRawFd, FromRawFd};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, OnceLock, Weak};

const WARM: usize = 8;

pub(super) struct Binding {
    pub unit: Arc<Unit>,
    // Current function locations for step checks, in local call order.
    pub lines: Box<[i64]>,
}

pub(super) struct Unit {
    calls: AtomicUsize,
    entry: AtomicUsize,
    // A result may contain a literal or descriptor in this mapping. Every
    // version using the function keeps the mapping for its entire lifetime.
    library: OnceLock<Option<(Library, usize)>>,
    source: String,
}

impl Unit {
    pub(super) fn address(&self) -> Option<usize> {
        let address = self.entry.load(Ordering::Acquire);
        (address != 0).then_some(address)
    }

    fn build(&self) {
        // A failed compiler or loader leaves the original code in place.
        if let Some((_, entry)) = self.library.get_or_init(|| Library::build(&self.source)) {
            self.entry.store(*entry, Ordering::Release);
        }
    }

    /// The atomic load at function entry is the only synchronization once
    /// compiled. A call already in progress finishes on the original path.
    /// Returns true when we can omit the entire fallback on reload. The
    /// entry stays valid as long as this version holds the unit.
    pub(super) fn dispatch(&self, b: &mut FunctionBuilder, block: Block, run: *mut Run, lines: *const i64) -> bool {
        let flags = MemFlagsData::trusted();
        let (entry, fallback) = if let Some(entry) = self.address() {
            (b.ins().iconst(I64, entry as i64), None)
        } else {
            let address = b.ins().iconst(I64, self.entry.as_ptr() as i64);
            let entry = b.ins().atomic_load(I64, flags, address);
            let (ready, first) = (b.create_block(), b.create_block());
            b.ins().brif(entry, ready, &[], first, &[]);
            b.switch_to_block(ready);
            (entry, Some(first))
        };
        // Use the same slot convention as a built part, including several
        // results and floating-point parameters rounded by the callee.
        let args = b.block_params(block).to_vec();
        let results = b.func.signature.returns.clone();
        let bytes = 8 * (args.len() + results.len()).max(1) as u32;
        let slot = b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, bytes, 3));
        for (i, &arg) in args.iter().enumerate() {
            let arg = resize(b, arg, F64);
            b.ins().stack_store(I64, arg, slot, i as i32 * 8);
        }
        let from = b.ins().stack_addr(I64, slot, 0);
        let to = b.ins().iadd_imm_s(from, args.len() as i64 * 8);
        let heap = b.ins().iconst(I64, run as i64);
        let location = b.ins().iconst(I64, lines as i64);
        let mut signature = cranelift_codegen::ir::Signature::new(b.func.signature.call_conv);
        signature.params = vec![param(false); 4];
        let sig = b.import_signature(signature);
        b.ins().call_indirect(sig, entry, &[from, to, heap, location]);
        let values: Vec<_> = results.iter().enumerate().map(|(i, r)| {
            let kind = if r.value_type == F32 { F64 } else { r.value_type };
            let v = b.ins().stack_load(I64, kind, slot, (args.len() + i) as i32 * 8);
            resize(b, v, r.value_type)
        }).collect();
        b.ins().return_(&values);

        let Some(first) = fallback else { return true };
        b.switch_to_block(first);
        let counter = b.ins().iconst(I64, self.calls.as_ptr() as i64);
        let one = b.ins().iconst(I64, 1);
        let previous = b.ins().atomic_rmw(I64, flags, AtomicRmwOp::Add, counter, one);
        let signal = b.ins().icmp_imm_s(IntCC::Equal, previous, (WARM - 1) as i64);
        let (wake, start) = (b.create_block(), b.create_block());
        b.ins().brif(signal, wake, &[], start, &[]);
        b.set_cold_block(wake);
        b.switch_to_block(wake);
        // Inside the signal guard, use only an eventfd write. Never wait
        // on a Rust lock or allocate on the calling thread.
        let mut sig = cranelift_codegen::ir::Signature::new(b.func.signature.call_conv);
        let int = cranelift_codegen::ir::types::I32;
        sig.params = vec![AbiParam::new(int), param(false)];
        sig.returns.push(AbiParam::new(int));
        let sig = b.import_signature(sig);
        let fd = b.ins().iconst(int, WORK.as_ref().unwrap().as_raw_fd() as i64);
        let write = b.ins().iconst(I64, eventfd_write as *const () as i64);
        b.ins().call_indirect(sig, write, &[fd, one]);
        b.ins().jump(start, &[]);
        b.switch_to_block(start);
        false
    }
}

// Only weak references outside the code that can call the function. A
// rejected reload cannot invalidate the old version or pin a new one.
static CACHE: LazyLock<Mutex<HashMap<blake3::Hash, Weak<Unit>>>> = LazyLock::new(Default::default);
// A single event counter can wake the compiler for any number of units.
// Reading drains the counter. A concurrent eighth call will either appear
// in this scan or leave a notification for the next one.
static WORK: LazyLock<Option<File>> = LazyLock::new(|| {
    const EFD_CLOEXEC: i32 = 0x80000;
    let fd = unsafe { eventfd(0, EFD_CLOEXEC) };
    if fd < 0 { return None; }
    let file = unsafe { File::from_raw_fd(fd) };
    let mut reader = file.try_clone().ok()?;
    std::thread::Builder::new().name("live compiler".into()).spawn(move || {
        while reader.read_exact(&mut [0; 8]).is_ok() {
            let todo: Vec<_> = CACHE.lock().unwrap().values().filter(|weak| {
                weak.upgrade().is_some_and(|unit| unit.library.get().is_none()
                    && unit.calls.load(Ordering::Acquire) >= WARM)
            }).cloned().collect();
            for weak in todo {
                if let Some(unit) = weak.upgrade() { unit.build(); }
            }
        }
    }).ok()?;
    Some(file)
});

pub(super) fn prepare(p: &Program, funcs: &[usize], bodies: &[Body], calls: Option<&Calls>, lines: &[Option<i64>]) -> Vec<Option<Binding>> {
    let mut cache = CACHE.lock().unwrap();
    cache.retain(|_, unit| unit.strong_count() != 0);
    drop(cache);
    let indices: HashMap<_, _> = funcs.iter().enumerate().map(|(k, &f)| (f, k)).collect();
    bodies.iter().zip(funcs).enumerate().map(|(k, (body, &i))| {
        // Parallel loop bodies use a different calling convention.
        if i >= p.funcs.len() || body.params + body.returns.len() > 128 {
            return None;
        }
        let (mut loops, mut eligible) = (false, true);
        let mut group = vec![k];
        opt::each(&body.code, &mut |inst| match inst {
            Inst::Loop(..) => loops = true,
            // The command reconstructs inlined frames from JIT instruction
            // addresses. Keep those sites in the JIT for an exact trace.
            Inst::Runtime(_, _, _, site) if calls.is_some() && *site != NO_CALL => eligible = false,
            Inst::Bin(_, _, _, _, site) | Inst::Item(_, _, _, _, site)
                if matches!(calls.and_then(|c| c.sites.get(*site as usize)), Some(Site::Inside(..))) => eligible = false,
            Inst::Call(_, f, ..) if calls.is_none() && *f != i => {
                let next = indices[f];
                if !group.contains(&next) {
                    if group.len() < 9 { group.push(next); } else { eligible = false; }
                }
            }
            Inst::Call(..) | Inst::Given(..) | Inst::Cores { .. } => eligible = false,
            _ => {}
        });
        if !loops || !eligible { return None; }
        // A command handler may call a second helper for rare actions.
        // Collect leaves first, then reverse to put the driver at index 0.
        if group.len() > 1 {
            let mut helpers = vec![];
            for &j in &group[1..] {
                if !handler(j, &indices, bodies, &mut helpers, 2) { return None; }
            }
            group.truncate(1);
            group.extend(helpers.into_iter().rev());
        }
        let functions: Vec<_> = group.iter().map(|&j| (funcs[j], &bodies[j])).collect();
        let source = cgen::hot(p, &functions, calls.is_none());
        let lines = group.iter().map(|&j| lines[j].unwrap_or(-1)).collect();
        Some(Binding { unit: intern(source)?, lines })
    }).collect()
}

// Only add a function after all its callees. A cycle always reaches
// the depth limit. Keep the group small even with many shared callees.
fn handler(j: usize, indices: &HashMap<usize, usize>, bodies: &[Body], group: &mut Vec<usize>, depth: usize) -> bool {
    if depth == 0 { return false; }
    let b = &bodies[j];
    if b.params + b.returns.len() > 128 || opt::size(&b.code) > 256 { return false; }
    let mut ok = true;
    opt::each(&b.code, &mut |inst| match inst {
        Inst::Call(_, f, ..) if ok => ok = handler(indices[f], indices, bodies, group, depth - 1),
        Inst::Given(..) | Inst::Cores { .. } => ok = false,
        _ => {}
    });
    if !ok { return false; }
    if !group.contains(&j) {
        if group.len() == 8 { return false; }
        group.push(j);
    }
    true
}

#[test]
fn handlers_are_defined_once_before_their_callers() {
    let body = |calls: &[usize]| Body {
        params: 0, regs: vec![], origins: vec![], single: vec![], returns: vec![],
        code: calls.iter().map(|&i| Inst::Call(vec![], i, vec![], NO_CALL)).collect(),
    };
    let indices = HashMap::from([(10, 0), (20, 1), (30, 2)]);
    let mut bodies = [body(&[20, 20]), body(&[]), body(&[10])];
    let mut group = Vec::new();
    assert!(handler(0, &indices, &bodies, &mut group, 2));
    assert_eq!(group, [1, 0]);
    assert!(!handler(2, &indices, &bodies, &mut vec![], 2));
    bodies[1] = body(&[10]);
    assert!(!handler(0, &indices, &bodies, &mut vec![], 2));
}

fn intern(source: String) -> Option<Arc<Unit>> {
    // Includes callees, ABI, layouts, literals and any embedded location
    // numbers. Each version resolves them against its own map.
    let key = blake3::hash(source.as_bytes());
    let mut cache = CACHE.lock().unwrap();
    if let Some(unit) = cache.get(&key).and_then(Weak::upgrade) {
        return Some(unit);
    }
    let unit = Arc::new(Unit {
        calls: AtomicUsize::new(0), entry: AtomicUsize::new(0),
        library: OnceLock::new(), source,
    });
    WORK.as_ref()?;
    cache.insert(key, Arc::downgrade(&unit));
    Some(unit)
}

/// Link to the already loaded runtime. A second runtime would have its
/// own heap, failure guard and counters.
fn header() -> &'static str {
    static HEADER: OnceLock<String> = OnceLock::new();
    HEADER.get_or_init(|| {
        let mut bindings = String::new();
        for i in 0.. {
            let mut address = std::ptr::null();
            let name = unsafe { jit_symbol(i, &mut address) };
            if name.is_null() { break; }
            let name = unsafe { CStr::from_ptr(name) }.to_str().unwrap();
            writeln!(bindings, "#define {name} ((__typeof__(&{name}))(uintptr_t)UINT64_C({}))", address as usize).unwrap();
        }
        cgen::hot_header(&bindings)
    })
}

extern "C" {
    fn eventfd(initial: u32, flags: i32) -> i32;
    fn eventfd_write(fd: i32, value: u64) -> i32;
    fn memfd_create(name: *const c_char, flags: u32) -> i32;
    fn dlopen(path: *const c_char, flags: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> i32;
}

struct Library {
    handle: usize,
    // Keep the descriptor open. The loader identifies an already open
    // library by path, and a recycled descriptor would give the same path.
    _file: File,
}
impl Drop for Library {
    fn drop(&mut self) {
        unsafe { dlclose(self.handle as *mut c_void); }
    }
}
impl Library {
    fn build(source: &str) -> Option<(Self, usize)> {
        const MFD_CLOEXEC: u32 = 1;
        const RTLD_NOW: i32 = 2;
        let fd = unsafe { memfd_create(c"live".as_ptr(), MFD_CLOEXEC) };
        if fd < 0 { return None; }
        let file = unsafe { File::from_raw_fd(fd) };
        // This code only ever runs on this computer. The same instructions as in an executable, if it has them.
        #[cfg(target_arch = "x86_64")]
        let newer = is_x86_feature_detected!("sse4.2") && is_x86_feature_detected!("ssse3") && is_x86_feature_detected!("popcnt") && is_x86_feature_detected!("cmpxchg16b");
        #[cfg(not(target_arch = "x86_64"))]
        let newer = false;
        let mut child = Command::new(std::env::var_os("CLANG").unwrap_or_else(|| "clang".into()))
            .args(newer.then_some("-march=x86-64-v2"))
            .args(["-O3", "-std=gnu11", "-ffp-contract=off", "-fno-math-errno", "-fno-strict-aliasing",
                   "-fno-omit-frame-pointer", "-fPIC", "-shared", "-nostdlib", "-x", "c", "-", "-o", "/proc/self/fd/1"])
            .stdin(Stdio::piped()).stdout(file.try_clone().ok()?).stderr(if cfg!(test) { Stdio::inherit() } else { Stdio::null() }).spawn().ok()?;
        let mut input = child.stdin.take()?;
        let sent = input.write_all(header().as_bytes()).and_then(|_| input.write_all(source.as_bytes()));
        drop(input);
        if !child.wait().ok()?.success() || sent.is_err() { return None; }
        let path = std::ffi::CString::new(format!("/proc/self/fd/{}", file.as_raw_fd())).ok()?;
        let handle = unsafe { dlopen(path.as_ptr(), RTLD_NOW) };
        if handle.is_null() { return None; }
        let library = Library { handle: handle as usize, _file: file };
        let entry = unsafe { dlsym(handle, c"enter".as_ptr()) };
        (!entry.is_null()).then_some((library, entry as usize))
    }
}
