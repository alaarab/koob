//! Loads code into a program in Rust, such as a game engine, and runs it there.
//!
//! ```rust
//! # fn play() -> Result<(), String> {
//! use koob::Script;
//! let mut rules = Script::load("rules")?;
//! let mut world = rules.call("start", [])?;
//! loop {
//!     world = rules.call("update", [world, (1.0 / 60.0).into()])?;
//!     let x = world.get("players.0.x")?.float();
//!     if rules.reload()? {
//!         world = rules.adopt(&world)?;
//!     }
//! }
//! # }
//! ```
//!
//! A state is a plain value, so `world.clone()` is a snapshot. It costs nothing until one of
//! the two changes, and then only the lists that change are copied.
//!
//! Phones and browsers can't compile code while they run. There, and wherever a program should
//! be complete in itself, `build` makes the code a part of it, and `Script::built` takes the
//! place of `Script::load`. Everything else is the same, down to the last bit of each result.
use crate::built::{of_enum, within, About, Built, Wanted};
#[doc(hidden)]
pub use crate::built::Name;
use crate::layout::{layout, Cell, Slot, Ty};
use std::borrow::Cow;
use std::collections::HashMap;
use std::ffi::{c_char, CStr};
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, Once, Weak};
use std::time::SystemTime;
#[cfg(live)]
use {
    crate::check::Program,
    crate::hash,
    crate::jit,
    crate::project::{find, moved, reachable, roomy, settled, Project},
    crate::syntax::Names,
};

mod flat;
pub(crate) mod save;
mod rows;
pub use rows::{RowEntry, RowRule};
pub use flat::{names_of_cases, names_within, Args, Batch, Big, Bigs, Engine, Gives, Flat, List, Part, Quick, Rows, Sink, Source, Takes, UncheckedCase};
#[cfg(any(target_family = "wasm", windows))]
mod host;

/// A function that takes its arguments from an array, and leaves its result in another.
pub(crate) type Call = extern "C" fn(*const i64, *mut i64, *mut Run);

/// What compiled code uses of its heap. The runtime calls it the same, and has more after it.
#[repr(C)]
pub(crate) struct Run {
    pub steps: i64,
    pub stack_end: usize,
    given: *const i64,
    call: i64,
    pub place: i64,
}

/// What the runtime says about a call that failed.
#[repr(C)]
pub(crate) struct Report {
    pub loc: i64,
    pub trap: u64,
    reason: *const c_char,
    left: *const u8,
    right: *const u8,
    left_len: i64,
    right_len: i64,
    pub leaked: i64,
    pub value: i64,
}
impl Report {
    pub fn empty() -> Report {
        unsafe { std::mem::zeroed() }
    }
    pub fn why(&self) -> String {
        let mut why = unsafe { CStr::from_ptr(self.reason) }.to_string_lossy().into_owned();
        if !self.left.is_null() {
            let show = |p, n| {
                let s = unsafe { std::slice::from_raw_parts(p, n as usize) };
                String::from_utf8_lossy(s).into_owned()
            };
            why += &format!(": the left side is {}, and the right is {}", show(self.left, self.left_len), show(self.right, self.right_len));
        }
        why
    }
}

extern "C" {
    pub(crate) fn jit_call(f: Call, steps: i64, given: *const i64, args: *const i64, result: *mut i64, out: *mut Report) -> i32;
    #[cfg(host_jit)]
    pub(crate) fn jit_heap_limit(heap: *mut Run, bytes: usize);
    fn jit_heap() -> *mut Run;
    fn jit_heap_free(heap: *mut Run);
    fn jit_chars();
    fn jit_enter(heap: *mut Run) -> *mut Run;
    fn jit_text(s: *const u8, len: i64) -> i64;
    fn jit_list(desc: i64, len: i64) -> i64;
    fn jit_unique(x: i64, desc: i64) -> i64;
    fn jit_short() -> i32;
    fn jit_live() -> i64;
    fn jit_sweep();
    fn rt_retain(x: i64);
    fn rt_release(x: i64);
    fn rt_find_int(keys: i64, key: i64) -> i64;
    fn rt_find_text(keys: i64, key: i64) -> i64;
    fn jit_text_eq(x: i64, y: i64) -> i64;
    fn jit_list_eq(x: i64, y: i64) -> i64;
    fn rt_hash_int(h: i64, x: i64) -> i64;
    fn rt_hash_float(h: i64, x: f64) -> i64;
    fn jit_hash_text(h: i64, x: i64) -> i64;
    fn jit_hash_list(h: i64, x: i64, left: *mut i64) -> i64;
}

/// Where all values of a script are. It isn't safe to use from two threads at once, so everything
/// here that touches it holds its lock. Different scripts have nothing in common.
pub(crate) struct Heap {
    lock: Mutex<()>,
    pub(crate) run: *mut Run,
}
unsafe impl Send for Heap {}
unsafe impl Sync for Heap {}
/// The heaps that there are, for `Script::live`.
static HEAPS: Mutex<Vec<Weak<Heap>>> = Mutex::new(vec![]);

/// The runtime uses this heap on this thread until the end.
pub(crate) struct Locked<'a> {
    before: *mut Run,
    _lock: Option<MutexGuard<'a, ()>>,
}
impl Drop for Locked<'_> {
    fn drop(&mut self) {
        unsafe { jit_enter(self.before) };
    }
}
fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
/// Makes what all heaps share, before any code runs. After that it never changes.
pub(crate) fn shared() {
    static CHARS: Once = Once::new();
    CHARS.call_once(|| unsafe { jit_chars() });
}
impl Heap {
    pub(crate) fn new() -> Result<Arc<Heap>, String> {
        let mut all = locked(&HEAPS);
        shared();
        let run = unsafe { jit_heap() };
        if run.is_null() {
            return Err("ran out of memory".into());
        }
        let heap = Arc::new(Heap { lock: Mutex::new(()), run });
        all.retain(|h| h.strong_count() > 0);
        all.push(Arc::downgrade(&heap));
        Ok(heap)
    }
    pub(crate) fn lock(&self) -> Locked<'_> {
        // After a panic in the middle of a call, the values that are dropped on the way out belong to a heap that this thread has locked.
        if std::thread::panicking() {
            let before = unsafe { jit_enter(self.run) };
            if before == self.run {
                return Locked { before, _lock: None };
            }
            unsafe { jit_enter(before) };
        }
        let _lock = Some(locked(&self.lock));
        Locked { before: unsafe { jit_enter(self.run) }, _lock }
    }
}
impl Drop for Heap {
    fn drop(&mut self) {
        unsafe { jit_heap_free(self.run) };
    }
}

/// Memory for the runtime. Its blocks have sizes and places that are multiples of 64.
#[no_mangle]
unsafe extern "C" fn host_memory(size: usize) -> *mut u8 {
    std::alloc::Layout::from_size_align(size, 64).map_or(std::ptr::null_mut(), |l| std::alloc::alloc(l))
}
#[no_mangle]
unsafe extern "C" fn host_memory_back(at: *mut u8, size: usize) {
    std::alloc::dealloc(at, std::alloc::Layout::from_size_align_unchecked(size, 64));
}

/// `jit_text` and `jit_list` give an empty one if there is no memory, so that all slots stay valid. This has to come after
/// them, before the heap is unlocked.
fn enough() -> Result<(), String> {
    if unsafe { jit_short() } != 0 { Err("ran out of memory".into()) } else { Ok(()) }
}
/// The list, or a copy if something else holds it too. Without memory for that, nothing changes.
unsafe fn unique(x: i64, desc: i64) -> Result<i64, String> {
    let x = jit_unique(x, desc);
    enough().map(|_| x)
}
/// `==` and hashes can't give back an error. A panic lets go of all locks on its way.
fn walked<T>(x: T) -> T {
    enough().unwrap();
    x
}

/// Where an object's slots start, after its header.
const HEADER: usize = 32;
unsafe fn len_of(x: i64) -> usize {
    *(x as *const i64).add(1) as usize
}

/// Some slots in memory: an item of a list or a part of one, or what an `Object` holds.
#[derive(Clone)]
struct Place {
    at: *mut u8,
    /// How far each slot is from there, and how it is stored.
    cells: Arc<[(u32, Cell)]>,
    first: usize,
}

impl Place {
    /// Slots of 64 bits, one after another.
    fn new(slots: *const i64, count: usize) -> Place {
        Place { at: slots as *mut u8, cells: (0..count).map(|i| (8 * i as u32, Cell::Int)).collect(), first: 0 }
    }
    /// The part that starts `slots` further on.
    fn part(&self, slots: usize) -> Place {
        Place { first: self.first + slots, ..self.clone() }
    }
    unsafe fn get(&self, i: usize) -> i64 {
        let (from, cell) = self.cells[self.first + i];
        let at = self.at.add(from as usize);
        match cell {
            Cell::Int | Cell::Float => *(at as *const i64),
            Cell::Single => (*(at as *const f32) as f64).to_bits() as i64,
            Cell::Byte => *at as i64,
        }
    }
    unsafe fn set(&self, i: usize, x: i64) {
        let (from, cell) = self.cells[self.first + i];
        let at = self.at.add(from as usize);
        match cell {
            Cell::Int | Cell::Float => *(at as *mut i64) = x,
            Cell::Single => *(at as *mut f32) = f64::from_bits(x as u64) as f32,
            Cell::Byte => *at = x as u8,
        }
    }
    unsafe fn all(&self, count: usize) -> Vec<i64> {
        (0..count).map(|i| self.get(i)).collect()
    }
    unsafe fn set_all(&self, slots: &[i64]) {
        slots.iter().enumerate().for_each(|(i, &x)| self.set(i, x));
    }
}

pub(crate) struct Struct {
    pub name: String,
    /// The file that it is from, if the code comes from files: from its project's folder, and as errors show it, which
    /// built code doesn't know. Two files can have a type of the same name.
    pub home: [String; 2],
    pub identity: String,
    /// Name, type and first slot.
    pub fields: Vec<(String, Ty, usize)>,
    pub slots: Vec<Slot>,
}
pub(crate) struct Enum {
    pub name: String,
    pub home: [String; 2],
    pub identity: String,
    /// Each case's name and the storage type, first slot and boxing of each payload.
    pub cases: Vec<(String, Vec<(Ty, usize, bool)>)>,
    pub slots: Vec<Slot>,
}
impl Enum {
    fn find(&self, case: &str) -> Option<usize> {
        self.cases.iter().position(|c| c.0 == case)
    }
}
pub(crate) struct Function {
    pub call: Call,
    /// Each parameter's type, and whether the function takes it over.
    pub params: Vec<(Ty, bool)>,
    /// What it returns, if that is something, and then the new values of its `ref` parameters.
    pub gives: Vec<Ty>,
}

/// The machine code: in memory that `jit` made, or a part of this program.
enum Code {
    #[cfg(live)]
    Jit(jit::Code),
    Built(Built, Vec<(usize, u32)>),
}
impl Code {
    /// The address of a list type's description.
    fn desc(&self, list: u32) -> i64 {
        match self {
            #[cfg(live)]
            Code::Jit(c) => c.desc(list),
            Code::Built(b, _) => b.desc(list),
        }
    }
    /// The file and line where a call failed.
    fn place(&self, r: &Report) -> Option<(usize, u32)> {
        match self {
            #[cfg(live)]
            Code::Jit(c) => c.place(r),
            Code::Built(_, locs) => locs.get(r.loc as usize).copied(),
        }
    }
}

/// The same type and layout information drives live scripts and web saves.
struct Types {
    structs: Vec<Struct>,
    enums: Vec<Enum>,
    lists: Vec<Ty>,
    /// The types of each map's keys and values, and of the lists that hold them.
    maps: Vec<([Ty; 2], [u32; 2])>,
    single: bool,
}
impl Types {
    #[cfg(feature = "build")]
    fn new(p: &crate::check::Program, names: &crate::syntax::Names, files: [&[String]; 2]) -> Self {
        let name = |s| names.plain(s);
        Self {
            single: p.single,
            structs: p.types.structs.iter().zip(0..).map(|(s, i)| Struct {
                name: p.shown(s.name, crate::check::Global::Struct(i)),
                home: files.map(|f| crate::build::home(p, f, Ty::Struct(i))),
                identity: crate::build::identity(p, files[0], Ty::Struct(i)),
                fields: s.fields.iter().map(|f| (name(f.0), f.1, f.2)).collect(),
                slots: s.slots.to_vec(),
            }).collect(),
            enums: p.types.enums.iter().zip(0..).map(|(e, i)| Enum {
                name: p.shown(e.name, crate::check::Global::Enum(i)),
                home: files.map(|f| crate::build::home(p, f, Ty::Enum(i))),
                identity: crate::build::identity(p, files[0], Ty::Enum(i)),
                cases: e.cases.iter().map(|c| (name(c.name), c.fields.iter().zip(&c.boxed).map(|(&(t, at), &boxed)| (t, at, boxed)).collect())).collect(),
                slots: e.slots.to_vec(),
            }).collect(),
            maps: (0..p.types.map_count()).map(|m| (p.types.map(m).into(), p.types.map_lists(m))).collect(),
            lists: (0..p.types.list_count()).map(|l| p.types.item(l)).collect(),
        }
    }
    fn slots(&self, t: Ty) -> Cow<'_, [Slot]> {
        Cow::Borrowed(match t {
            Ty::Int => &[Slot::Int],
            Ty::Bool => &[Slot::Byte],
            Ty::Enum(e) => &self.enums[e as usize].slots,
            Ty::Float => &[Slot::Float],
            Ty::Text => &[Slot::Text],
            Ty::List(l) => return vec![Slot::List(l)].into(),
            Ty::Map(m) => return self.maps[m as usize].1.map(Slot::List).to_vec().into(),
            Ty::Struct(s) => &self.structs[s as usize].slots,
            Ty::Unit | Ty::Never | Ty::Empty => &[],
        })
    }
    fn count(&self, t: Ty) -> usize {
        match t {
            Ty::Struct(s) => self.structs[s as usize].slots.len(),
            Ty::Enum(e) => self.enums[e as usize].slots.len(),
            Ty::Map(_) => 2,
            Ty::Unit | Ty::Never | Ty::Empty => 0,
            _ => 1,
        }
    }
}
impl std::ops::Deref for Version {
    type Target = Types;
    fn deref(&self) -> &Types { &self.types }
}

/// One version of the code. Values keep the version that made them alive.
struct Version {
    /// Where the values of this version are, and nothing else.
    heap: Arc<Heap>,
    code: Option<Code>,
    types: Arc<Types>,
    functions: HashMap<String, Function>,
    /// The code refers to these by address.
    _engine: Engine,
    /// Code that is a part of this program finds them here.
    given: Vec<i64>,
}
// The compiled code never changes, and it only runs while the heap is locked.
unsafe impl Send for Version {}
unsafe impl Sync for Version {}

impl Drop for Version {
    fn drop(&mut self) {
        #[cfg(live)]
        if let Some(Code::Jit(c)) = self.code.take() {
            c.free();
        }
    }
}

impl Version {
    fn built(b: Built, engine: &Engine) -> Result<(Version, Vec<String>), String> {
        let a: About = b.about();
        let mut engine = engine.clone();
        let types = Arc::new(Types { structs: a.structs, enums: a.enums, lists: a.lists, maps: a.maps, single: a.single });
        let mut given = vec![];
        for w in &a.wanted {
            let ret = a.functions.get(&w.name).and_then(|f| f.gives.first()).copied();
            given.push(engine.find(w, &types, ret)?.ok_or_else(|| format!("the program around the code has to give it the function `{}`", w.name))?);
        }
        let v = Version {
            heap: Heap::new()?,
            code: Some(Code::Built(b, a.locs)),
            types,
            functions: a.functions,
            _engine: engine,
            given,
        };
        Ok((v, a.files))
    }
    #[cfg(live)]
    fn new(p: &Program, names: &Names, engine: &Engine, all: Vec<usize>, files: [&[String]; 2], hot: bool) -> Result<Version, String> {
        let heap = Heap::new()?;
        let mut engine = engine.clone();
        let types = Arc::new(Types::new(p, names, files));
        let code = jit::script(p, &all, engine.embed(p, names, heap.run, &types)?, hot);
        let functions = all.iter().enumerate().filter_map(|(k, &i)| {
            let entry = p.entry_name(i)?;
            let s = &p.signatures[i];
            let params = s.params.iter().map(|q| (q.1, q.2)).collect();
            Some((entry.to_string(), Function { call: code.call(k), params, gives: s.all() }))
        });
        Ok(Version {
            heap,
            _engine: engine,
            functions: functions.collect(),
            types,
            code: Some(Code::Jit(code)),
            given: vec![],
        })
    }
    fn code(&self) -> &Code {
        self.code.as_ref().unwrap()
    }
    /// What each slot of a type is called.
    fn paths(&self, t: Ty) -> Vec<Name> {
        match t {
            Ty::Struct(s) => self.structs[s as usize].fields.iter().flat_map(|f| within(&f.0, self.paths(f.1))).collect(),
            Ty::Enum(e) => {
                let cases = &self.enums[e as usize].cases;
                of_enum(cases.iter().map(|c| c.0.clone()).collect(), self.count(t), cases.iter().flat_map(|c| &c.1).map(|f| (f.1, self.paths(f.0))))
            }
            _ => vec![Name::default(); self.count(t)],
        }
    }
    /// The items of a list at `x` that holds values of type `item`.
    unsafe fn items(&self, x: i64, item: Ty) -> impl Fn(usize) -> Place {
        let l = layout(&self.slots(item), self.single);
        let cells: Arc<[_]> = l.cells.into();
        move |i| Place { at: ((x as usize + HEADER) as *mut u8).add(i * l.size as usize), cells: cells.clone(), first: 0 }
    }
    fn show(&self, t: Ty) -> String {
        match t {
            Ty::List(l) => format!("{}[]", self.show(self.lists[l as usize])),
            Ty::Map(m) => {
                let [k, v] = self.maps[m as usize].0;
                format!("Record<{}, {}>", self.show(k), self.show(v))
            }
            Ty::Struct(s) => self.structs[s as usize].name.clone(),
            Ty::Enum(e) => self.enums[e as usize].name.clone(),
            Ty::Unit => "nothing".into(),
            Ty::Int => "int".into(),
            Ty::Float => "number".into(),
            Ty::Bool => "boolean".into(),
            Ty::Text => "string".into(),
            Ty::Never | Ty::Empty => unreachable!(),
        }
    }
    /// A zeroed value or a partially migrated case can lack a required recursive child.
    /// Check inline fields here. Lists are checked when their items are made.
    unsafe fn complete(&self, t: Ty, at: Place) -> bool {
        match t {
            Ty::Struct(s) => self.structs[s as usize].fields.iter().all(|f| self.complete(f.1, at.part(f.2))),
            Ty::Enum(e) => self.enums[e as usize].cases[at.get(0) as usize].1.iter().all(|&(t, i, boxed)| {
                if boxed { len_of(at.get(i)) == 1 } else { self.complete(t, at.part(i)) }
            }),
            _ => true,
        }
    }
    fn default_slots(&self, t: Ty) -> Result<Vec<i64>, String> {
        let slots = self.empty(t);
        if !unsafe { self.complete(t, Place::new(slots.as_ptr(), slots.len())) } {
            return Err(format!("{} needs a value for a recursive case", self.show(t)));
        }
        Ok(slots)
    }
    /// What `[]`, 0, false and "" are for each type.
    fn empty(&self, t: Ty) -> Vec<i64> {
        self.slots(t).iter().map(|s| if s.is_ref() { unsafe { jit_text(std::ptr::null(), 0) } } else { 0 }).collect()
    }
}

/// A number, a truth value or a text, or a value of a type that the code defines.
#[derive(Clone, PartialEq)]
pub enum Value {
    Unit,
    Int(i64),
    Float(f64),
    Bool(bool),
    Text(String),
    /// Items for a list, on the way in. What the code returns is an `Object`.
    List(Vec<Value>),
    /// An enum's case and the values that it holds, on the way in. A `Text` also makes a
    /// case that holds nothing.
    Case(String, Vec<Value>),
    Object(Object),
}

/// A list, a struct or an enum's case, as the code made it. Clones share it until one changes.
pub struct Object {
    version: Arc<Version>,
    ty: Ty,
    slots: Vec<i64>,
}

impl From<i64> for Value {
    fn from(x: i64) -> Value {
        Value::Int(x)
    }
}
impl From<f64> for Value {
    fn from(x: f64) -> Value {
        Value::Float(x)
    }
}
impl From<f32> for Value {
    fn from(x: f32) -> Value {
        Value::Float(x as f64)
    }
}
impl From<bool> for Value {
    fn from(x: bool) -> Value {
        Value::Bool(x)
    }
}
impl From<&str> for Value {
    fn from(x: &str) -> Value {
        Value::Text(x.into())
    }
}
impl<T: Into<Value>> From<Vec<T>> for Value {
    fn from(x: Vec<T>) -> Value {
        Value::List(x.into_iter().map(Into::into).collect())
    }
}
impl From<Object> for Value {
    fn from(x: Object) -> Value {
        Value::Object(x)
    }
}

macro_rules! getter {
    ($name:ident, $case:ident, $t:ty) => {
        /// Panics if this is something else.
        pub fn $name(self) -> $t {
            match self {
                Value::$case(x) => x,
                other => panic!("expected {}, found {other:?}", stringify!($case)),
            }
        }
    };
}
impl Value {
    getter!(int, Int, i64);
    getter!(float, Float, f64);
    getter!(bool, Bool, bool);
    getter!(text, Text, String);
    getter!(object, Object, Object);

    /// Follows a path of field names and positions, such as `players.0.x`.
    pub fn get(&self, path: &str) -> Result<Value, String> {
        match self {
            _ if path.is_empty() => Ok(self.clone()),
            Value::Object(o) => o.get(path),
            _ => Err(format!("{self:?} has no `{path}`")),
        }
    }
    /// Changes what is at the end of a path. Clones of this value stay as they are.
    pub fn set(&mut self, path: &str, to: impl Into<Value>) -> Result<(), String> {
        match self {
            Value::Object(o) => o.set(path, to),
            _ => Err(format!("{self:?} has no `{path}`")),
        }
    }
    /// The same number that `hash` gives in the code. This visits every occurrence of
    /// shared data. Use `try_hash` to bound that work.
    pub fn hash(&self) -> i64 {
        self.hash_in(None).expect("this has no hash until the code has it")
    }
    /// The same hash with a work limit. Each slot and each eight bytes of text cost one.
    /// Returns None for inputs without a hash, or if that is more than the limit.
    pub fn try_hash(&self, limit: i64) -> Option<i64> {
        self.hash_in(Some(limit))
    }
    fn hash_in(&self, mut left: Option<i64>) -> Option<i64> {
        let charge = |left: &mut Option<i64>, n: usize| {
            if let Some(budget) = left {
                if *budget < n as i64 {
                    return None;
                }
                *budget -= n as i64;
            }
            Some(())
        };
        if !matches!(self, Value::Unit | Value::Object(_)) {
            charge(&mut left, 1)?;
        }
        Some(match self {
            Value::Unit => 0,
            Value::Int(x) => unsafe { rt_hash_int(0, *x) },
            Value::Bool(x) => unsafe { rt_hash_int(0, *x as i64) },
            Value::Float(x) => unsafe { rt_hash_float(0, *x) },
            // This looks like a text of the code, without being in a heap.
            Value::Text(s) => {
                charge(&mut left, s.len().div_ceil(8))?;
                let mut t = vec![0i64; HEADER / 8 + s.len().div_ceil(8)];
                (t[0], t[1]) = (-1, s.len() as i64);
                unsafe {
                    std::ptr::copy_nonoverlapping(s.as_ptr(), (t.as_mut_ptr() as *mut u8).add(HEADER), s.len());
                    jit_hash_text(0, t.as_ptr() as i64)
                }
            }
            Value::List(_) | Value::Case(..) => return None,
            // What a value holds never changes while it does, so this needs no lock.
            Value::Object(o) => {
                charge(&mut left, o.slots.len())?;
                let mut h = 0;
                for (k, &x) in o.version.slots(o.ty).iter().zip(&o.slots) {
                    unsafe {
                        match k {
                            Slot::Int | Slot::Byte => h = rt_hash_int(h, x),
                            Slot::Float => h = rt_hash_float(h, f64::from_bits(x as u64)),
                            Slot::Text => {
                                charge(&mut left, len_of(x).div_ceil(8))?;
                                h = jit_hash_text(h, x);
                            }
                            Slot::List(_) => {
                                h = walked(jit_hash_list(h, x, left.as_mut().map_or(std::ptr::null_mut(), |n| n)));
                                if left.is_some_and(|n| n < 0) {
                                    return None;
                                }
                            }
                        }
                    }
                }
                h
            }
        })
    }
}

/// These need the heap to be locked.
unsafe fn retain(kinds: &[Slot], slots: &[i64]) {
    for (_, &x) in kinds.iter().zip(slots).filter(|(k, _)| k.is_ref()) {
        rt_retain(x);
    }
}
unsafe fn release(kinds: &[Slot], slots: &[i64]) {
    for (_, &x) in kinds.iter().zip(slots).filter(|(k, _)| k.is_ref()) {
        rt_release(x);
    }
}
/// What a value in Rust refers to is counted a second time in the upper half of its count, so that
/// a call that failed can be cleaned up after. References of the code, and those of the functions
/// here while they work on something, only count once. Literals have counts below 0 and stay forever.
const HELD: i64 = 1 << 32;
#[inline]
unsafe fn hold(kinds: &[Slot], slots: &[i64]) {
    count_held(kinds, slots, HELD)
}
#[inline]
unsafe fn let_go(kinds: &[Slot], slots: &[i64]) {
    count_held(kinds, slots, -HELD)
}
#[inline]
unsafe fn count_held(kinds: &[Slot], slots: &[i64], by: i64) {
    for (_, &x) in kinds.iter().zip(slots).filter(|(k, _)| k.is_ref()) {
        let count = x as *mut i64;
        if *count >= 0 {
            *count += by;
        }
    }
}
unsafe fn text_of(x: i64) -> String {
    let bytes = std::slice::from_raw_parts((x as usize + HEADER) as *const u8, len_of(x));
    String::from_utf8_lossy(bytes).into_owned()
}

#[derive(Clone, Copy, PartialEq)]
enum Access {
    Read,
    CheckWrite,
    Write,
}

/// Only `change` supplies a writable root, from an exclusive borrow of the slots.
struct Lookup<'a> {
    version: &'a Version,
    ty: Ty,
    root: Place,
    access: Access,
}

impl Object {
    fn lookup(&self) -> Lookup<'_> {
        Lookup { version: &self.version, ty: self.ty, root: Place::new(self.slots.as_ptr(), self.slots.len()), access: Access::Read }
    }
    /// Takes over what the slots refer to.
    unsafe fn with(version: &Arc<Version>, ty: Ty, slots: Vec<i64>) -> Object {
        hold(&version.slots(ty), &slots);
        Object { version: version.clone(), ty, slots }
    }
    /// Gives the slots away, and leaves nothing to drop.
    unsafe fn into_slots(mut self) -> Vec<i64> {
        let slots = std::mem::take(&mut self.slots);
        let_go(&self.version.slots(self.ty), &slots);
        slots
    }
    /// Lets `f` change the slots, which only count once in the meantime. What nothing else refers
    /// to then has a count of 1, and can be changed in place.
    unsafe fn change<T>(&mut self, f: impl FnOnce(Lookup) -> T) -> T {
        let kinds = self.version.slots(self.ty);
        let_go(&kinds, &self.slots);
        let root = Place::new(self.slots.as_mut_ptr(), self.slots.len());
        let result = f(Lookup { version: &self.version, ty: self.ty, root, access: Access::Write });
        hold(&kinds, &self.slots);
        result
    }
    /// The name of its type.
    pub fn type_name(&self) -> String {
        self.version.show(self.ty)
    }
    /// How many items a list or a map has, and 0 for anything else.
    pub fn len(&self) -> usize {
        if let Ty::List(_) | Ty::Map(_) = self.ty { unsafe { len_of(self.slots[0]) } } else { 0 }
    }
    /// All items of a list at once, which is quicker than asking for each.
    pub fn items(&self) -> Vec<Value> {
        let Ty::List(l) = self.ty else { return vec![] };
        let _heap = self.version.heap.lock();
        let item = self.version.lists[l as usize];
        let count = self.version.count(item);
        unsafe {
            let at = self.version.items(self.slots[0], item);
            (0..len_of(self.slots[0])).map(|i| read(&self.version, item, &at(i).all(count))).collect()
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// The name of an enum's case, or "" for anything else.
    pub fn case(&self) -> &str {
        let Ty::Enum(e) = self.ty else { return "" };
        &self.version.enums[e as usize].cases[self.slots[0] as usize].0
    }
}

impl Lookup<'_> {
    /// Where a path leads: a type, and the place of its slots. "" leads to the value itself. On a write, every list
    /// on the way is made safe to change.
    unsafe fn find(&self, path: &str) -> Result<(Ty, Place), String> {
        let (v, access) = (self.version, self.access);
        let (mut ty, mut at) = (self.ty, self.root.clone());
        for part in path.split('.').filter(|_| !path.is_empty()) {
            match ty {
                Ty::Struct(s) => {
                    let s = &v.structs[s as usize];
                    let f = s.fields.iter().find(|f| f.0 == part).ok_or_else(|| format!("{} has no `{part}`", s.name))?;
                    (ty, at) = (f.1, at.part(f.2));
                }
                // A position leads to one of the values that the current case holds.
                Ty::Enum(e) => {
                    let (name, fields) = &v.enums[e as usize].cases[at.get(0) as usize];
                    let f = part.parse().ok().and_then(|i: usize| fields.get(i));
                    let f = f.ok_or_else(|| format!("`{name}` holds no value `{part}`"))?;
                    (ty, at) = (f.0, at.part(f.1));
                    if f.2 {
                        let Ty::List(l) = ty else { unreachable!() };
                        if access == Access::Write {
                            at.set(0, unique(at.get(0), v.code().desc(l))?);
                        }
                        ty = v.lists[l as usize];
                        at = v.items(at.get(0), ty)(0);
                    }
                }
                Ty::List(l) => {
                    let len = len_of(at.get(0));
                    let i = part.parse().ok().filter(|&i: &usize| i < len);
                    let i = i.ok_or_else(|| format!("there is no item `{part}` in a list of {len}"))?;
                    if access == Access::Write {
                        at.set(0, unique(at.get(0), v.code().desc(l))?);
                    }
                    ty = v.lists[l as usize];
                    at = v.items(at.get(0), ty)(i);
                }
                Ty::Map(m) => {
                    let ([key, item], lists) = v.maps[m as usize];
                    if let Some(k) = ["keys", "values"].iter().position(|&n| n == part) {
                        if access != Access::Read {
                            return Err(format!("the map's `{part}` list is read-only"));
                        }
                        (ty, at) = (Ty::List(lists[k]), at.part(k));
                        continue;
                    }
                    let i = match key {
                        Ty::Text => {
                            let t = jit_text(part.as_ptr(), part.len() as i64);
                            enough()?;
                            let i = rt_find_text(at.get(0), t);
                            rt_release(t);
                            i
                        }
                        Ty::Enum(e) => match v.enums[e as usize].find(part) {
                            Some(k) => rt_find_int(at.get(0), k as i64),
                            None => -1,
                        },
                        _ => part.parse().map_or(-1, |k| rt_find_int(at.get(0), k)),
                    };
                    if i < 0 {
                        return Err(format!("there is no key `{part}` in the map"));
                    }
                    let values = at.part(1);
                    if access == Access::Write {
                        values.set(0, unique(values.get(0), v.code().desc(lists[1]))?);
                    }
                    ty = item;
                    at = v.items(values.get(0), ty)(i as usize);
                }
                _ => return Err(format!("{} has no `{part}`", v.show(ty))),
            }
        }
        Ok((ty, at))
    }
}

impl Object {
    pub fn get(&self, path: &str) -> Result<Value, String> {
        let _heap = self.version.heap.lock();
        unsafe {
            let (ty, at) = self.lookup().find(path)?;
            Ok(read(&self.version, ty, &at.all(self.version.count(ty))))
        }
    }
    pub fn set(&mut self, path: &str, to: impl Into<Value>) -> Result<(), String> {
        let version = self.version.clone();
        // These go after the lock.
        let mut later = vec![];
        // This can be code that uses the heap too.
        let to = to.into();
        let _heap = version.heap.lock();
        unsafe {
            // The first search finds mistakes before anything is copied.
            let (ty, _) = Lookup { access: Access::CheckWrite, ..self.lookup() }.find(path)?;
            let new = lower(&version, ty, to, &mut later)?;
            self.change(|o| {
                let kinds = o.version.slots(ty);
                let (dest, at) = o.find(path).inspect_err(|_| release(&kinds, &new))?;
                assert_eq!(dest, ty);
                release(&kinds, &at.all(new.len()));
                at.set_all(&new);
                Ok(())
            })
        }
    }
}

/// Makes a value out of slots that stay where they are.
unsafe fn read(v: &Arc<Version>, ty: Ty, slots: &[i64]) -> Value {
    match ty {
        Ty::Int => Value::Int(slots[0]),
        Ty::Bool => Value::Bool(slots[0] != 0),
        Ty::Float => Value::Float(f64::from_bits(slots[0] as u64)),
        Ty::Text => Value::Text(text_of(slots[0])),
        Ty::Unit | Ty::Never | Ty::Empty => Value::Unit,
        _ => {
            retain(&v.slots(ty), slots);
            Value::Object(Object::with(v, ty, slots.to_vec()))
        }
    }
}
/// Numbers and booleans fit in one slot and hold no references.
fn scalar(v: &Version, ty: Ty, x: &Value) -> Option<i64> {
    Some(match (ty, x) {
        (Ty::Int, Value::Int(x)) => *x,
        (Ty::Bool, Value::Bool(x)) => *x as i64,
        (Ty::Float, Value::Float(x)) if v.single => (*x as f32 as f64).to_bits() as i64,
        (Ty::Float, Value::Float(x)) => x.to_bits() as i64,
        _ => return None,
    })
}
/// Turns a value into slots, which own what they refer to. The heap is locked. Objects from other
/// heaps, which are a mistake, go to `later`. Dropping them here would wait for their lock.
unsafe fn lower(v: &Arc<Version>, ty: Ty, x: Value, later: &mut Vec<Object>) -> Result<Vec<i64>, String> {
    let wrong = |found: &str| Err(format!("this has to be {}, not {found}", v.show(ty)));
    if let Some(n) = scalar(v, ty, &x) {
        return Ok(vec![n]);
    }
    Ok(vec![match (ty, x) {
        (Ty::Text, Value::Text(s)) => {
            let t = jit_text(s.as_ptr(), s.len() as i64);
            enough()?;
            t
        }
        (Ty::Enum(_), Value::Text(s)) => return lower(v, ty, Value::Case(s, vec![]), later),
        (Ty::Enum(e), Value::Case(s, mut items)) => {
            let e = &v.enums[e as usize];
            let Some(i) = e.find(&s).filter(|&i| e.cases[i].1.len() == items.len()) else {
                let n = items.len();
                items.into_iter().for_each(|x| forget(v, x, later));
                return wrong(&match n {
                    0 => s,
                    1 => format!("{s} with 1 value"),
                    _ => format!("{s} with {n} values"),
                });
            };
            let mut slots = v.empty(ty);
            slots[0] = i as i64;
            for (k, &(t, at, boxed)) in e.cases[i].1.iter().enumerate() {
                let field = std::mem::replace(&mut items[k], Value::Unit);
                let stored = if boxed { Value::List(vec![field]) } else { field };
                match lower(v, t, stored, later) {
                    Ok(x) => {
                        release(&v.slots(t), &slots[at..at + x.len()]);
                        slots[at..at + x.len()].copy_from_slice(&x);
                    }
                    Err(why) => {
                        items.into_iter().for_each(|x| forget(v, x, later));
                        release(&e.slots, &slots);
                        return Err(why);
                    }
                }
            }
            return Ok(slots);
        }
        (Ty::List(l), Value::List(items)) => {
            let item = v.lists[l as usize];
            let list = jit_list(v.code().desc(l), items.len() as i64);
            if let Err(why) = enough() {
                items.into_iter().for_each(|x| forget(v, x, later));
                return Err(why);
            }
            let at = v.items(list, item);
            let mut wrong = None;
            for (i, x) in items.into_iter().enumerate() {
                let slots = match (&wrong, x) {
                    (None, x) => lower(v, item, x, later).unwrap_or_else(|e| {
                        wrong = Some(e);
                        v.empty(item)
                    }),
                    // Dropping an object would lock the heap again.
                    (Some(_), x) => {
                        forget(v, x, later);
                        v.empty(item)
                    }
                };
                at(i).set_all(&slots);
            }
            if let Some(e) = wrong {
                rt_release(list);
                return Err(e);
            }
            list
        }
        (_, x @ (Value::List(_) | Value::Case(..))) => {
            let what = if matches!(x, Value::List(_)) { "a list" } else { "a case" };
            forget(v, x, later);
            return wrong(what);
        }
        (_, Value::Object(o)) => {
            if !Arc::ptr_eq(&o.version, v) {
                later.push(o);
                return Err("this value is from before a reload. Pass it through `adopt` first".into());
            }
            if o.ty != ty {
                let name = o.type_name();
                forget(v, Value::Object(o), later);
                return wrong(&name);
            }
            return Ok(o.into_slots());
        }
        (_, x) => return wrong(&format!("{x:?}")),
    }])
}
/// Drops a value while the heap of `v` is locked.
unsafe fn forget(v: &Arc<Version>, x: Value, later: &mut Vec<Object>) {
    match x {
        Value::Object(o) if Arc::ptr_eq(&o.version, v) => release(&v.slots(o.ty), &o.into_slots()),
        Value::Object(o) => later.push(o),
        Value::List(items) | Value::Case(_, items) => items.into_iter().for_each(|x| forget(v, x, later)),
        _ => {}
    }
}

impl Clone for Object {
    fn clone(&self) -> Object {
        let _heap = self.version.heap.lock();
        unsafe {
            retain(&self.version.slots(self.ty), &self.slots);
            Object::with(&self.version, self.ty, self.slots.clone())
        }
    }
}
impl Drop for Object {
    fn drop(&mut self) {
        // Slots that moved elsewhere leave this empty.
        if !self.slots.is_empty() {
            let _heap = self.version.heap.lock();
            let kinds = self.version.slots(self.ty);
            unsafe {
                let_go(&kinds, &self.slots);
                release(&kinds, &self.slots);
            }
        }
    }
}
impl PartialEq for Object {
    /// Values from different versions of the code are never equal.
    fn eq(&self, other: &Object) -> bool {
        if !Arc::ptr_eq(&self.version, &other.version) || self.ty != other.ty {
            return false;
        }
        let kinds = self.version.slots(self.ty);
        // Comparing lists looks at how many hold them, which another thread can change.
        let _heap = kinds.iter().any(|k| matches!(k, Slot::List(_))).then(|| self.version.heap.lock());
        kinds.iter().zip(self.slots.iter().zip(&other.slots)).all(|(k, (&a, &b))| unsafe {
                match k {
                    Slot::Int | Slot::Byte => a == b,
                    Slot::Float => f64::from_bits(a as u64) == f64::from_bits(b as u64),
                    Slot::Text => jit_text_eq(a, b) != 0,
                    Slot::List(_) => walked(jit_list_eq(a, b)) != 0,
                }
            })
    }
}

fn tuple(f: &mut fmt::Formatter, name: &str, items: impl Iterator<Item = Value>) -> fmt::Result {
    let mut d = f.debug_tuple(name);
    for x in items {
        d.field(&x);
    }
    d.finish()
}
impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Value::Unit => f.write_str("nothing"),
            Value::Int(x) => x.fmt(f),
            Value::Float(x) => x.fmt(f),
            Value::Bool(x) => x.fmt(f),
            Value::Text(x) => x.fmt(f),
            Value::List(x) => x.fmt(f),
            Value::Case(name, x) => tuple(f, name, x.iter().cloned()),
            Value::Object(x) => x.fmt(f),
        }
    }
}
impl fmt::Debug for Object {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let part = |path: &str| self.get(path).unwrap();
        match self.ty {
            Ty::Struct(s) => {
                let s = &self.version.structs[s as usize];
                let mut d = f.debug_struct(&s.name);
                for x in &s.fields {
                    d.field(&x.0, &part(&x.0));
                }
                d.finish()
            }
            Ty::List(_) => f.debug_list().entries(self.items()).finish(),
            Ty::Map(_) => {
                let (keys, values) = (part("keys").object(), part("values").object());
                f.debug_map().entries(keys.items().into_iter().zip(values.items())).finish()
            }
            Ty::Enum(e) => {
                let (name, fields) = &self.version.enums[e as usize].cases[self.slots[0] as usize];
                tuple(f, name, (0..fields.len()).map(|i| part(&i.to_string())))
            }
            _ => unreachable!(),
        }
    }
}

/// A program that is loaded and ready to be called. Each has memory of its own, so several can run
/// at once, each on its own thread. Calls to the same one wait for each other.
pub struct Script {
    /// Where the code came from, if it can be loaded again.
    #[cfg_attr(not(live), allow(dead_code))]
    path: Option<PathBuf>,
    version: Arc<Version>,
    /// How many steps one `call` may take before it fails. Calls, loop rounds and bulk
    /// work such as formatting values, hashing and sorting count towards this limit.
    pub limit: i64,
    stamps: Vec<Stamp>,
    #[cfg_attr(not(live), allow(dead_code))]
    engine: Engine,
    #[cfg_attr(not(live), allow(dead_code))]
    restricted: bool,
    /// The files that the code is from and that aren't at `path`.
    #[cfg_attr(not(live), allow(dead_code))]
    more: Vec<PathBuf>,
}

/// Says why a call failed, and where, and frees what it left behind. The heap is locked.
fn failure(v: &Version, files: &[Stamp], report: Report) -> String {
    let why = why(v, files, report);
    unsafe { jit_sweep() };
    why
}
fn why(v: &Version, files: &[Stamp], report: Report) -> String {
    let why = report.why();
    match v.code().place(&report).and_then(|(f, line)| Some((files.get(f.checked_sub(1)?)?, line))) {
        Some((file, line)) => format!("{}:{line}: {why}", file.path.display()),
        None => why,
    }
}
/// What a file was like when it was read.
#[derive(Clone)]
struct Stamp {
    path: PathBuf,
    time: SystemTime,
    #[cfg_attr(not(live), allow(dead_code))]
    moved: (i64, i64),
    size: u64,
    /// The hash of what it holds, if another save could still have the same time.
    #[cfg_attr(not(live), allow(dead_code))]
    content: Option<[u8; 32]>,
}
impl Stamp {
    /// For code that isn't loaded again.
    fn fixed(path: String) -> Stamp {
        Stamp { path: path.into(), time: SystemTime::UNIX_EPOCH, moved: (0, 0), size: 0, content: None }
    }
    /// Whether this is still what the file holds, if `new` is what it is like now.
    #[cfg(live)]
    fn holds(&self, new: &Stamp) -> bool {
        let same = (&self.path, self.time, self.moved, self.size) == (&new.path, new.time, new.moved, new.size);
        same && self.content.is_none_or(|c| new.content.or_else(|| content(&new.path).ok()) == Some(c))
    }
}
#[cfg(live)]
fn content(path: &PathBuf) -> std::io::Result<[u8; 32]> {
    Ok(*blake3::hash(&std::fs::read(path)?).as_bytes())
}
#[cfg(live)]
/// `more` is what the files there import from somewhere else.
fn stamps(path: &PathBuf, more: &[PathBuf]) -> Result<Vec<Stamp>, String> {
    let stamp = |path: PathBuf| -> std::io::Result<Stamp> {
        let m = std::fs::metadata(&path)?;
        let time = m.modified()?;
        let content = if settled(time) { None } else { Some(content(&path)?) };
        Ok(Stamp { path, time, moved: moved(&m), size: m.len(), content })
    };
    let read = || -> std::io::Result<Vec<_>> {
        let mut files = vec![];
        find(path, &mut files)?;
        files.sort();
        files.extend(more.iter().filter(|f| f.is_file()).cloned());
        files.into_iter().map(stamp).collect()
    };
    read().map_err(|e| format!("{}: {e}", path.display()))
}
/// The files that aren't at `path`. They are only known after the code was read, so what counts is
/// what was read, and not what they hold now.
#[cfg(live)]
fn outside(path: &PathBuf, more: &[(PathBuf, [u8; 32])]) -> Result<Vec<Stamp>, String> {
    let paths: Vec<PathBuf> = more.iter().map(|m| m.0.clone()).collect();
    let all = stamps(path, &paths)?.into_iter();
    Ok(all.filter_map(|s| more.iter().find(|m| m.0 == s.path).map(|m| Stamp { content: Some(m.1), ..s })).collect())
}
#[cfg(live)]
/// The code, and the files that it is from which aren't at `path`.
fn compile(path: &PathBuf, engine: &Engine, restricted: bool) -> Result<(Arc<Version>, Vec<(PathBuf, [u8; 32])>), String> {
    jit::init_script();
    roomy(|| {
        let mut p = Project::open(&path.to_string_lossy(), false);
        p.refresh().map_err(|e| format!("{}: {e}", path.display()))?;
        let files = [p.inside(), p.file_names()];
        let mut version = None;
        p.checked(|program| {
            // Include private functions, unused generic definitions and imported files.
            // The prelude defines Math.random, which restricted scripts can't call.
            if restricted {
                let mut effects = 0;
                for (file, f) in program.funcs.iter() {
                    if *file != 0 {
                        effects |= f.uses;
                    }
                }
                for (file, g) in &program.generics {
                    if let (1.., crate::check::Generic::Func(f)) = (*file, g) {
                        effects |= f.uses;
                    }
                }
                for (_, test) in &program.tests {
                    effects |= test.uses;
                }
                if effects != 0 {
                    version = Some(Err(format!("restricted scripts cannot use {}", crate::syntax::effect_names(effects))));
                    return;
                }
            }
            let all = program.runtime_functions().filter(|&i| !restricted || program.funcs[i].1.uses == 0).collect();
            version = Some(Version::new(program, program.names, engine, all, [&files[0], &files[1]], !restricted));
        })?;
        Ok((Arc::new(version.unwrap()?), p.outside_read()))
    })
}

/// What `Script::limit` starts as.
pub(crate) const LIMIT: i64 = 100_000_000;

impl Script {
    /// Whether `load` works here. Phones and browsers don't let a program make code while it
    /// runs, and a program can leave the compiler out.
    pub const LIVE: bool = cfg!(live);

    /// Code that `build` made a part of this program. All functions with `declare` have to be in
    /// `engine`.
    ///
    /// ```rust
    /// // Pass the result of `koob::built!("rules")` to load.
    /// use koob::{Built, Engine, Script};
    ///
    /// fn load(code: Built) -> Result<Script, String> {
    ///     Script::built(code, Engine::default())
    /// }
    /// ```
    pub fn built(code: Built, engine: Engine) -> Result<Script, String> {
        let (version, files) = Version::built(code, &engine)?;
        let stamps = files.into_iter().map(Stamp::fixed).collect();
        Ok(Script { stamps, version: Arc::new(version), limit: LIMIT, path: None, engine, restricted: false, more: vec![] })
    }

    /// The functions whose names start with `space` in a program that is open already, with
    /// what they need. This can't be reloaded.
    #[cfg(live)]
    pub(crate) fn part(p: &Project, space: &str) -> Result<Script, String> {
        jit::init_script();
        let engine = Engine::default();
        let mut version = None;
        p.checked(|program| {
            let roots: Vec<usize> = program.runtime_functions().filter(|&i| program.names.get(program.funcs[i].1.name).starts_with(space)).collect();
            let funcs = reachable(&hash::hash(program).func_calls, roots.iter());
            version = Some(Version::new(program, program.names, &engine, funcs, [&p.inside(), &[]], false));
        })?;
        let stamps = p.file_names().into_iter().skip(1).map(Stamp::fixed).collect();
        Ok(Script { stamps, version: Arc::new(version.unwrap()?), limit: LIMIT, path: None, engine, restricted: false, more: vec![] })
    }
    /// How much of `limit` the last call took.
    /// After a failed check it can be less: loops count where they are left, and a failure leaves out that place.
    #[cfg(live)]
    pub(crate) fn taken(&self) -> i64 {
        self.limit - unsafe { (*self.version.heap.run).steps }
    }

    /// Compiles a trusted source file or folder. Scripts can access host files, input and the clock.
    /// The step limit cannot interrupt blocking host operations.
    pub fn load(path: impl Into<PathBuf>) -> Result<Script, String> {
        Script::load_with(path, Engine::default())
    }
    /// Compiles rules that declare no effects. Checks imports and later reloads too.
    /// This still runs native code in this process and imposes no memory limit.
    pub fn load_restricted(path: impl Into<PathBuf>) -> Result<Script, String> {
        Script::load_rules(path.into(), Engine::default(), true)
    }
    /// Like `load` for trusted code that calls functions in Rust.
    pub fn load_with(path: impl Into<PathBuf>, engine: Engine) -> Result<Script, String> {
        Script::load_rules(path.into(), engine, false)
    }
    fn load_rules(path: PathBuf, engine: Engine, restricted: bool) -> Result<Script, String> {
        #[cfg(live)]
        {
            // Before the files are read, so a change right after that is seen.
            let mut all = stamps(&path, &[])?;
            let (version, more) = compile(&path, &engine, restricted)?;
            all.extend(outside(&path, &more)?);
            let more = more.into_iter().map(|m| m.0).collect();
            return Ok(Script { stamps: all, version, limit: LIMIT, path: Some(path), engine, restricted, more });
        }
        #[cfg(not(live))]
        {
            let _ = restricted;
            drop(engine);
            Err(format!("{}: this program can only run code that was built into it", path.display()))
        }
    }

    /// Compiles again if a file has changed, and returns whether it did. Code that was built in
    /// never does. After an error the old code stays in use. Values that the old code made have to go through `adopt`.
    pub fn reload(&mut self) -> Result<bool, String> {
        Ok(self.reload_with(|_| Ok(()))?.is_some())
    }
    /// The same, but `check` can still refuse the new code, and the old code stays in use then.
    /// Build the next state and function bindings together here, for example by returning
    /// `Ok((next.adopt(&state)?, next.quick::<Value, Value>("step")?))`.
    /// A failed compile or check leaves the file stamps and dependencies alone too, so each call tries again, which takes as
    /// long as compiling. A game with a mistake in its rules should ask now and then, and not for every picture.
    pub fn reload_with<T>(&mut self, check: impl FnOnce(&Script) -> Result<T, String>) -> Result<Option<T>, String> {
        #[cfg(live)]
        if let Some(path) = &self.path {
            let mut new = stamps(path, &self.more)?;
            if new.len() == self.stamps.len() && self.stamps.iter().zip(&new).all(|(a, b)| a.holds(b)) {
                self.stamps = new;
                return Ok(None);
            }
            let (version, more) = compile(path, &self.engine, self.restricted)?;
            new.retain(|s| !self.more.contains(&s.path));
            new.extend(outside(path, &more)?);
            let candidate = Script {
                path: self.path.clone(), version, limit: self.limit, stamps: new,
                engine: self.engine.clone(), restricted: self.restricted,
                more: more.into_iter().map(|m| m.0).collect(),
            };
            let accepted = check(&candidate)?;
            *self = candidate;
            return Ok(Some(accepted));
        }
        drop(check);
        Ok(None)
    }

    /// Calls a function. An argument that is moved in here can be changed in place, so a game
    /// that passes on its state copies nothing. To keep the old state, pass a clone.
    /// A function that returns nothing and has one `ref` parameter gives back its new value.
    /// Others with `ref` parameters give back more than one value, which only `quick` can take.
    pub fn call<const N: usize>(&self, name: &str, args: [Value; N]) -> Result<Value, String> {
        let v = &self.version;
        let f = v.functions.get(name).ok_or_else(|| format!("there is no function `{name}`"))?;
        if f.params.len() != N {
            return Err(format!("`{name}` takes {} arguments, not {N}", f.params.len()));
        }
        let ret = match f.gives[..] {
            [] => Ty::Unit,
            [t] => t,
            _ => return Err(format!("`{name}` gives back {} values, and only `quick` can take more than one", f.gives.len())),
        };
        // Small calls with no references need neither a vector per argument nor one for the result.
        // Leave mismatches to lower, which also knows how to dispose of objects from another heap.
        if N <= 8 && matches!(ret, Ty::Int | Ty::Float | Ty::Bool | Ty::Unit) {
            let mut slots = [0; N];
            let fits = args.iter().zip(&f.params).zip(&mut slots).all(|((x, &(ty, _)), slot)| {
                let Some(n) = scalar(v, ty, x) else { return false };
                *slot = n;
                true
            });
            if fits {
                let _heap = v.heap.lock();
                let mut out = [0];
                let mut report = Report::empty();
                if unsafe { jit_call(f.call, self.limit, v.given.as_ptr(), slots.as_ptr(), out.as_mut_ptr(), &mut report) } != 0 {
                    return Err(failure(v, &self.stamps, report));
                }
                return Ok(unsafe { read(v, ret, &out) });
            }
        }
        // These go after the lock.
        let mut later = vec![];
        let _heap = v.heap.lock();
        let mut slots = vec![];
        // What this has to let go of when the call is over.
        let mut held = vec![];
        let mut wrong = None;
        for (i, (x, &(ty, own))) in args.into_iter().zip(&f.params).enumerate() {
            match (&wrong, x) {
                // Dropping an object locks the heap, so nothing here may do that.
                (Some(_), x) => unsafe { forget(v, x, &mut later) },
                (None, x) => match unsafe { lower(v, ty, x, &mut later) } {
                    Ok(s) => {
                        if !own {
                            held.extend(v.slots(ty).iter().zip(&s).filter(|(k, _)| k.is_ref()).map(|(_, &x)| x));
                        }
                        slots.extend(s);
                    }
                    Err(e) => wrong = Some(format!("argument {} of `{name}`: {e}", i + 1)),
                },
            }
        }
        if let Some(e) = wrong {
            let kinds = f.params.iter().flat_map(|p| v.slots(p.0).into_owned()).collect::<Vec<_>>();
            unsafe { release(&kinds, &slots) };
            return Err(e);
        }
        let mut out = vec![0i64; v.count(ret)];
        let mut report = Report::empty();
        let failed = unsafe { jit_call(f.call, self.limit, v.given.as_ptr(), slots.as_ptr(), out.as_mut_ptr(), &mut report) } != 0;
        if failed {
            return Err(failure(v, &self.stamps, report));
        }
        held.iter().for_each(|&x| unsafe { rt_release(x) });
        Ok(match ret {
            Ty::List(_) | Ty::Map(_) | Ty::Struct(_) | Ty::Enum(_) => Value::Object(unsafe { Object::with(v, ret, out) }),
            _ => unsafe {
                let x = read(v, ret, &out);
                release(&v.slots(ret), &out);
                x
            },
        })
    }

    /// A file's own type takes precedence over the prelude. Never choose
    /// between two program files by the order in which they were loaded.
    fn type_index<'a>(name: &str, kind: &str, types: impl Iterator<Item = (&'a str, &'a str)>) -> Result<usize, String> {
        let mut library = None;
        let mut found = None;
        for (i, (given, home)) in types.enumerate() {
            if given != name {
                continue;
            }
            let file = home.trim_end();
            if file.is_empty() {
                library = Some(i);
            } else if let Some((_, first)) = found {
                return Err(format!("`{name}` is in both {first} and {file}. Give one of them another name"));
            } else {
                found = Some((i, file));
            }
        }
        found.map(|f| f.0).or(library).ok_or_else(|| format!("there is no {kind} `{name}`"))
    }

    fn struct_index(&self, name: &str) -> Result<usize, String> {
        Self::type_index(name, "struct", self.version.structs.iter().map(|s| (s.name.as_str(), s.home[0].as_str())))
    }

    /// A value of a struct type in which every number is 0, and every text and list empty.
    /// Two program files that define this name are an error.
    pub fn make(&self, name: &str) -> Result<Value, String> {
        let ty = Ty::Struct(self.struct_index(name)? as u32);
        let _heap = self.version.heap.lock();
        Ok(Value::Object(unsafe { Object::with(&self.version, ty, self.version.default_slots(ty)?) }))
    }

    /// Carries a value over from an earlier version of the code. Fields are matched by name.
    /// A new one, or one whose type changed, starts as 0, "" or an empty list.
    pub fn adopt(&self, old: &Value) -> Result<Value, String> {
        self.adopt_into(old, None)
    }
    /// The same, but a new field starts as what `base` has there, such as a fresh state. This doesn't reach into
    /// lists, where nobody knows which item of `base` is meant.
    pub fn adopt_into(&self, old: &Value, base: Option<Value>) -> Result<Value, String> {
        let all = |items: &[Value]| items.iter().map(|x| self.adopt(x)).collect::<Result<Vec<_>, _>>();
        let o = match old {
            Value::Object(o) => o,
            Value::List(items) => return Ok(Value::List(all(items)?)),
            Value::Case(name, items) => {
                let mut bases = match base {
                    Some(Value::Case(other, bases)) if other == *name => bases,
                    Some(Value::Object(o)) if o.case() == name => {
                        let base = Value::Object(o);
                        (0..items.len()).map_while(|i| base.get(&i.to_string()).ok()).collect()
                    }
                    _ => vec![],
                }.into_iter();
                return Ok(Value::Case(name.clone(), items.iter().map(|x| self.adopt_into(x, bases.next())).collect::<Result<_, _>>()?));
            }
            _ => return Ok(old.clone()),
        };
        if Arc::ptr_eq(&o.version, &self.version) {
            return Ok(old.clone());
        }
        let (from, to) = (&*o.version, &*self.version);
        let ty = to.like(from, o.ty).ok_or_else(|| format!("there is no {} any more", o.type_name()))?;
        let mut later = vec![];
        // Always in the same order, so that two threads can't wait for each other.
        let old_first = Arc::as_ptr(&from.heap) < Arc::as_ptr(&to.heap);
        let _old = old_first.then(|| locked(&from.heap.lock));
        let _heap = to.heap.lock();
        let _old = (!old_first).then(|| locked(&from.heap.lock));
        let mut slots = match base {
            None => to.empty(ty),
            Some(x) => unsafe { lower(&self.version, ty, x, &mut later)? },
        };
        unsafe {
            let dest = Place::new(slots.as_mut_ptr(), slots.len());
            let complete = carry(from, o.ty, Place::new(o.slots.as_ptr(), o.slots.len()), to, ty, dest);
            if let Err(why) = enough().and_then(|_| if complete { Ok(()) } else { Err("a recursive case is missing its child after reload".into()) }) {
                release(&to.slots(ty), &slots);
                return Err(why);
            }
            Ok(Value::Object(Object::with(&self.version, ty, slots)))
        }
    }

    /// How many lists and texts are in memory now, in all scripts together.
    pub fn live() -> i64 {
        let all: Vec<_> = locked(&HEAPS).iter().filter_map(Weak::upgrade).collect();
        all.iter().map(|h| {
            let _heap = h.lock();
            unsafe { jit_live() }
        }).sum()
    }
}

impl Version {
    /// A name can stay the same when an enum becomes a struct, also inside a list or map.
    fn compatible(&self, t: Ty, other: &Version, u: Ty) -> bool {
        match (t, u) {
            (Ty::Struct(_), Ty::Struct(_)) | (Ty::Enum(_), Ty::Enum(_)) => self.same(t, other, u),
            (Ty::List(x), Ty::List(y)) => self.compatible(self.lists[x as usize], other, other.lists[y as usize]),
            (Ty::Map(x), Ty::Map(y)) => self.maps[x as usize].0.into_iter().zip(other.maps[y as usize].0)
                .all(|(k, l)| self.compatible(k, other, l)),
            _ => t == u,
        }
    }
    /// Whether two structs or two enums are the same one. If files have types of the same name, those from the same file are.
    /// One on each side that is left over then counts as moved to another file. So a new type can also take the place of an
    /// old one that is gone and had its name.
    fn same(&self, t: Ty, other: &Version, u: Ty) -> bool {
        fn of(v: &Version, t: Ty) -> (&str, &[String; 2]) {
            match t {
                Ty::Struct(s) => (&v.structs[s as usize].name, &v.structs[s as usize].home),
                Ty::Enum(e) => (&v.enums[e as usize].name, &v.enums[e as usize].home),
                _ => unreachable!(),
            }
        }
        let ((name, home), (other_name, other_home)) = (of(self, t), of(other, u));
        if name != other_name {
            return false;
        }
        let all = |v: &Version| -> Vec<[String; 2]> {
            match t {
                Ty::Struct(_) => v.structs.iter().filter(|s| s.name == name).map(|s| s.home.clone()).collect(),
                _ => v.enums.iter().filter(|e| e.name == name).map(|e| e.home.clone()).collect(),
            }
        };
        let (here, there) = (all(self), all(other));
        if here.len() == 1 && there.len() == 1 {
            return true;
        }
        // Two folders can hold the same file, and then its place says more than what it is called from there.
        let known = |all: &[[String; 2]], home: &str| !home.is_empty() && all.iter().any(|h| h[1] == home);
        let fits = |a: &[String; 2], b: &[String; 2]| {
            let i = (known(&here, &b[1]) || known(&there, &a[1])) as usize;
            a[i] == b[i]
        };
        let moved = |a: &[String; 2], b: &[String; 2]| {
            let (mut new, mut old) = (here.iter().filter(|h| !there.iter().any(|t| fits(h, t))), there.iter().filter(|t| !here.iter().any(|h| fits(h, t))));
            new.next() == Some(a) && old.next() == Some(b) && new.next().is_none() && old.next().is_none()
        };
        fits(home, other_home) || moved(home, other_home)
    }
    /// This version's type with the same name and kind as another version's.
    fn like(&self, other: &Version, t: Ty) -> Option<Ty> {
        match t {
            Ty::Struct(_) => (0..self.structs.len() as u32).map(Ty::Struct).find(|&s| self.same(s, other, t)),
            Ty::Enum(_) => (0..self.enums.len() as u32).map(Ty::Enum).find(|&e| self.same(e, other, t)),
            Ty::List(_) => (0..self.lists.len() as u32).map(Ty::List).find(|&l| self.compatible(l, other, t)),
            Ty::Map(_) => (0..self.maps.len() as u32).map(Ty::Map).find(|&m| self.compatible(m, other, t)),
            _ => Some(t),
        }
    }
}

/// Only the fields stored side by side have bounded depth. Every recursive
/// child is in a list, including a boxed case with its own defaults.
enum Pending {
    List(Ty, i64, Ty, i64),
    Value(Ty, Place, Ty, Place),
}

unsafe fn carry(a: &Version, ta: Ty, from: Place, b: &Version, tb: Ty, to: Place) -> bool {
    let mut copied = HashMap::new();
    let mut pending = vec![Pending::Value(ta, from, tb, to)];
    let mut complete = true;
    // Finish even after a missing child. All lists must be initialized before
    // the destination can be released. Check each item's inline fields once.
    while let Some(next) = pending.pop() {
        match next {
            Pending::Value(x, old, item, new) => {
                fill(&mut copied, &mut pending, a, x, old, b, item, new.clone());
                complete &= b.complete(item, new);
            }
            Pending::List(x, old, item, new) => {
                let (old_at, new_at) = (a.items(old, x), b.items(new, item));
                for i in 0..len_of(old) {
                    let at = new_at(i);
                    at.set_all(&b.empty(item));
                    fill(&mut copied, &mut pending, a, x, old_at(i), b, item, at.clone());
                    complete &= b.complete(item, at);
                }
            }
        }
    }
    complete
}

/// Fills in what it can at `to`. The first copy of a list or text stays owned by its
/// destination for the rest of adoption. Later occurrences only need another reference.
unsafe fn fill(copied: &mut HashMap<(i64, Ty, i64), i64>, pending: &mut Vec<Pending>, a: &Version, ta: Ty, from: Place, b: &Version, tb: Ty, to: Place) {
    if !a.compatible(ta, b, tb) {
        return;
    }
    if matches!(tb, Ty::List(_) | Ty::Text) {
        if let Some(&new) = copied.get(&(from.get(0), tb, 0)) {
            rt_retain(new);
            rt_release(to.get(0));
            to.set(0, new);
            return;
        }
    }
    match (ta, tb) {
        (Ty::Struct(x), Ty::Struct(y)) => {
            for (name, t, at) in &b.structs[y as usize].fields {
                if let Some(f) = a.structs[x as usize].fields.iter().find(|f| f.0 == *name) {
                    fill(copied, pending, a, f.1, from.part(f.2), b, *t, to.part(*at));
                }
            }
        }
        (Ty::List(x), Ty::List(y)) => {
            let (x, item) = (a.lists[x as usize], b.lists[y as usize]);
            let len = len_of(from.get(0));
            let new = jit_list(b.code().desc(y), len as i64);
            // It is also empty if there is no memory for it.
            if len_of(new) > 0 {
                pending.push(Pending::List(x, from.get(0), item, new));
            }
            rt_release(to.get(0));
            to.set(0, new);
            copied.insert((from.get(0), tb, 0), new);
        }
        // An enum whose cases moved would leave its keys out of order, so such a map starts empty.
        (Ty::Map(x), Ty::Map(y)) => {
            let ((from_key, x), (to_key, y)) = (a.maps[x as usize], b.maps[y as usize]);
            let cases = |v: &Version, t: Ty| if let Ty::Enum(e) = t { v.enums[e as usize].cases.iter().map(|c| c.0.clone()).collect() } else { vec![] };
            if cases(b, to_key[0]).starts_with(&cases(a, from_key[0])) {
                for k in 0..2 {
                    fill(copied, pending, a, Ty::List(x[k]), from.part(k), b, Ty::List(y[k]), to.part(k));
                }
            }
        }
        (Ty::Enum(x), Ty::Enum(y)) => {
            let (name, had) = &a.enums[x as usize].cases[from.get(0) as usize];
            let Some(i) = b.enums[y as usize].find(name) else { return };
            // With the same case, what is new in it starts as it already is.
            if to.get(0) != i as i64 {
                let kinds = b.slots(tb);
                release(&kinds, &to.all(kinds.len()));
                to.set_all(&b.empty(tb));
                to.set(0, i as i64);
            }
            for (f, t) in had.iter().zip(&b.enums[y as usize].cases[i].1) {
                match (f.0, t.0) {
                    // What holds itself is in a list of one, and a change of the code can make or end that.
                    (Ty::List(x), _) if f.2 && !t.2 => {
                        let x = a.lists[x as usize];
                        if len_of(from.get(f.1)) == 1 {
                            fill(copied, pending, a, x, a.items(from.get(f.1), x)(0), b, t.0, to.part(t.1));
                        }
                    }
                    (_, Ty::List(y)) if t.2 && (!f.2 || len_of(from.get(f.1)) == 1 && len_of(to.get(t.1)) == 1) => {
                        let item = b.lists[y as usize];
                        let (old, old_at) = match f.0 {
                            Ty::List(x) if f.2 => (a.lists[x as usize], a.items(from.get(f.1), a.lists[x as usize])(0)),
                            _ => (f.0, from.part(f.1)),
                        };
                        // What is shared stays shared if it has the same base.
                        let key = f.2.then(|| (from.get(f.1), t.0, to.get(t.1)));
                        if let Some(&new) = key.and_then(|k| copied.get(&k)) {
                            rt_retain(new);
                            rt_release(to.get(t.1));
                            to.set(t.1, new);
                            continue;
                        }
                        let new = jit_list(b.code().desc(y), 1);
                        if len_of(new) == 0 {
                            return;
                        }
                        let at = b.items(new, item)(0);
                        if len_of(to.get(t.1)) == 1 {
                            let (kinds, base) = (b.slots(item), b.items(to.get(t.1), item)(0));
                            let base = base.all(kinds.len());
                            retain(&kinds, &base);
                            at.set_all(&base);
                        } else {
                            at.set_all(&b.empty(item));
                        }
                        pending.push(Pending::Value(old, old_at, item, at));
                        if let Some(key) = key {
                            copied.insert(key, new);
                        }
                        rt_release(to.get(t.1));
                        to.set(t.1, new);
                    }
                    _ => fill(copied, pending, a, f.0, from.part(f.1), b, t.0, to.part(t.1)),
                }
            }
        }
        // A text may be a literal in the old code, so this makes a new one.
        (Ty::Text, Ty::Text) => {
            rt_release(to.get(0));
            let x = from.get(0);
            let new = jit_text((x as usize + HEADER) as *const u8, len_of(x) as i64);
            to.set(0, new);
            copied.insert((x, tb, 0), new);
        }
        (Ty::Float, Ty::Float) if b.single => to.set(0, (f64::from_bits(from.get(0) as u64) as f32 as f64).to_bits() as i64),
        (Ty::Int, Ty::Int) | (Ty::Bool, Ty::Bool) | (Ty::Float, Ty::Float) => to.set(0, from.get(0)),
        _ => {}
    }
}

#[cfg(all(live, test, target_os = "linux"))]
#[test]
fn hot_loop_survives_an_unrelated_save() {
    use std::time::{Duration, Instant};
    let file = std::env::temp_dir().join(format!("hot-{}.{}", std::process::id(), crate::NAME));
    let source = "function double(n: int): int { return n * 2 }
function sum(n: int): int {
  let result = 0
  for (let i = 0; i < 100; i++) result += double(i)
  return result % n
}\n";
    let promoted = |s: &Script| match s.version.code() {
        Code::Jit(code) => code.promoted(),
        _ => unreachable!(),
    };
    std::fs::write(&file, source).unwrap();
    let mut s = Script::load(&file).unwrap();
    let bound = s.quick::<i64, i64>("sum").unwrap();
    assert_eq!(bound.call(10001).unwrap(), 9900);
    let steps = s.taken();
    let error = bound.call(0).unwrap_err();
    assert!(error.contains(":5:"), "{error}");
    assert_eq!(promoted(&s), None);
    let deadline = Instant::now() + Duration::from_secs(10);
    for _ in 0..64 {
        assert_eq!(bound.call(10001).unwrap(), 9900);
    }
    while promoted(&s).is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    let entry = promoted(&s).expect("the repeated loop should be compiled in the background");
    assert_eq!(bound.call(10001).unwrap(), 9900);
    assert_eq!(s.taken(), steps);
    assert_eq!(bound.call(0).unwrap_err(), error);
    s.limit = steps - 1;
    assert!(s.call("sum", [10001.into()]).is_err());
    s.limit = steps;
    assert_eq!(s.call("sum", [10001.into()]).unwrap().int(), 9900);

    std::fs::write(&file, format!("\n{source}function other(): int {{ return 1 }}\n")).unwrap();
    assert!(s.reload().unwrap());
    assert_eq!(promoted(&s), Some(entry));
    assert!(s.call("sum", [0.into()]).unwrap_err().contains(":6:"));
    // New locations before the loop should not change its generated code.
    std::fs::write(&file, format!("function other(n: int): int {{\n  return n + 1\n}}\n{source}")).unwrap();
    assert!(s.reload().unwrap());
    assert_eq!(promoted(&s), Some(entry));
    assert!(s.call("sum", [0.into()]).unwrap_err().contains(":8:"));
    std::fs::write(&file, source.replace("n * 2", "n * 3")).unwrap();
    assert!(s.reload().unwrap());
    assert_eq!(promoted(&s), None);
    assert_eq!(s.call("sum", [20001.into()]).unwrap().int(), 14850);
    assert_eq!(bound.call(20001).unwrap(), 9900);
    std::fs::remove_file(file).unwrap();
}

#[cfg(all(live, test, target_os = "linux"))]
#[test]
fn promoted_lists_and_literals_outlive_their_code_changes() {
    use std::time::{Duration, Instant};
    let file = std::env::temp_dir().join(format!("hot-values-{}.{}", std::process::id(), crate::NAME));
    let source = r#"
const FLOAT_BITS = 32
type Row = { label: string, values: int[] }
type State = { rows: Row[], x: number }
function start(): State { return { rows: [{ label: "base", values: [1] }], x: 0.1 } }
function update(ref s: State, amount: number): number {
  for (let i = 0; i < 12; i++) {
    s.rows.push({ label: "added", values: [i] })
    s.rows[0].values[0] += 1
    s.x += amount
  }
  return s.x
}
"#;
    std::fs::write(&file, source).unwrap();
    let mut script = Script::load(&file).unwrap();
    let base = script.call("start", []).unwrap();
    let update = script.quick::<(Value, f64), (f64, Value)>("update").unwrap();
    let (cold, first) = update.call((base.clone(), 0.1)).unwrap();
    let steps = script.taken();
    let Code::Jit(code) = script.version.code() else { unreachable!() };
    let deadline = Instant::now() + Duration::from_secs(10);
    while code.promoted().is_none() && Instant::now() < deadline {
        let (n, _) = update.call((base.clone(), 0.1)).unwrap();
        assert_eq!(n.to_bits(), cold.to_bits());
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(code.promoted().is_some());
    let (hot, next) = update.call((base.clone(), 0.1)).unwrap();
    assert_eq!(steps, script.taken());
    assert_eq!(hot.to_bits(), cold.to_bits());
    assert_eq!(format!("{first:?}"), format!("{next:?}"));
    assert_eq!(base.get("rows.0.values.0").unwrap().int(), 1);
    assert_eq!(next.get("rows.0.values.0").unwrap().int(), 13);
    drop((first, base, update));
    std::fs::write(&file, source.replace("added", "other")).unwrap();
    assert!(script.reload_with(|_| Err::<(), _>("reject".into())).is_err());
    assert!(script.reload().unwrap());
    let adopted = script.adopt(&next).unwrap();
    drop(script);
    // Only the values now own their respective versions.
    assert_eq!(next.get("rows.12.label").unwrap().text(), "added");
    drop(next);
    assert_eq!(adopted.get("rows.12.label").unwrap().text(), "added");
    assert_eq!(adopted.get("rows.12.values.0").unwrap().int(), 11);
    std::fs::remove_file(file).unwrap();
}

#[cfg(all(live, test, target_os = "linux"))]
#[test]
fn promote_a_loop_with_a_separate_command_handler() {
    use std::time::{Duration, Instant};
    let file = std::env::temp_dir().join(format!("hot-call-{}.{}", std::process::id(), crate::NAME));
    // Both sides can return early, so the handler remains a separate call.
    let source = "function handle(ref count: int, step: int): boolean {
  if (step > 0) {
    if (step == 4) return false
  } else {
    if (step == 0) return false
  }
  count += step
  return true
}
function apply(n: int): int {
  let count = n
  for (let i = 0; i < 10; i++) handle(count, i)
  return count
}\n";
    std::fs::write(&file, source).unwrap();
    let mut s = Script::load(&file).unwrap();
    let apply = s.quick::<i64, i64>("apply").unwrap();
    assert_eq!(apply.call(1).unwrap(), 42);
    let steps = s.taken();
    let overflow = apply.call(i64::MAX).unwrap_err();
    assert!(overflow.contains(":7:"), "{overflow}");
    let budget = s.limit;
    s.limit = 2;
    let limited = s.call("apply", [1.into()]).unwrap_err();
    s.limit = budget;
    let Code::Jit(code) = s.version.code() else { unreachable!() };
    for _ in 0..32 { assert_eq!(apply.call(1).unwrap(), 42); }
    let deadline = Instant::now() + Duration::from_secs(5);
    while code.promoted().is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    let entry = code.promoted().expect("handler should compile with its caller");
    assert_eq!(apply.call(1).unwrap(), 42);
    assert_eq!(s.taken(), steps);
    assert_eq!(apply.call(i64::MAX).unwrap_err(), overflow);
    s.limit = 2;
    assert_eq!(s.call("apply", [1.into()]).unwrap_err(), limited);
    std::fs::write(&file, format!("function earlier(): int {{ return 1 }}\n{source}")).unwrap();
    assert!(s.reload().unwrap());
    let Code::Jit(code) = s.version.code() else { unreachable!() };
    assert_eq!(code.promoted(), Some(entry));
    assert!(s.call("apply", [i64::MAX.into()]).unwrap_err().contains("too long"));
    s.limit = steps;
    assert!(s.call("apply", [i64::MAX.into()]).unwrap_err().contains(":8:"));
    std::fs::write(&file, source.replace("step == 4", "step == 3")).unwrap();
    assert!(s.reload().unwrap());
    assert_eq!(s.call("apply", [1.into()]).unwrap().int(), 43);
    assert_eq!(apply.call(1).unwrap(), 42);
    std::fs::remove_file(file).unwrap();
}

/// Random changes of texts that lists, objects and other texts share. Who else holds a state, and
/// whether it was saved, restored or carried over to an edit, must not show in the steps, and
/// neither must the faster code that comes later.
#[cfg(all(live, test))]
#[test]
fn random_text_changes_take_the_same_steps_for_equal_states() {
    const CHANGES: [&str; 24] = [
        "w.a += T", "w.b += T", "w.a = w.b + T", "w.b = w.a", "w.a = T + w.a", "w.xs.push(w.a)", "w.xs.push(\"\")",
        "w.xs[k % w.xs.length] += T", "w.g[k % w.g.length][0] += T", "w.g.push(w.xs)", "w.xs = w.g[k % w.g.length]",
        "w.rows.push({ s: w.a, ts: w.xs })", "w.rows[k % w.rows.length].ts[0] += T", "w.rows[k % w.rows.length].s += T",
        "w.xs = w.xs.reverse()", "w.xs = [...w.xs.filter(x => x.length % 5 != 1), w.b].slice(0, 3)", "w = { ...w, b: w.b + T }",
        "old = w", "w = old", "let p = w.a; let q = w.b; swp(p, q); w.a = p; w.b = q", "extend(w.xs[0], T)", "w = passed(w, T)", "let t = w.a; t += T; t += T; w.b = t",
        "for (const x of w.xs) x += T",
    ];
    let file = std::env::temp_dir().join(format!("text-steps-{}.{}", std::process::id(), crate::NAME));
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut below = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    for program in 0..120 {
        let changes: String = (0..3 + below(8)).map(|_| {
            let one = CHANGES[below(CHANGES.len())].replace('T', ["\"x\"", "\"abc\".repeat(50)", "\"y\".repeat(256)", "`${k},`"][below(4)]);
            if below(3) == 0 { format!("    if (k % {} == 0) {{ {one} }}\n", 2 + below(3)) } else { format!("    {{ {one} }}\n") }
        }).collect();
        // With `w` in it from the start, no text in there would ever have only one holder.
        let start = ["start()", "start()", "w"][below(3)];
        let source = format!("type Row = {{ s: string, ts: string[] }}
type W = {{ a: string, b: string, xs: string[], g: string[][], rows: Row[] }}
function start(): W {{
  const a = \"start\".repeat(100)
  const xs = [a, a, \"\"]
  return {{ a, b: a, xs, g: [xs, xs], rows: [{{ s: a, ts: xs }}] }}
}}
function swp(ref s: string, ref k: string) {{ k = s; s += \"x\" }}
function extend(ref s: string, t: string) {{ s += t }}
function passed(w: W, t: string): W {{ w.xs[0] += t; return w }}
function change(w: W, rounds: int): W {{
  let old = {start}
  for (let k = 0; k < rounds; k++) {{
{changes}    if (w.xs.length == 0 || w.xs.length > 8) w.xs = [w.b]
    if (w.rows.length > 5) w.rows = w.rows.slice(3)
    if (w.g.length > 5) w.g = w.g.slice(3)
  }}
  return w
}}\n");
        std::fs::write(&file, &source).unwrap();
        let mut s = Script::load(&file).unwrap_or_else(|e| panic!("{e}\n{source}"));
        let change = |s: &Script, w: Value| {
            let next = s.call("change", [w, 7.into()]).unwrap_or_else(|e| panic!("{e}\n{source}"));
            (next.hash(), s.taken(), next)
        };
        let mut w = s.call("start", []).unwrap();
        for _ in 0..3 {
            let bytes = w.save().unwrap();
            let (hash, steps, next) = change(&s, w.clone());
            for (way, same) in [("restored", s.restore(&bytes).unwrap()), ("copied and alone", s.adopt(&w).unwrap())] {
                let (h, n, _) = change(&s, same);
                assert_eq!((h, n), (hash, steps), "{way}, program {program}:\n{source}");
            }
            let alone = std::mem::replace(&mut w, next);
            let (h, n, _) = change(&s, alone);
            assert_eq!((h, n), (hash, steps), "nothing else holds it, program {program}:\n{source}");
        }
        let (hash, steps, _) = change(&s, w.clone());
        std::fs::write(&file, format!("function other(): int {{ return 1 }}\n{source}")).unwrap();
        assert!(s.reload().unwrap());
        let mut edited = s.adopt(&w).unwrap();
        assert_eq!(change(&s, edited.clone()).1, steps, "after an edit, program {program}:\n{source}");
        // One in ten waits until its loop was compiled in the background.
        if program % 10 == 0 {
            for _ in 0..40 {
                let (h, n, _) = change(&s, edited.clone());
                assert_eq!((h, n), (hash, steps), "program {program}:\n{source}");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        edited = s.restore(&edited.save().unwrap()).unwrap();
        assert_eq!(change(&s, edited).1, steps, "saved after an edit, program {program}:\n{source}");
    }
    std::fs::remove_file(file).unwrap();
}

/// Loops that count their steps in a register say so too when none are left. What plays games by itself asks.
#[cfg(live)]
#[test]
fn a_loop_that_never_ends_took_every_step() {
    let file = std::env::temp_dir().join(format!("{}-endless-{}.{}", crate::NAME, std::process::id(), crate::NAME));
    std::fs::write(&file, "function one(n: int): int { let x = n; while (x != 0) x = x *% 3; return x }
function two(n: int): int { let x = n; while (x != 0) { let y = x; while (y != 0) y = y >> 1; x = x *% 3 }; return x }").unwrap();
    let mut s = Script::load(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    // The later rounds run what the background compiler made.
    for _ in 0..4 {
        for limit in [100, 101, 1000].repeat(30) {
            s.limit = limit;
            for name in ["one", "two"] {
                assert!(s.call(name, [1.into()]).unwrap_err().contains("too long"));
                assert_eq!(s.taken(), limit + 1, "{name}");
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// A short loop that is written out in full counts its rounds where the loop around it does.
#[cfg(live)]
#[test]
fn short_loops_inside_a_loop_take_all_their_steps() {
    let file = std::env::temp_dir().join(format!("{}-short-{}.{}", crate::NAME, std::process::id(), crate::NAME));
    std::fs::write(&file, "function bytes(n: int): int {
  let x = n
  let h = 0
  while (x != 0) {
    for (let i = 0; i < 64; i += 8) h = (h ^ (x >> i & 255)) *% 31
    x--
  }
  return h
}
function nested(n: int): int {
  let x = n
  let h = 0
  while (x != 0) {
    let y = 2
    while (y != 0) {
      for (let i = 0; i < 6; i += 2) h = h *% 31 + i
      y--
    }
    x--
  }
  return h
}").unwrap();
    let mut s = Script::load(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    // The call, and each round of each loop with the last test.
    let steps = [("bytes", 1 + 6 + 5 * 9), ("nested", 1 + 6 + 5 * (3 + 2 * 4))];
    // The later rounds run what the background compiler made.
    for _ in 0..4 {
        for (name, all) in steps.repeat(20) {
            s.limit = all;
            s.call(name, [5.into()]).unwrap();
            assert_eq!(s.taken(), all, "{name}");
            for less in [1, 2, 10, all - 1] {
                s.limit = all - less;
                assert!(s.call(name, [5.into()]).unwrap_err().contains("too long"), "{name} with {less} fewer");
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}
