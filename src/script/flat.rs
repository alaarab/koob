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
    /// What each part is called, or nothing where Rust has no name for it.
    #[doc(hidden)]
    fn names(out: &mut Vec<Name>) {
        out.resize(out.len() + parts::<Self>().len(), Name::default());
    }
    #[doc(hidden)]
    fn take(from: &mut Source) -> Self;
    #[doc(hidden)]
    fn give(&self, to: &mut Sink);
    /// Where each part is in memory if this starts at `at`, and what is there. A text is something else than in the code.
    #[doc(hidden)]
    fn memory(at: usize, out: &mut Vec<(usize, Option<Cell>)>);
}

/// What a quick function takes: anything that is `Flat`, and lists of it, as in `(&[Item], i64)`.
pub trait Args {
    /// The same with any lifetime.
    type With<'a>;
    #[doc(hidden)]
    fn takes(out: &mut Takes);
    /// The heap is locked.
    #[doc(hidden)]
    fn fill(with: Self::With<'_>, lists: &mut std::slice::Iter<Rows>, to: &mut Sink);
}
/// What `Args` consist of.
#[doc(hidden)]
#[derive(Default)]
pub struct Takes {
    parts: Vec<Part>,
    names: Vec<Name>,
    /// Which parts are lists, and what checks the type of their items.
    lists: Vec<(usize, fn(&Version, &str, u32) -> Result<Rows, String>)>,
}
impl Takes {
    pub fn flat<T: Flat>(&mut self) {
        T::parts(&mut self.parts);
        T::names(&mut self.names);
    }
}
#[doc(hidden)]
#[macro_export]
macro_rules! args {
    ($t:ty $(, $($more:tt)+)?) => {
        impl$(<$($more)+>)? $crate::Args for $t {
            type With<'a> = $t;
            fn takes(out: &mut $crate::Takes) {
                out.flat::<$t>();
            }
            fn fill(with: $t, _: &mut std::slice::Iter<$crate::Rows>, to: &mut $crate::Sink) {
                $crate::Flat::give(&with, to);
            }
        }
    };
}
args!(());
args!([T; N], T: Flat, const N: usize);
impl<T: Flat + 'static> Args for &[T] {
    type With<'a> = &'a [T];
    fn takes(out: &mut Takes) {
        out.lists.push((out.parts.len(), Rows::fitting::<T>));
        out.parts.push(Part::List);
        out.names.push(Name::default());
    }
    fn fill(items: &[T], lists: &mut std::slice::Iter<Rows>, to: &mut Sink) {
        to.next(unsafe { lists.next().unwrap().list(items) });
    }
}
macro_rules! number {
    ($t:ty, $part:ident, $cell:expr, $take:expr, $give:expr $(, $names:expr)?) => {
        impl Flat for $t {
            fn parts(out: &mut Vec<Part>) {
                out.push(Part::$part);
            }
            $(fn names(out: &mut Vec<Name>) {
                $names(out)
            })?
            fn take(from: &mut Source) -> $t {
                $take(from.next())
            }
            fn give(&self, to: &mut Sink) {
                to.next($give(self))
            }
            fn memory(at: usize, out: &mut Vec<(usize, Option<Cell>)>) {
                out.push((at, $cell));
            }
        }
        args!($t);
    };
}
number!(i64, Int, Some(Cell::Int), |x| x, |x: &i64| *x);
number!(f64, Float, Some(Cell::Float), |x| f64::from_bits(x as u64), |x: &f64| x.to_bits() as i64);
number!(f32, Float, Some(Cell::Single), |x| f64::from_bits(x as u64) as f32, |x: &f32| (*x as f64).to_bits() as i64);
number!(bool, Byte, Some(Cell::Byte), |x| x != 0, |x: &bool| *x as i64);
// These run while the heap is locked.
number!(String, Text, None, |x| unsafe { text_of(x) }, |x: &String| unsafe { jit_text(x.as_ptr(), x.len() as i64) });

/// The number of an enum's case, counted from 0, for a program that doesn't know the code's enums. **Nothing notices when two
/// cases change places in the code**, or whether there is a case with this number. `cases!` compares the names.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(transparent)]
pub struct UncheckedCase(pub u8);
number!(UncheckedCase, Byte, Some(Cell::Byte), |x| UncheckedCase(x as u8), |x: &UncheckedCase| x.0 as i64, |out: &mut Vec<Name>| out.push(Name { number: true, ..Name::default() }));

impl Flat for () {
    fn parts(_: &mut Vec<Part>) {}
    fn take(_: &mut Source) {}
    fn give(&self, _: &mut Sink) {}
    fn memory(_: usize, _: &mut Vec<(usize, Option<Cell>)>) {}
}
impl<T: Flat, const N: usize> Flat for [T; N] {
    fn parts(out: &mut Vec<Part>) {
        (0..N).for_each(|_| T::parts(out));
    }
    fn names(out: &mut Vec<Name>) {
        (0..N).for_each(|_| T::names(out));
    }
    fn take(from: &mut Source) -> Self {
        std::array::from_fn(|_| T::take(from))
    }
    fn give(&self, to: &mut Sink) {
        self.iter().for_each(|x| x.give(to));
    }
    fn memory(at: usize, out: &mut Vec<(usize, Option<Cell>)>) {
        (0..N).for_each(|i| T::memory(at + i * size_of::<T>(), out));
    }
}
macro_rules! tuple {
    ($($t:ident $i:tt),*) => {
        impl<$($t: Flat),*> Flat for ($($t,)*) {
            fn parts(out: &mut Vec<Part>) {
                $($t::parts(out);)*
            }
            fn names(out: &mut Vec<Name>) {
                $($t::names(out);)*
            }
            fn take(from: &mut Source) -> Self {
                ($($t::take(from),)*)
            }
            fn give(&self, to: &mut Sink) {
                $(self.$i.give(to);)*
            }
            fn memory(at: usize, out: &mut Vec<(usize, Option<Cell>)>) {
                $($t::memory(at + std::mem::offset_of!(Self, $i), out);)*
            }
        }
        impl<$($t: Args),*> Args for ($($t,)*) {
            type With<'a> = ($($t::With<'a>,)*);
            fn takes(out: &mut Takes) {
                $($t::takes(out);)*
            }
            fn fill(with: Self::With<'_>, lists: &mut std::slice::Iter<Rows>, to: &mut Sink) {
                $($t::fill(with.$i, lists, to);)*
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
            fn names(out: &mut Vec<$crate::Name>) {
                $($crate::names_within::<$t>(stringify!($field), out);)+
            }
            fn take(from: &mut $crate::Source) -> Self {
                $(let $field = <$t as $crate::Flat>::take(from);)+
                $name { $($field),+ }
            }
            fn give(&self, to: &mut $crate::Sink) {
                $(<$t as $crate::Flat>::give(&self.$field, to);)+
            }
            fn memory(at: usize, out: &mut Vec<(usize, Option<$crate::Cell>)>) {
                $(<$t as $crate::Flat>::memory(at + std::mem::offset_of!($name, $field), out);)+
            }
        }
        $crate::args!($name);
    )+};
}
/// Makes enums for those of the code. Their cases have to be the ones that the code has, with the same names in the same order:
///
///     koob::cases! {
///         #[derive(Clone, Copy, PartialEq)]
///         pub enum Kind { Add, Remove }
///     }
///
/// They can be a field in `fields!`, a part of a tuple, or stand alone. If a case holds something, this is the first part of
/// the enum's value, and what all of its cases hold comes after it. An `UncheckedCase` instead only has the number.
#[macro_export]
macro_rules! cases {
    ($($(#[$about:meta])* $see:vis enum $name:ident { $($(#[$on:meta])* $case:ident),+ $(,)? })+) => {$(
        $(#[$about])* #[repr(u8)] $see enum $name { $($(#[$on])* $case),+ }
        impl $crate::Flat for $name {
            fn parts(out: &mut Vec<$crate::Part>) {
                <$crate::UncheckedCase as $crate::Flat>::parts(out);
            }
            fn names(out: &mut Vec<$crate::Name>) {
                $crate::names_of_cases(&[$(stringify!($case)),+], out);
            }
            fn take(from: &mut $crate::Source) -> Self {
                let $crate::UncheckedCase(at) = <$crate::UncheckedCase as $crate::Flat>::take(from);
                $(if at == $name::$case as u8 { return $name::$case; })+
                unreachable!("the code has the same cases")
            }
            fn give(&self, to: &mut $crate::Sink) {
                let at = match self { $($name::$case => $name::$case as u8),+ };
                $crate::Flat::give(&$crate::UncheckedCase(at), to);
            }
            fn memory(at: usize, out: &mut Vec<(usize, Option<$crate::Cell>)>) {
                <$crate::UncheckedCase as $crate::Flat>::memory(at, out);
            }
        }
        $crate::args!($name);
    )+};
}
#[doc(hidden)]
pub fn names_of_cases(cases: &[&str], out: &mut Vec<Name>) {
    out.push(Name { path: String::new(), cases: cases.iter().map(|c| c.trim_start_matches("r#").into()).collect(), number: false });
}
#[doc(hidden)]
pub fn names_within<T: Flat>(field: &str, out: &mut Vec<Name>) {
    out.extend(within(field.trim_start_matches("r#"), names::<T>()));
}
fn names<T: Flat>() -> Vec<Name> {
    let mut v = vec![];
    T::names(&mut v);
    v
}
/// Whether a field in Rust is this one of the code, or has no name.
fn same(code: &Name, rust: &Name) -> bool {
    rust.path.is_empty() || code.path.strip_suffix(&rust.path).is_some_and(|c| c.is_empty() || c.ends_with('.'))
}
/// Says which field or case has another name in Rust than in the code. The types are the same.
fn other_name(code: &[Name], rust: &[Name]) -> Option<String> {
    let mut both = code.iter().zip(rust);
    let what = |n: &Name| if n.path.is_empty() { "a value".into() } else { format!("`{}`", n.path) };
    if let Some((c, r)) = both.clone().find(|(c, r)| !same(c, r)) {
        let without = if c.path.is_empty() { " without a name" } else { "" };
        return Some(format!("{}{without} where Rust has `{}`", what(c), r.path));
    }
    // A number has to be asked for, and so has the number of a case.
    let (c, r) = both.find(|(c, r)| if r.number { c.cases.is_empty() } else { c.cases != r.cases })?;
    if r.number {
        return Some(format!("{} that is no enum where Rust has an `UncheckedCase`", what(c)));
    }
    if r.cases.is_empty() {
        return Some(format!("{} that is an enum where Rust has no names for the cases. Use `koob::cases!` there, or `koob::UncheckedCase` for the number alone", what(c)));
    }
    let k = (0..).find(|&k| c.cases.get(k) != r.cases.get(k))?;
    Some(match (c.cases.get(k), r.cases.get(k)) {
        (Some(a), Some(b)) => format!("{} with the case `{a}` where Rust has `{b}`", what(c)),
        (Some(a), None) => format!("{} with the case `{a}`, which Rust doesn't have", what(c)),
        (None, b) => format!("{} without the case `{}`, which Rust has", what(c), b?),
    })
}
/// Says by name what makes the types differ, if Rust has names for all of them.
fn other_type(code: (&[Part], &[Name]), rust: (&[Part], &[Name])) -> Option<String> {
    if rust.1.iter().any(|r| r.path.is_empty()) {
        return None;
    }
    let k = (0..).find(|&k| match (code.1.get(k), rust.1.get(k)) {
        (Some(c), Some(r)) => !same(c, r) || code.0[k] != rust.0[k],
        _ => true,
    })?;
    match (code.1.get(k), rust.1.get(k)) {
        (Some(c), _) if !c.path.is_empty() && !rust.1.iter().any(|r| same(c, r)) => Some(format!("`{}`, which Rust doesn't have", c.path)),
        (_, Some(r)) if !code.1.iter().any(|c| same(c, r)) => Some(format!("no `{}`, which Rust has", r.path)),
        (Some(c), Some(r)) if same(c, r) => Some(format!("`{}` as {:?} where Rust has {:?}", c.path, code.0[k], rust.0[k])),
        _ => None,
    }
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
    names: [Vec<Name>; 2],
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
        for (what, code, rust, k) in [("takes", all(&w.params), &g.params, 0), ("returns", all(&w.ret), &g.ret, 1)] {
            if code != *rust {
                if let Some(other) = other_type((&code, &w.names[k]), (rust, &g.names[k])) {
                    return Err(format!("line {}: `{}` {what} {other}", w.line, g.name));
                }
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

/// A part of an item that has the same bytes in Rust: where it is there, where it is here, and its size.
type Same = (usize, usize, usize);
/// The parts to copy, if a `T` has the same numbers in memory as the cells.
fn runs<T: Flat>(cells: &[(u32, Cell)]) -> Option<Vec<Same>> {
    let mut rust = vec![];
    T::memory(0, &mut rust);
    let mut runs: Vec<Same> = vec![];
    for (&(r, cell), &(c, here)) in rust.iter().zip(cells) {
        let (c, size) = (c as usize, here.size() as usize);
        if cell != Some(here) {
            return None;
        }
        match runs.last_mut() {
            Some(l) if (l.0 + l.2, l.1 + l.2) == (r, c) => l.2 += size,
            _ => runs.push((r, c, size)),
        }
    }
    Some(runs)
}

/// The items of a list type, to make lists out of many `T`.
#[doc(hidden)]
pub struct Rows {
    desc: i64,
    kinds: Vec<Slot>,
    cells: Arc<[(u32, Cell)]>,
    /// How far it is from one item to the next.
    step: usize,
    runs: Option<Vec<Same>>,
}
impl Rows {
    fn new<T: Flat>(v: &Version, list: u32) -> Result<Rows, String> {
        let item = v.lists[list as usize];
        v.fits::<T>(item)?;
        let kinds = v.slots(item);
        let l = layout(&kinds, v.single);
        Ok(Rows { desc: v.code().desc(list), runs: runs::<T>(&l.cells), kinds, cells: l.cells.into(), step: l.size as usize })
    }
    fn fitting<T: Flat>(v: &Version, function: &str, list: u32) -> Result<Rows, String> {
        Rows::new::<T>(v, list).map_err(|why| format!("`{function}` takes a list: {why}"))
    }
    /// A new list. This is for the `T` that `new` had.
    unsafe fn list<T: Flat>(&self, items: &[T]) -> i64 {
        let x = rt_list(self.desc, items.len() as i64);
        if !items.is_empty() {
            let at = Place { at: (x as usize + HEADER) as *mut u8, cells: self.cells.clone(), first: 0 };
            Column { at, kinds: &self.kinds, len: items.len(), step: self.step, runs: self.runs.as_deref() }.fill(items, false);
        }
        x
    }
}

/// One field in all items of a list.
struct Column<'a> {
    /// The first item's slots.
    at: Place,
    kinds: &'a [Slot],
    len: usize,
    step: usize,
    runs: Option<&'a [Same]>,
}

impl Column<'_> {
    /// Copies the runs of all items, which are `size` bytes apart in Rust.
    unsafe fn copy(&self, runs: &[Same], rust: *mut u8, size: usize, out: bool) {
        let one = |r: usize, c: usize, bytes: usize| {
            let (code, rust) = (self.at.at.add(c), rust.add(r));
            if out { std::ptr::copy_nonoverlapping(code, rust, bytes) } else { std::ptr::copy_nonoverlapping(rust, code, bytes) }
        };
        match *runs {
            // Between whole items there is nothing that matters.
            [(0, 0, bytes)] if size == self.step && self.kinds.len() == self.at.cells.len() && self.len > 0 => one(0, 0, size * (self.len - 1) + bytes),
            _ => (0..self.len).for_each(|i| runs.iter().for_each(|&(r, c, bytes)| one(i * size + r, i * self.step + c, bytes))),
        }
    }
    /// Writes an item to each place, and lets go of what was there if there was something.
    unsafe fn fill<T: Flat>(mut self, items: &[T], old: bool) {
        if let Some(runs) = self.runs {
            return self.copy(runs, items.as_ptr() as *mut u8, size_of::<T>(), false);
        }
        let (count, old) = (self.kinds.len(), old && self.kinds.iter().any(|k| k.is_ref()));
        let slots = &mut [0; MOST][..count];
        for x in items {
            x.give(&mut Sink(slots.iter_mut()));
            if old {
                release(self.kinds, &self.at.all(count));
            }
            self.at.set_all(slots);
            self.at.at = self.at.at.wrapping_add(self.step);
        }
    }
}

impl Version {
    /// Checks that a `T` can stand for a value of a type.
    fn fits<T: Flat>(&self, ty: Ty) -> Result<(), String> {
        let (code, rust) = (self.slots(ty).iter().map(|&s| part(s)).collect::<Vec<_>>(), parts::<T>());
        let (here, there) = (self.paths(ty), names::<T>());
        if code != rust {
            let other = other_type((&code, &here), (&rust, &there)).map(|other| format!("{} has {other}", self.show(ty)));
            return Err(other.unwrap_or_else(|| format!("{} is {code:?}, not {rust:?}", self.show(ty))));
        }
        other_name(&here, &there).map_or(Ok(()), |other| Err(format!("{} has {other}", self.show(ty))))
    }
    /// For each slot of a type the type of the items, if the slot is a list and not a part of a map.
    fn lists_in(&self, t: Ty) -> Vec<Option<u32>> {
        match t {
            Ty::List(l) => vec![Some(l)],
            Ty::Struct(s) => self.structs[s as usize].fields.iter().flat_map(|f| self.lists_in(f.1)).collect(),
            _ => vec![None; self.count(t)],
        }
    }
}

/// How messages call the place at a path.
fn place(path: &str) -> String {
    if path.is_empty() { "this".into() } else { format!("`{path}`") }
}
impl Object {
    /// Finds a list, and its number among the types of lists.
    unsafe fn list(&mut self, path: &str, unique: bool) -> Result<(u32, Place), String> {
        let (ty, at) = self.find(path, unique)?;
        if let Ty::List(l) = ty { Ok((l, at)) } else { Err(format!("{} is {}, not a list", place(path), self.version.show(ty))) }
    }
    /// Reaches a field of a list's items. `field` can be "" for whole items.
    unsafe fn column<T: Flat, R>(&mut self, list: &str, field: &str, change: bool, f: impl FnOnce(Column) -> Result<R, String>) -> Result<R, String> {
        let (l, at) = self.list(list, change)?;
        let v = &self.version;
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
        v.fits::<T>(ty)?;
        let kinds = v.slots(ty);
        let runs = runs::<T>(&at.cells[at.first..][..kinds.len()]);
        f(Column { at, kinds: &kinds, len: len_of(x), step, runs: runs.as_deref() })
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
            if let Ty::List(_) | Ty::Map(_) = ty { Ok(len_of(at.get(0))) } else { Err(format!("{} isn't a list", place(path))) }
        }
    }
    /// Reads one field of all items of a list. An empty path stands for this value itself, and an empty field name
    /// for whole items.
    pub fn read<T: Flat>(&self, list: &str, field: &str) -> Result<Vec<T>, String> {
        let o = self.list()?;
        let _heap = o.version.heap.lock();
        unsafe {
            // Nothing changes without `change`.
            (*(o as *const Object as *mut Object)).column::<T, _>(list, field, false, |c| {
                let mut out: Vec<T> = Vec::with_capacity(c.len);
                // A `bool` in Rust can only be 0 or 1, and an enum's case has a byte too.
                if let Some(runs) = c.runs.filter(|_| !c.kinds.contains(&Slot::Byte)) {
                    c.copy(runs, out.as_mut_ptr() as *mut u8, size_of::<T>(), true);
                    out.set_len(c.len);
                    return Ok(out);
                }
                let (mut at, mut slots) = (c.at.clone(), vec![0; c.kinds.len()]);
                for _ in 0..c.len {
                    slots.iter_mut().enumerate().for_each(|(k, x)| *x = at.get(k));
                    out.push(T::take(&mut Source(slots.iter())));
                    at.at = at.at.wrapping_add(c.step);
                }
                Ok(out)
            })
        }
    }
    /// Changes one field of all items of a list. If the field's name is empty, the items take
    /// the place of what the list had. Otherwise there has to be one for each item.
    ///
    /// This looks up the names each time. To give small lists to a function often, use `Script::quick`.
    pub fn write<T: Flat>(&mut self, list: &str, field: &str, items: Vec<T>) -> Result<(), String> {
        let Value::Object(o) = self else { return self.list().map(|_| ()) };
        let version = o.version.clone();
        let _heap = version.heap.lock();
        unsafe { o.change(|o| {
            if field.is_empty() {
                let (l, at) = o.list(list, true)?;
                let new = Rows::new::<T>(&version, l)?.list(&items);
                rt_release(at.get(0));
                at.set(0, new);
                return Ok(());
            }
            o.column::<T, _>(list, field, true, |c| {
                if c.len != items.len() {
                    return Err(format!("{} has {} items, not {}", place(list), c.len, items.len()));
                }
                c.fill(&items, true);
                Ok(())
            })
        }) }
    }
    /// Makes a new list out of an old one's items: which item goes in each place, or `None`
    /// for one in which every number is 0, and every text and list empty.
    pub fn arrange(&mut self, list: &str, rows: &[Option<usize>]) -> Result<(), String> {
        let Value::Object(o) = self else { return self.list().map(|_| ()) };
        let version = o.version.clone();
        let _heap = version.heap.lock();
        unsafe { o.change(|o| {
            let (l, at) = o.list(list, true)?;
            let v = &o.version;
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

// ---- Calls that make nothing but the lists that they give ----

/// The most numbers and texts that a `Quick` function can take or return, and that an item can have.
const MOST: usize = 64;

/// A function whose types were compared with Rust's once, so that a call only copies numbers.
/// It stays the function of the code that it came from, also after a reload.
pub struct Quick<A, R> {
    version: Arc<Version>,
    call: Call,
    /// Which slots of the arguments the function doesn't take over, and that hold a text or a list.
    held: Vec<usize>,
    params: usize,
    /// The arguments that are lists, in order.
    lists: Vec<Rows>,
    ret: Vec<Slot>,
    limit: i64,
    stamps: Vec<Stamp>,
    types: std::marker::PhantomData<fn(A) -> R>,
}

impl Script {
    /// Finds a function to call often. Parameters come as one value, or as a tuple.
    ///
    ///     let step = rules.quick::<([f32; 3], f64), [f32; 3]>("step")?;
    ///     at = step.call((at, 1.0 / 60.0))?;
    ///
    /// A slice stands for a list. The types of its items are only compared here as well:
    ///
    ///     let pick = rules.quick::<(&[Item], i64), i64>("pick")?;
    ///     let best = pick.call((&near, had))?;
    ///
    /// Two fields of the same type, or two cases of an enum, that change places in the code go unnoticed here, unless Rust
    /// has names for them too, see `fields!` and `cases!`.
    pub fn quick<A: Args, R: Flat>(&self, name: &str) -> Result<Quick<A, R>, String> {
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
        let mut a = Takes::default();
        A::takes(&mut a);
        let takes: Vec<_> = f.params.iter().flat_map(|p| v.paths(p.0)).collect();
        let (gives, given) = (v.paths(f.ret), names::<R>());
        let all = [("takes", &params, a.parts, &takes, &a.names), ("returns", &ret.iter().map(|&s| part(s)).collect(), parts::<R>(), &gives, &given)];
        for (what, code, rust, here, there) in all {
            if *code != rust || rust.len() > MOST {
                if let Some(other) = other_type((code, here), (&rust, there)) {
                    return Err(format!("`{name}` {what} {other}"));
                }
                return Err(format!("`{name}` {what} {code:?}, and not {rust:?}"));
            }
        }
        for (what, code, rust) in [("takes", &takes, &a.names), ("returns", &gives, &given)] {
            if let Some(other) = other_name(code, rust) {
                return Err(format!("`{name}` {what} {other}"));
            }
        }
        let items: Vec<_> = f.params.iter().flat_map(|p| v.lists_in(p.0)).collect();
        let lists = a.lists.iter().map(|&(k, rows)| {
            let l = items[k].ok_or_else(|| format!("`{name}` takes a map, not a list"))?;
            rows(v, name, l)
        }).collect::<Result<_, String>>()?;
        Ok(Quick { version: v.clone(), call: f.call, held, params: params.len(), lists, ret, limit: self.limit, stamps: self.stamps.clone(), types: std::marker::PhantomData })
    }
}
impl<A: Args, R: Flat> Quick<A, R> {
    pub fn call(&self, args: A::With<'_>) -> Result<R, String> {
        let (mut from, mut to) = ([0i64; MOST], [0i64; MOST]);
        let _heap = self.version.heap.lock();
        A::fill(args, &mut self.lists.iter(), &mut Sink(from[..self.params].iter_mut()));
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
