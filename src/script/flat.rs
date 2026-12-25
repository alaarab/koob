//! Numbers and texts that go between Rust and the code many at a time, and functions in Rust
//! that the code can call.
use super::*;

/// What a value consists of: numbers and texts, one after another.
#[doc(hidden)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Part {
    Int,
    Float,
    /// A Bool, or which case an enum is.
    Byte,
    Text,
    List,
}
fn part(s: Slot) -> Part {
    match s {
        Slot::Int => Part::Int,
        Slot::Float => Part::Float,
        Slot::Byte => Part::Byte,
        Slot::Text => Part::Text,
        Slot::List(_) => Part::List,
    }
}

/// The next parts to read.
#[doc(hidden)]
pub struct Source<'a>(std::slice::Iter<'a, i64>);
/// Where the next part goes.
#[doc(hidden)]
pub struct Sink<'a>(std::slice::IterMut<'a, i64>);
impl Source<'_> {
    fn next(&mut self) -> i64 {
        *self.0.next().unwrap()
    }
}
impl Sink<'_> {
    fn next(&mut self, x: i64) {
        *self.0.next().unwrap() = x;
    }
}

/// A Rust type that fits a struct, or a part of one, by its order alone: `[f32; 3]` fits
/// `{ x: number, y: number, z: number }`, and so does `(f64, f64, f64)`.
pub trait Flat: Sized {
    #[doc(hidden)]
    fn parts(out: &mut Vec<Part>);
    /// The field that each part is, or nothing where Rust has no name for it.
    #[doc(hidden)]
    fn names(out: &mut Vec<String>) {
        out.resize(out.len() + parts::<Self>().len(), String::new());
    }
    #[doc(hidden)]
    fn take(from: &mut Source) -> Self;
    #[doc(hidden)]
    fn give(self, to: &mut Sink);
    /// What it is in memory, if that is nothing but one kind of number.
    #[doc(hidden)]
    fn cell() -> Option<Cell> {
        None
    }
}
macro_rules! number {
    ($t:ty, $part:ident, $cell:expr, $take:expr, $give:expr) => {
        impl Flat for $t {
            fn parts(out: &mut Vec<Part>) {
                out.push(Part::$part);
            }
            fn take(from: &mut Source) -> $t {
                $take(from.next())
            }
            fn give(self, to: &mut Sink) {
                to.next($give(self))
            }
            fn cell() -> Option<Cell> {
                $cell
            }
        }
    };
}
number!(i64, Int, Some(Cell::Int), |x| x, |x| x);
number!(f64, Float, Some(Cell::Float), |x| f64::from_bits(x as u64), |x: f64| x.to_bits() as i64);
number!(f32, Float, Some(Cell::Single), |x| f64::from_bits(x as u64) as f32, |x| (x as f64).to_bits() as i64);
number!(bool, Byte, None, |x| x != 0, |x| x as i64);
// These run while the heap is locked.
number!(String, Text, None, |x| unsafe { text_of(x) }, |x: String| unsafe { jit_text(x.as_ptr(), x.len() as i64) });

/// The number of an enum's case that holds nothing, counted from 0.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Case(pub u8);
number!(Case, Byte, None, |x| Case(x as u8), |x: Case| x.0 as i64);

impl Flat for () {
    fn parts(_: &mut Vec<Part>) {}
    fn take(_: &mut Source) {}
    fn give(self, _: &mut Sink) {}
}
impl<T: Flat, const N: usize> Flat for [T; N] {
    fn parts(out: &mut Vec<Part>) {
        (0..N).for_each(|_| T::parts(out));
    }
    fn names(out: &mut Vec<String>) {
        (0..N).for_each(|_| T::names(out));
    }
    fn take(from: &mut Source) -> Self {
        std::array::from_fn(|_| T::take(from))
    }
    fn give(self, to: &mut Sink) {
        self.into_iter().for_each(|x| x.give(to));
    }
    fn cell() -> Option<Cell> {
        T::cell()
    }
}
macro_rules! tuple {
    ($($t:ident $i:tt),*) => {
        impl<$($t: Flat),*> Flat for ($($t,)*) {
            fn parts(out: &mut Vec<Part>) {
                $($t::parts(out);)*
            }
            fn names(out: &mut Vec<String>) {
                $($t::names(out);)*
            }
            fn take(from: &mut Source) -> Self {
                ($($t::take(from),)*)
            }
            fn give(self, to: &mut Sink) {
                $(self.$i.give(to);)*
            }
        }
    };
}
tuple!(A 0);
tuple!(A 0, B 1);
tuple!(A 0, B 1, C 2);
tuple!(A 0, B 1, C 2, D 3);
tuple!(A 0, B 1, C 2, D 3, E 4);
tuple!(A 0, B 1, C 2, D 3, E 4, F 5);
tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6);
tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7);

/// Makes structs whose fields go to and from the code by order, as with a tuple, but where the
/// names have to be the same as well. So nothing can take the place of a field with the same type:
///
///     koob::fields! {
///         #[derive(Clone, Copy)]
///         pub struct Taken { pub taken: i64, pub left: i64 }
///     }
///     let take = rules.quick::<i64, Taken>("take")?;
///
/// A field can be another such struct. One in Rust can also be a part of one in the code.
#[macro_export]
macro_rules! fields {
    ($($(#[$about:meta])* $see:vis struct $name:ident { $($(#[$on:meta])* $open:vis $field:ident: $t:ty),+ $(,)? })+) => {$(
        $(#[$about])* $see struct $name { $($(#[$on])* $open $field: $t),+ }
        impl $crate::Flat for $name {
            fn parts(out: &mut Vec<$crate::Part>) {
                $(<$t as $crate::Flat>::parts(out);)+
            }
            fn names(out: &mut Vec<String>) {
                $($crate::names_within::<$t>(stringify!($field), out);)+
            }
            fn take(from: &mut $crate::Source) -> Self {
                $(let $field = <$t as $crate::Flat>::take(from);)+
                $name { $($field),+ }
            }
            fn give(self, to: &mut $crate::Sink) {
                $(<$t as $crate::Flat>::give(self.$field, to);)+
            }
        }
    )+};
}
#[doc(hidden)]
pub fn names_within<T: Flat>(field: &str, out: &mut Vec<String>) {
    out.extend(within(field.trim_start_matches("r#"), names::<T>()));
}
fn names<T: Flat>() -> Vec<String> {
    let mut v = vec![];
    T::names(&mut v);
    v
}
/// Says which field has another name in Rust than in the code. The types are the same.
fn other_name(code: &[String], rust: &[String]) -> Option<String> {
    let same = |c: &str, r: &str| r.is_empty() || c.strip_suffix(r).is_some_and(|c| c.is_empty() || c.ends_with('.'));
    let (c, r) = code.iter().zip(rust).find(|(c, r)| !same(c, r))?;
    Some(if c.is_empty() { format!("a value without a name where Rust has `{r}`") } else { format!("`{c}` where Rust has `{r}`") })
}

fn parts<T: Flat>() -> Vec<Part> {
    let mut v = vec![];
    T::parts(&mut v);
    v
}

// ---- Functions in Rust ----

type Run = Box<dyn Fn(&[i64], &mut [i64]) + Send + Sync>;
struct Given {
    name: String,
    params: Vec<Part>,
    ret: Vec<Part>,
    names: [Vec<String>; 2],
    run: Run,
}

/// Functions in Rust for the code to call. Each takes the place of one that the code has
/// under the same name with `declare` in front, as in
///
///     declare function raycast(from: Vec3, direction: Vec3): number { return -1 }
///
/// Tests, and everything else that runs without the Rust program, use what is written there.
#[derive(Clone, Default)]
pub struct Engine(Vec<Arc<Given>>);

impl Engine {
    /// Parameters come as one value, or as a tuple. What this returns goes by its order, as
    /// `Flat` says. The function must not use the `Script` that calls it, or a `Value` from
    /// there, because that isn't done with them. Scripts on several threads can call it at the same time.
    pub fn give<A: Flat, R: Flat>(&mut self, name: &str, f: impl Fn(A) -> R + Send + Sync + 'static) {
        let run: Run = Box::new(move |args, out| f(A::take(&mut Source(args.iter()))).give(&mut Sink(out.iter_mut())));
        self.0.retain(|g| g.name != name);
        self.0.push(Arc::new(Given { name: name.into(), params: parts::<A>(), ret: parts::<R>(), names: [names::<A>(), names::<R>()], run }));
    }

    /// The address of the function that takes this one's place, if there is one.
    pub(super) fn find(&self, w: &Wanted) -> Result<Option<i64>, String> {
        let Some(g) = self.0.iter().find(|g| g.name == w.name) else { return Ok(None) };
        let all = |s: &[Slot]| s.iter().map(|&s| part(s)).collect::<Vec<_>>();
        for (what, code, rust) in [("takes", all(&w.params), &g.params), ("returns", all(&w.ret), &g.ret)] {
            if code != *rust {
                return Err(format!("line {}: `{}` {what} {code:?} here, and {rust:?} in the program around it", w.line, g.name));
            }
        }
        for (what, code, rust) in [("takes", &w.names[0], &g.names[0]), ("returns", &w.names[1], &g.names[1])] {
            if let Some(other) = other_name(code, rust) {
                return Err(format!("line {}: `{}` {what} {other}", w.line, g.name));
            }
        }
        Ok(Some(&**g as *const Given as usize as i64))
    }
    /// The addresses of all that take another's place, by its number.
    #[cfg(live)]
    pub(super) fn embed(&self, p: &Program, names: &Names, run: *mut super::Run) -> Result<jit::Embed, String> {
        let mut given = HashMap::new();
        for (i, w) in crate::ir::wanted(p, names) {
            if let Some(at) = self.find(&w)? {
                given.insert(i, at);
            }
        }
        Ok(jit::Embed { run, given })
    }
}

/// Returns whether the function failed. A panic can't go through the code that called it.
#[no_mangle]
unsafe extern "C" fn given_call(f: i64, args: *const i64, result: *mut i64) -> i64 {
    let f = &*(f as usize as *const Given);
    let args = std::slice::from_raw_parts(args, f.params.len());
    let result = std::slice::from_raw_parts_mut(result, f.ret.len());
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (f.run)(args, result))).is_err() as i64
}

// ---- Whole lists ----

/// One field in all items of a list.
struct Column {
    /// The first item's slots.
    at: Place,
    kinds: Vec<Slot>,
    len: usize,
    /// How far it is from one item to the next.
    step: usize,
}

impl Column {
    /// How many bytes a `T` has, if the column's slots have the same bytes.
    fn same<T: Flat>(&self) -> Option<usize> {
        let (cell, cells) = (T::cell()?, &self.at.cells[self.at.first..][..self.kinds.len()]);
        let size = cell.size() as usize;
        let same = cells.iter().enumerate().all(|(k, c)| c.1 == cell && c.0 as usize == cells[0].0 as usize + k * size);
        (same && !cells.is_empty()).then_some(size * cells.len())
    }
    unsafe fn copy(&self, rust: *mut u8, bytes: usize, out: bool) {
        let at = self.at.at.add(self.at.cells[self.at.first].0 as usize);
        let one = |i: usize, bytes: usize| {
            let (code, rust) = (at.add(i * self.step), rust.add(i * bytes));
            if out { std::ptr::copy_nonoverlapping(code, rust, bytes) } else { std::ptr::copy_nonoverlapping(rust, code, bytes) }
        };
        if bytes == self.step {
            one(0, bytes * self.len);
        } else {
            (0..self.len).for_each(|i| one(i, bytes));
        }
    }
}

impl Object {
    /// Finds a list, and a field of its items. `field` can be "" for whole items.
    unsafe fn column<T: Flat>(&mut self, list: &str, field: &str, change: bool) -> Result<Column, String> {
        let (ty, at) = self.find(list, change)?;
        let v = &self.version;
        let Ty::List(l) = ty else { return Err(format!("`{list}` is {}, not a list", v.show(ty))) };
        if change {
            at.set(0, rt_unique(at.get(0), v.code().desc(l)));
        }
        let x = at.get(0);
        let mut ty = v.lists[l as usize];
        let step = layout(&v.slots(ty), v.single).size as usize;
        let mut at = v.items(x, ty)(0);
        for name in field.split('.').filter(|n| !n.is_empty()) {
            let s = if let Ty::Struct(s) = ty { &v.structs[s as usize].fields[..] } else { &[] };
            let f = s.iter().find(|f| f.0 == name).ok_or_else(|| format!("{} has no `{name}`", v.show(ty)))?;
            (ty, at) = (f.1, at.part(f.2));
        }
        let kinds = v.slots(ty);
        let (code, rust) = (kinds.iter().map(|&s| part(s)).collect::<Vec<_>>(), parts::<T>());
        if code != rust {
            return Err(format!("{} is {code:?}, not {rust:?}", v.show(ty)));
        }
        if let Some(other) = other_name(&v.paths(ty), &names::<T>()) {
            return Err(format!("{} has {other}", v.show(ty)));
        }
        Ok(Column { at, kinds, len: len_of(x), step })
    }
}

impl Value {
    fn list(&self) -> Result<&Object, String> {
        if let Value::Object(o) = self { Ok(o) } else { Err(format!("{self:?} holds no lists")) }
    }
    /// How many items the list or map at a path has.
    pub fn len_at(&self, path: &str) -> Result<usize, String> {
        let o = self.list()?;
        let _heap = o.version.heap.lock();
        unsafe {
            let (ty, at) = (*(o as *const Object as *mut Object)).find(path, false)?;
            if let Ty::List(_) | Ty::Map(_) = ty { Ok(len_of(at.get(0))) } else { Err(format!("`{path}` isn't a list")) }
        }
    }
    /// Reads one field of all items of a list. An empty field name stands for whole items.
    pub fn read<T: Flat>(&self, list: &str, field: &str) -> Result<Vec<T>, String> {
        let o = self.list()?;
        let _heap = o.version.heap.lock();
        unsafe {
            // Nothing changes without `change`.
            let c = (*(o as *const Object as *mut Object)).column::<T>(list, field, false)?;
            let mut out: Vec<T> = Vec::with_capacity(c.len);
            if let Some(bytes) = c.same::<T>().filter(|&b| b == size_of::<T>()) {
                c.copy(out.as_mut_ptr() as *mut u8, bytes, true);
                out.set_len(c.len);
                return Ok(out);
            }
            let (mut at, mut slots) = (c.at.clone(), vec![0; c.kinds.len()]);
            for _ in 0..c.len {
                slots.iter_mut().enumerate().for_each(|(k, x)| *x = at.get(k));
                out.push(T::take(&mut Source(slots.iter())));
                at.at = at.at.add(c.step);
            }
            Ok(out)
        }
    }
    /// Changes one field of all items of a list. If the field's name is empty, the items take
    /// the place of what the list had. Otherwise there has to be one for each item.
    pub fn write<T: Flat>(&mut self, list: &str, field: &str, items: Vec<T>) -> Result<(), String> {
        if field.is_empty() && self.len_at(list)? != items.len() {
            self.arrange(list, &vec![None; items.len()])?;
        }
        let Value::Object(o) = self else { return self.list().map(|_| ()) };
        let version = o.version.clone();
        let _heap = version.heap.lock();
        unsafe { o.change(|o| {
            let c = o.column::<T>(list, field, true)?;
            if c.len != items.len() {
                return Err(format!("`{list}` has {} items, not {}", c.len, items.len()));
            }
            if let Some(bytes) = c.same::<T>().filter(|&b| b == size_of::<T>()) {
                c.copy(items.as_ptr() as *mut u8, bytes, false);
                return Ok(());
            }
            let (mut at, mut slots) = (c.at.clone(), vec![0; c.kinds.len()]);
            for x in items {
                x.give(&mut Sink(slots.iter_mut()));
                if c.kinds.iter().any(|k| k.is_ref()) {
                    release(&c.kinds, &at.all(slots.len()));
                }
                at.set_all(&slots);
                at.at = at.at.add(c.step);
            }
            Ok(())
        }) }
    }
    /// Makes a new list out of an old one's items: which item goes in each place, or `None`
    /// for one in which every number is 0, and every text and list empty.
    pub fn arrange(&mut self, list: &str, rows: &[Option<usize>]) -> Result<(), String> {
        let Value::Object(o) = self else { return self.list().map(|_| ()) };
        let version = o.version.clone();
        let _heap = version.heap.lock();
        unsafe { o.change(|o| {
            let (ty, at) = o.find(list, true)?;
            let v = &o.version;
            let Ty::List(l) = ty else { return Err(format!("`{list}` is {}, not a list", v.show(ty))) };
            let (old, item) = (at.get(0), v.lists[l as usize]);
            if let Some(i) = rows.iter().flatten().find(|&&i| i >= len_of(old)) {
                return Err(format!("there is no item `{i}` in a list of {}", len_of(old)));
            }
            let new = rt_list(v.code().desc(l), rows.len() as i64);
            let (from, to, kinds) = (v.items(old, item), v.items(new, item), v.slots(item));
            for (k, row) in rows.iter().enumerate() {
                let slots = match row {
                    Some(i) => {
                        let slots = from(*i).all(kinds.len());
                        retain(&kinds, &slots);
                        slots
                    }
                    None => v.empty(item),
                };
                to(k).set_all(&slots);
            }
            rt_release(old);
            at.set(0, new);
            Ok(())
        }) }
    }
}

impl Script {
    /// The names and types of a struct's fields.
    pub fn fields(&self, name: &str) -> Option<Vec<(String, String)>> {
        let s = self.version.structs.iter().find(|s| s.name == name)?;
        Some(s.fields.iter().map(|f| (f.0.clone(), self.version.show(f.1))).collect())
    }
    /// Whether the code has `const FLOAT_BITS = 32`.
    pub fn single(&self) -> bool {
        self.version.single
    }
    /// The names of an enum's cases.
    pub fn cases(&self, name: &str) -> Option<Vec<String>> {
        let e = self.version.enums.iter().find(|e| e.name == name)?;
        Some(e.cases.iter().map(|c| c.0.clone()).collect())
    }
    /// The types of a function's parameters, and what it returns.
    pub fn signature(&self, name: &str) -> Option<(Vec<String>, String)> {
        let f = self.version.functions.get(name)?;
        Some((f.params.iter().map(|p| self.version.show(p.0)).collect(), self.version.show(f.ret)))
    }
}

// ---- Calls that make nothing in Rust's memory ----

/// The most numbers and texts that a `Quick` function can take or return.
const MOST: usize = 64;

/// A function whose types were compared with Rust's once, so that a call only copies numbers.
/// It stays the function of the code that it came from, also after a reload.
pub struct Quick<A, R> {
    version: Arc<Version>,
    call: Call,
    /// Which slots of the arguments the function doesn't take over, and that hold a text.
    held: Vec<usize>,
    params: usize,
    ret: Vec<Slot>,
    limit: i64,
    stamps: Vec<(PathBuf, SystemTime, u64)>,
    types: std::marker::PhantomData<fn(A) -> R>,
}

impl Script {
    /// Finds a function to call often. Parameters come as one value, or as a tuple.
    ///
    ///     let step = rules.quick::<([f32; 3], f64), [f32; 3]>("step")?;
    ///     at = step.call((at, 1.0 / 60.0))?;
    ///
    /// Two fields of the same type that change places in the code go unnoticed here, unless Rust
    /// has names for them too, see `fields!`.
    pub fn quick<A: Flat, R: Flat>(&self, name: &str) -> Result<Quick<A, R>, String> {
        let v = &self.version;
        let f = v.functions.get(name).ok_or_else(|| format!("there is no function `{name}`"))?;
        let mut params = vec![];
        let mut held = vec![];
        for &(ty, own) in &f.params {
            for s in v.slots(ty) {
                if s.is_ref() && !own {
                    held.push(params.len());
                }
                params.push(part(s));
            }
        }
        let ret = v.slots(f.ret);
        for (what, code, rust) in [("takes", &params, parts::<A>()), ("returns", &ret.iter().map(|&s| part(s)).collect(), parts::<R>())] {
            if *code != rust || rust.len() > MOST {
                return Err(format!("`{name}` {what} {code:?}, and not {rust:?}"));
            }
        }
        let takes = f.params.iter().flat_map(|p| v.paths(p.0)).collect();
        for (what, code, rust) in [("takes", takes, names::<A>()), ("returns", v.paths(f.ret), names::<R>())] {
            if let Some(other) = other_name(&code, &rust) {
                return Err(format!("`{name}` {what} {other}"));
            }
        }
        Ok(Quick { version: v.clone(), call: f.call, held, params: params.len(), ret, limit: self.limit, stamps: self.stamps.clone(), types: std::marker::PhantomData })
    }
}
impl<A: Flat, R: Flat> Quick<A, R> {
    pub fn call(&self, args: A) -> Result<R, String> {
        let (mut from, mut to) = ([0i64; MOST], [0i64; MOST]);
        let _heap = self.version.heap.lock();
        args.give(&mut Sink(from[..self.params].iter_mut()));
        let mut report = Report::empty();
        let failed = unsafe { jit_call(self.call, self.limit, self.version.given.as_ptr(), from.as_ptr(), to.as_mut_ptr(), &mut report) } != 0;
        if failed {
            return Err(failure(&self.version, &self.stamps, report));
        }
        self.held.iter().for_each(|&k| unsafe { rt_release(from[k]) });
        let result = R::take(&mut Source(to.iter()));
        unsafe { release(&self.ret, &to[..self.ret.len()]) };
        Ok(result)
    }
}
