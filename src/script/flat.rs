//! Numbers and texts that go between Rust and the code many at a time, and functions in Rust
//! that the code can call.
use super::*;
use std::mem::MaybeUninit;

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
/// `{ x: number, y: number, z: number }`, and so does `(f64, f64, f64)`. `fields!` and `cases!` make more of them.
///
/// # Safety
/// What `parts`, `take`, `give` and `memory` say has to fit together, and `memory` has to name every byte of the type that isn't padding:
/// values are made and read by it alone. For numeric cells the indicated Rust fields must
/// accept every bit pattern. Only the macros should write this.
pub unsafe trait Flat: Sized {
    #[doc(hidden)]
    fn declare(_: &mut crate::Declarations) -> Result<&'static str, String> {
        Err(format!("{} has no named declaration. Use fields! or cases!", std::any::type_name::<Self>()))
    }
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
///
/// # Safety
/// `fill` has to give as many parts as `takes` says, of these kinds. The macros do.
pub unsafe trait Args {
    /// The same with any lifetime.
    type With<'a>;
    #[doc(hidden)]
    fn takes(out: &mut Takes);
    /// Whether a `Value` in here isn't what the function takes. This runs before anything has changed.
    #[doc(hidden)]
    fn wrong(_: &Self::With<'_>, bigs: &mut Bigs) -> bool {
        let _ = bigs;
        false
    }
    /// The heap is locked.
    #[doc(hidden)]
    fn fill(with: Self::With<'_>, bigs: &mut Bigs, to: &mut Sink);
}
/// What a quick function gives back: anything that is `Flat`, a `Vec` of it for a list, and a `Value` for a whole struct,
/// enum, list or map. A function with `ref` parameters gives their new values after what it returns, as in `(Vec<Hit>, Value)`.
///
/// # Safety
/// `get` has to read as many parts as `gives` says, of these kinds. The macros do.
pub unsafe trait Gives: Sized {
    #[doc(hidden)]
    fn gives(out: &mut Takes);
    /// The heap is locked. What isn't part of a `Value` still belongs to the caller after this.
    #[doc(hidden)]
    fn get(from: &mut Source, bigs: &mut Bigs) -> Self;
}
/// A list or a whole value, among what a quick function takes or gives.
#[doc(hidden)]
pub struct Big(Kind);
enum Kind {
    List(Rows),
    Value(Arc<Version>, Ty, Vec<Slot>),
}
type Fitting = fn(&Version, u32) -> Result<Rows, String>;
/// The lists and whole values that come next in a call.
#[doc(hidden)]
pub struct Bigs<'a> {
    next: std::slice::Iter<'a, Big>,
    /// A `Value` that went into the call has nothing in it any more. The one that comes out takes its memory.
    spare: Option<Object>,
}
/// What `Args` or `Gives` consist of.
#[doc(hidden)]
#[derive(Default)]
pub struct Takes {
    parts: Vec<Part>,
    names: Vec<Name>,
    /// Which parts are lists, and what checks the type of their items. A `Value` has nothing there, and stands for as many
    /// parts as its type has.
    bigs: Vec<(usize, Option<Fitting>)>,
}
impl Takes {
    pub fn flat<T: Flat>(&mut self) {
        T::parts(&mut self.parts);
        T::names(&mut self.names);
    }
    fn big(&mut self, fitting: Option<Fitting>) {
        self.bigs.push((self.parts.len(), fitting));
        self.parts.push(Part::List);
        self.names.push(Name::default());
    }
}
#[doc(hidden)]
#[macro_export]
macro_rules! args {
    ($t:ty $(, $($more:tt)+)?) => {
        unsafe impl$(<$($more)+>)? $crate::Args for $t {
            type With<'a> = $t;
            fn takes(out: &mut $crate::Takes) {
                out.flat::<$t>();
            }
            fn fill(with: $t, _: &mut $crate::Bigs, to: &mut $crate::Sink) {
                $crate::Flat::give(&with, to);
            }
        }
        unsafe impl$(<$($more)+>)? $crate::Gives for $t {
            fn gives(out: &mut $crate::Takes) {
                out.flat::<$t>();
            }
            fn get(from: &mut $crate::Source, _: &mut $crate::Bigs) -> $t {
                <$t as $crate::Flat>::take(from)
            }
        }
    };
}
args!(());
args!([T; N], T: Flat, const N: usize);
unsafe impl<T: Flat + 'static> Args for &[T] {
    type With<'a> = &'a [T];
    fn takes(out: &mut Takes) {
        out.big(Some(Rows::new::<T>));
    }
    fn wrong(_: &&[T], bigs: &mut Bigs) -> bool {
        !matches!(bigs.next.next(), Some(Big(Kind::List(_))))
    }
    fn fill(items: &[T], bigs: &mut Bigs, to: &mut Sink) {
        let Some(Big(Kind::List(rows))) = bigs.next.next() else { unreachable!() };
        to.next(unsafe { rows.list(items) });
    }
}
unsafe impl<T: Flat + 'static> Gives for Vec<T> {
    fn gives(out: &mut Takes) {
        out.big(Some(Rows::new::<T>));
    }
    fn get(from: &mut Source, bigs: &mut Bigs) -> Vec<T> {
        let Some(Big(Kind::List(rows))) = bigs.next.next() else { unreachable!() };
        unsafe { rows.read(from.next()) }
    }
}
/// Lend a resident value to a quick call. The root stays in Rust even on failure.
/// Only the slots cross the boundary. The rule gets its own copy on first change.
unsafe impl Args for &Value {
    type With<'a> = &'a Value;
    fn takes(out: &mut Takes) {
        Value::takes(out);
    }
    #[inline]
    fn wrong(with: &&Value, bigs: &mut Bigs) -> bool {
        Value::wrong(with, bigs)
    }
    #[inline]
    fn fill(with: &Value, bigs: &mut Bigs, to: &mut Sink) {
        let (Some(Big(Kind::Value(_, _, kinds))), Value::Object(o)) = (bigs.next.next(), with) else { unreachable!() };
        // The call releases these references exactly as for a moved Value. Keep
        // the outside count intact so a failed call can find the original.
        unsafe { retain(kinds, &o.slots) };
        let (slots, rest) = std::mem::take(&mut to.0).into_slice().split_at_mut(kinds.len());
        slots.copy_from_slice(&o.slots);
        to.0 = rest.iter_mut();
    }
}
/// The state of a game goes in here and comes out again without a copy. If something else holds a part of it, such as a clone,
/// that part is copied before it changes. A call that fails takes the state with it, so keep a clone if that can happen.
unsafe impl Args for Value {
    type With<'a> = Value;
    fn takes(out: &mut Takes) {
        out.big(None);
    }
    #[inline]
    fn wrong(with: &Value, bigs: &mut Bigs) -> bool {
        let Some(Big(Kind::Value(version, ty, _))) = bigs.next.next() else { unreachable!() };
        !matches!(with, Value::Object(o) if o.ty == *ty && Arc::ptr_eq(&o.version, version))
    }
    #[inline]
    fn fill(with: Value, bigs: &mut Bigs, to: &mut Sink) {
        let (Some(Big(Kind::Value(_, _, kinds))), Value::Object(mut o)) = (bigs.next.next(), with) else { unreachable!() };
        let (slots, rest) = std::mem::take(&mut to.0).into_slice().split_at_mut(kinds.len());
        slots.copy_from_slice(&o.slots);
        to.0 = rest.iter_mut();
        unsafe { let_go(kinds, &o.slots) };
        o.slots.clear();
        bigs.spare = Some(o);
    }
}
unsafe impl Gives for Value {
    fn gives(out: &mut Takes) {
        out.big(None);
    }
    #[inline]
    fn get(from: &mut Source, bigs: &mut Bigs) -> Value {
        let Some(Big(Kind::Value(version, ty, kinds))) = bigs.next.next() else { unreachable!() };
        let same = |o: &Object| o.ty == *ty && Arc::ptr_eq(&o.version, version);
        let mut o = bigs.spare.take().filter(same).unwrap_or_else(|| Object { version: version.clone(), ty: *ty, slots: vec![] });
        let (slots, rest) = from.0.as_slice().split_at(kinds.len());
        o.slots.extend_from_slice(slots);
        from.0 = rest.iter();
        unsafe { hold(kinds, &o.slots) };
        Value::Object(o)
    }
}
macro_rules! number {
    ($t:ty $(=> $label:literal)?, $part:ident, $cell:expr, $take:expr, $give:expr $(, $names:expr)?) => {
        unsafe impl Flat for $t {
            fn parts(out: &mut Vec<Part>) {
                out.push(Part::$part);
            }
            $(fn declare(_: &mut crate::Declarations) -> Result<&'static str, String> {
                Ok($label)
            })?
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
number!(i64 => "int", Int, Some(Cell::Int), |x| x, |x: &i64| *x);
number!(f64 => "number", Float, Some(Cell::Float), |x| f64::from_bits(x as u64), |x: &f64| x.to_bits() as i64);
number!(f32 => "number", Float, Some(Cell::Single), |x| f64::from_bits(x as u64) as f32, |x: &f32| (*x as f64).to_bits() as i64);
number!(bool => "boolean", Byte, Some(Cell::Byte), |x| x != 0, |x: &bool| *x as i64);
// These run while the heap is locked.
number!(String => "string", Text, None, |x| unsafe { text_of(x) }, |x: &String| unsafe { jit_text(x.as_ptr(), x.len() as i64) });

/// The number of an enum's case, counted from 0, for a program that doesn't know the code's enums. **Nothing notices when two
/// cases change places in the code**. `quick`, `write` and Rust callback returns check the range. `cases!` compares the names too.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(transparent)]
pub struct UncheckedCase(pub u8);
number!(UncheckedCase, Byte, Some(Cell::Byte), |x| UncheckedCase(x as u8), |x: &UncheckedCase| x.0 as i64, |out: &mut Vec<Name>| out.push(Name { number: true, ..Name::default() }));

unsafe impl Flat for () {
    fn parts(_: &mut Vec<Part>) {}
    fn take(_: &mut Source) {}
    fn give(&self, _: &mut Sink) {}
    fn memory(_: usize, _: &mut Vec<(usize, Option<Cell>)>) {}
}
unsafe impl<T: Flat, const N: usize> Flat for [T; N] {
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
        unsafe impl<$($t: Flat),*> Flat for ($($t,)*) {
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
        unsafe impl<$($t: Args),*> Args for ($($t,)*) {
            type With<'a> = ($($t::With<'a>,)*);
            fn takes(out: &mut Takes) {
                $($t::takes(out);)*
            }
            fn wrong(with: &Self::With<'_>, bigs: &mut Bigs) -> bool {
                $($t::wrong(&with.$i, bigs))||*
            }
            fn fill(with: Self::With<'_>, bigs: &mut Bigs, to: &mut Sink) {
                $($t::fill(with.$i, bigs, to);)*
            }
        }
        unsafe impl<$($t: Gives),*> Gives for ($($t,)*) {
            fn gives(out: &mut Takes) {
                $($t::gives(out);)*
            }
            fn get(from: &mut Source, bigs: &mut Bigs) -> Self {
                ($($t::get(from, bigs),)*)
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
/// ```rust
/// # fn example(rules: &koob::Script) -> Result<(), String> {
/// koob::fields! {
///     #[derive(Clone, Copy)]
///     pub struct Taken { pub taken: i64, pub left: i64 }
/// }
/// let take = rules.quick::<i64, Taken>("take")?;
/// # Ok(())
/// # }
/// ```
///
/// A field can be another such struct. One in Rust can also be a part of one in the code.
#[macro_export]
macro_rules! fields {
    ($($(#[$about:meta])* $see:vis struct $name:ident { $($(#[$on:meta])* $open:vis $field:ident: $t:ty),+ $(,)? })+) => {$(
        $(#[$about])* $see struct $name { $($(#[$on])* $open $field: $t),+ }
        unsafe impl $crate::Flat for $name {
            fn parts(out: &mut Vec<$crate::Part>) {
                $(<$t as $crate::Flat>::parts(out);)+
            }
            fn declare(types: &mut $crate::Declarations) -> ::std::result::Result<&'static str, ::std::string::String> {
                let name = stringify!($name).trim_start_matches("r#");
                let fields = [$(format!("{}: {}", stringify!($field).trim_start_matches("r#"), <$t as $crate::Flat>::declare(types)?)),+];
                types.define(name, format!("type {name} = {{ {} }}\n", fields.join(", ")))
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
/// Write 0 or "" where a case holds nothing: values that differ there aren't equal, even if the code never sees it.
#[macro_export]
macro_rules! cases {
    ($($(#[$about:meta])* $see:vis enum $name:ident { $($(#[$on:meta])* $case:ident),+ $(,)? })+) => {$(
        $(#[$about])* #[repr(u8)] $see enum $name { $($(#[$on])* $case),+ }
        unsafe impl $crate::Flat for $name {
            fn parts(out: &mut Vec<$crate::Part>) {
                <$crate::UncheckedCase as $crate::Flat>::parts(out);
            }
            fn declare(types: &mut $crate::Declarations) -> ::std::result::Result<&'static str, ::std::string::String> {
                let name = stringify!($name).trim_start_matches("r#");
                let cases = [$(stringify!($case).trim_start_matches("r#")),+];
                types.define(name, format!("enum {name} {{ {} }}\n", cases.join(", ")))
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

type Run = Arc<dyn Fn(&[i64], &mut [i64]) + Send + Sync>;
#[derive(Clone)]
// An explicit tag lets the usual case skip validation with a single comparison.
#[repr(u8)]
enum CaseCheck {
    None,
    Single(usize),
    Nested(Arc<Types>, Ty),
}
#[derive(Clone)]
struct Given {
    check: CaseCheck,
    name: String,
    params: Vec<Part>,
    ret: Vec<Part>,
    names: [Vec<Name>; 2],
    run: Run,
}

/// Functions in Rust for the code to call. Each takes the place of one that the code has
/// under the same name with `declare` in front, as in
///
/// ```js
/// declare function raycast(from: Vec3, direction: Vec3): number { return -1 }
/// ```
///
/// Tests, and everything else that runs without the Rust program, use what is written there.
#[derive(Clone, Default)]
pub struct Engine(Vec<Arc<Given>>);

impl Engine {
    /// Parameters come as one value, or as a tuple. What this returns goes by its order, as
    /// `Flat` says. The function must not use the `Script` that calls it, or a `Value` from
    /// there, because that isn't done with them. Scripts on several threads can call it at the same time. One that uses
    /// a `Value` of another script waits for that one, so two that do this with each other's can wait forever.
    pub fn give<A: Flat, R: Flat>(&mut self, name: &str, f: impl Fn(A) -> R + Send + Sync + 'static) {
        let run: Run = Arc::new(move |args, out| f(A::take(&mut Source(args.iter()))).give(&mut Sink(out.iter_mut())));
        self.0.retain(|g| g.name != name);
        self.0.push(Arc::new(Given { check: CaseCheck::None, name: name.into(), params: parts::<A>(), ret: parts::<R>(), names: [names::<A>(), names::<R>()], run }));
    }

    /// The address of the function that takes this one's place, if there is one.
    pub(super) fn find(&mut self, w: &Wanted, types: &Arc<Types>, ret: Option<Ty>) -> Result<Option<i64>, String> {
        let Some(g) = self.0.iter_mut().find(|g| g.name == w.name) else { return Ok(None) };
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
        // This script's declaration determines the valid cases. A reload can change them
        // while the previous version is still callable through a Quick.
        if g.names[1].iter().any(|n| n.number) {
            Arc::make_mut(g).check = if let [one] = w.names[1].as_slice() {
                // A single slot has no surrounding case that can change its meaning.
                CaseCheck::Single(one.cases.len())
            } else {
                let ty = ret.ok_or_else(|| format!("line {}: missing return type for `{}`", w.line, w.name))?;
                CaseCheck::Nested(types.clone(), ty)
            };
        }
        Ok(Some(&**g as *const Given as usize as i64))
    }
    /// The addresses of all that take another's place, by its number.
    #[cfg(live)]
    pub(super) fn embed(&mut self, p: &Program, names: &Names, run: *mut super::Run, types: &Arc<Types>) -> Result<jit::Embed, String> {
        let mut given = HashMap::new();
        for (i, w) in crate::ir::wanted(p, names) {
            if let Some(at) = self.find(&w, types, Some(p.signatures[i].ret))? {
                given.insert(i, at);
            }
        }
        Ok(jit::Embed { run, given, kernel: None })
    }
}

/// rt_given expects 0 on success, 1 for a panic and 2 for an invalid enum case.
/// A panic can't go through the code that called it.
#[no_mangle]
unsafe extern "C" fn given_call(f: i64, args: *const i64, result: *mut i64) -> i64 {
    let f = &*(f as usize as *const Given);
    let args = std::slice::from_raw_parts(args, f.params.len());
    let result = std::slice::from_raw_parts_mut(result, f.ret.len());
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        (f.run)(args, result);
        match &f.check {
            CaseCheck::Single(n) if result[0] as usize >= *n => 2,
            CaseCheck::Nested(types, ty) if !types.cases_fit(*ty, 0, &|i| result[i]) => 2,
            _ => 0,
        }
    })).unwrap_or(1)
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
    raw_cases: bool,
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
        let raw_cases = v.fits::<T>(item)?;
        let kinds = v.slots(item);
        let l = layout(&kinds, v.single);
        Ok(Rows { raw_cases, desc: v.code().desc(list), runs: runs::<T>(&l.cells), kinds: kinds.into_owned(), cells: l.cells.into(), step: l.size as usize })
    }
    /// The items of a list at `x`. This is for the `T` that `new` had.
    unsafe fn read<T: Flat>(&self, x: i64) -> Vec<T> {
        if len_of(x) == 0 {
            return vec![];
        }
        let at = Place { at: (x as usize + HEADER) as *mut u8, cells: self.cells.clone(), first: 0 };
        Column { at, kinds: &self.kinds, len: len_of(x), step: self.step, runs: self.runs.as_deref() }.read()
    }
    /// A new list, or a part of one if `enough` says that there is no memory. This is for the `T` that `new` had.
    unsafe fn list<T: Flat>(&self, items: &[T]) -> i64 {
        let x = jit_list(self.desc, items.len() as i64);
        // It is also empty if there is no memory for it.
        if len_of(x) > 0 {
            let at = Place { at: (x as usize + HEADER) as *mut u8, cells: self.cells.clone(), first: 0 };
            Column { at, kinds: &self.kinds, len: items.len(), step: self.step, runs: self.runs.as_deref() }.fill(items);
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
    unsafe fn read<T: Flat>(self) -> Vec<T> {
        let mut out: Vec<T> = Vec::with_capacity(self.len);
        // A `bool` in Rust can only be 0 or 1, and an enum's case has a byte too.
        if let Some(runs) = self.runs.filter(|_| !self.kinds.contains(&Slot::Byte)) {
            self.copy(runs, out.as_mut_ptr() as *mut u8, size_of::<T>(), true);
            out.set_len(self.len);
            return out;
        }
        let mut at = self.at;
        with_slots::<64, _>(self.kinds.len(), |slots| {
            for _ in 0..self.len {
                slots.iter_mut().enumerate().for_each(|(k, x)| *x = at.get(k));
                out.push(T::take(&mut Source(slots.iter())));
                at.at = at.at.wrapping_add(self.step);
            }
        });
        out
    }
    /// Writes an item to each place, where nothing was before.
    unsafe fn fill<T: Flat>(mut self, items: &[T]) {
        if let Some(runs) = self.runs {
            return self.copy(runs, items.as_ptr() as *mut u8, size_of::<T>(), false);
        }
        with_slots::<64, _>(self.kinds.len(), |slots| {
            for x in items {
                x.give(&mut Sink(slots.iter_mut()));
                self.at.set_all(slots);
                self.at.at = self.at.at.wrapping_add(self.step);
            }
        });
    }
    /// Writes an item to each place, and lets go of what was there. Without memory for all of them, nothing changes.
    unsafe fn replace<T: Flat>(mut self, items: &[T]) -> Result<(), String> {
        if !self.kinds.iter().any(|k| k.is_ref()) {
            self.fill(items);
            return Ok(());
        }
        let count = self.kinds.len();
        let mut new = vec![0; count * items.len()];
        items.iter().zip(new.chunks_mut(count)).for_each(|(x, slots)| x.give(&mut Sink(slots.iter_mut())));
        if let Err(why) = enough() {
            new.chunks(count).for_each(|slots| release(self.kinds, slots));
            return Err(why);
        }
        for slots in new.chunks(count) {
            release(self.kinds, &self.at.all(count));
            self.at.set_all(slots);
            self.at.at = self.at.at.wrapping_add(self.step);
        }
        Ok(())
    }
}

impl Types {
    // Only inspect the active case. The same slot can describe different
    // enums, or no enum at all, depending on the enclosing case.
    fn cases_fit(&self, ty: Ty, at: usize, get: &dyn Fn(usize) -> i64) -> bool {
        match ty {
            // A raw case number can occupy the same byte as a boolean
            // in another variant. Check the active type before storing it.
            Ty::Bool => matches!(get(at), 0 | 1),
            Ty::Struct(s) => self.structs[s as usize].fields.iter().all(|f| self.cases_fit(f.1, at + f.2, get)),
            Ty::Enum(e) => self.enums[e as usize].cases.get(get(at) as usize).is_some_and(|case|
                case.1.iter().all(|f| self.cases_fit(f.0, at + f.1, get))),
            _ => true,
        }
    }
}

impl Version {
    // Validate the whole column before replacing any of its old items.
    unsafe fn check_cases<T: Flat>(&self, ty: Ty, items: &[T]) -> Result<(), String> {
        let kinds = self.slots(ty);
        with_slots::<64, _>(kinds.len(), |slots| {
            for item in items {
                item.give(&mut Sink(slots.iter_mut()));
                let valid = self.cases_fit(ty, 0, &|i| slots[i]);
                release(&kinds, slots);
                enough()?;
                if !valid {
                    return Err(BAD_CASE.into());
                }
            }
            Ok(())
        })
    }

    /// Checks that a `T` fits and says whether it gives raw case numbers.
    fn fits<T: Flat>(&self, ty: Ty) -> Result<bool, String> {
        let (code, rust) = (self.slots(ty).iter().map(|&s| part(s)).collect::<Vec<_>>(), parts::<T>());
        let (here, there) = (self.paths(ty), names::<T>());
        if code != rust {
            let other = other_type((&code, &here), (&rust, &there)).map(|other| format!("{} has {other}", self.show(ty)));
            return Err(other.unwrap_or_else(|| format!("{} is {code:?}, not {rust:?}", self.show(ty))));
        }
        other_name(&here, &there).map_or(Ok(there.iter().any(|n| n.number)), |other| Err(format!("{} has {other}", self.show(ty))))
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
impl Lookup<'_> {
    /// Finds a list, and its number among the types of lists.
    unsafe fn list(&self, path: &str) -> Result<(u32, Place), String> {
        let (ty, at) = self.find(path)?;
        if let Ty::List(l) = ty { Ok((l, at)) } else { Err(format!("{} is {}, not a list", place(path), self.version.show(ty))) }
    }
    /// A write needs the list itself to be unique as well as its ancestors.
    unsafe fn items_for_access(&self, path: &str) -> Result<(Ty, i64), String> {
        let (l, at) = self.list(path)?;
        let v = self.version;
        if self.access == Access::Write {
            at.set(0, unique(at.get(0), v.code().desc(l))?);
        }
        Ok((v.lists[l as usize], at.get(0)))
    }
    /// Only a complete, contiguous match can be borrowed. In particular, a
    /// bool or enum in Rust cannot represent every possible byte in a list.
    unsafe fn numeric<T: Flat + Copy>(&self, path: &str) -> Result<(*mut T, usize), String> {
        let (list, at) = self.list(path)?;
        let rows = Rows::new::<T>(self.version, list)?;
        let x = at.get(0);
        let (size, len) = (size_of::<T>(), len_of(x));
        let data = (x as usize + HEADER) as *mut T;
        if size == 0 || rows.step != size || rows.runs.as_deref() != Some(&[(0, 0, size)])
            || rows.kinds.iter().any(|s| !matches!(s, Slot::Int | Slot::Float))
            || len > isize::MAX as usize / size || !data.is_aligned() || align_of::<T>() > 8 {
            return Err(format!("{} needs matching numeric fields without padding to borrow as a slice", place(path)));
        }
        Ok((data, len))
    }
    /// Reaches a field of a list's items. `field` can be "" for whole items.
    unsafe fn column<T: Flat, R>(&self, list: &str, field: &str, f: impl FnOnce(Option<Ty>, Column) -> Result<R, String>) -> Result<R, String> {
        let v = self.version;
        let (mut ty, x) = self.items_for_access(list)?;
        let step = layout(&v.slots(ty), v.single).size as usize;
        let mut at = v.items(x, ty)(0);
        for name in field.split('.').filter(|n| !n.is_empty()) {
            let s = if let Ty::Struct(s) = ty { &v.structs[s as usize].fields[..] } else { &[] };
            let f = s.iter().find(|f| f.0 == name).ok_or_else(|| format!("{} has no `{name}`", v.show(ty)))?;
            (ty, at) = (f.1, at.part(f.2));
        }
        let raw_cases = v.fits::<T>(ty)?;
        let kinds = v.slots(ty);
        let runs = runs::<T>(&at.cells[at.first..][..kinds.len()]);
        f(raw_cases.then_some(ty), Column { at, kinds: &kinds, len: len_of(x), step, runs: runs.as_deref() })
    }
}

/// A resident numeric list. Its Rust layout was checked once. Borrow its
/// items from Rust or pass `list.value()` to a quick function taking `&Value`.
pub struct List<T> {
    value: Value,
    item: std::marker::PhantomData<T>,
}

impl<T: Flat + Copy> List<T> {
    /// The underlying value, also for snapshots and adoption after reload.
    pub fn value(&self) -> &Value {
        &self.value
    }

    /// The list cannot be replaced through the shared reference returned by
    /// `value`. Its length and layout stay fixed for the life of this wrapper.
    #[inline]
    pub fn as_slice(&self) -> &[T] {
        let Value::Object(o) = &self.value else { unreachable!() };
        let x = o.slots[0];
        // into_list checked every cell, stride, alignment and byte count.
        unsafe { std::slice::from_raw_parts((x as usize + HEADER) as *const T, len_of(x)) }
    }

    /// Write in place unless a snapshot or another value shares these items.
    pub fn as_mut_slice(&mut self) -> Result<&mut [T], String> {
        let Value::Object(o) = &self.value else { unreachable!() };
        {
            let _heap = o.version.heap.lock();
            let x = o.slots[0];
            // One live reference, held by this wrapper alone. No other
            // value can acquire a reference during this exclusive borrow.
            unsafe {
                if *(x as *const i64) == HELD + 1 {
                    return Ok(std::slice::from_raw_parts_mut((x as usize + HEADER) as *mut T, len_of(x)));
                }
            }
        }
        self.value.slice_mut("")
    }
}

impl Script {
    /// Copy Rust numbers or named numeric records in once. Later calls borrow
    /// the same storage. The module must use exactly one matching list type.
    pub fn list<T: Flat + Copy>(&self, items: &[T]) -> Result<List<T>, String> {
        let name = T::declare(&mut crate::Declarations::default())?;
        let v = &self.version;
        let mut lists = v.lists.iter().enumerate().filter(|(_, &ty)| matches!(ty, Ty::Int | Ty::Float | Ty::Struct(_)) && v.show(ty) == name);
        let (l, _) = lists.next().ok_or_else(|| format!("there is no list of `{name}`"))?;
        if lists.next().is_some() {
            return Err(format!("more than one list type is named `{name}[]`"));
        }
        let l = l as u32;
        let rows = Rows::new::<T>(v, l)?;
        let value = {
            let _heap = v.heap.lock();
            unsafe {
                let x = rows.list(items);
                enough().inspect_err(|_| rt_release(x))?;
                if len_of(x) != items.len() {
                    rt_release(x);
                    return Err("not enough memory for this list".into());
                }
                Value::Object(Object::with(v, Ty::List(l), vec![x]))
            }
        };
        value.into_list()
    }
}

impl Value {
    /// Check a whole numeric list once for repeated use from Rust.
    pub fn into_list<T: Flat + Copy>(self) -> Result<List<T>, String> {
        self.slice::<T>("")?;
        Ok(List { value: self, item: std::marker::PhantomData })
    }
}

impl Value {
    fn list(&self) -> Result<&Object, String> {
        if let Value::Object(o) = self { Ok(o) } else { Err(format!("{self:?} holds no lists")) }
    }
    /// Borrows a list of numbers or numeric records in place. Use `""` for a list
    /// that is the value itself. Rust and the code must have identical layouts,
    /// including precision and field order. Use `read` when conversion is needed.
    pub fn slice<T: Flat + Copy>(&self, path: &str) -> Result<&[T], String> {
        let o = self.list()?;
        let _heap = o.version.heap.lock();
        unsafe {
            let (at, len) = o.lookup().numeric::<T>(path)?;
            // The borrowed root keeps every item alive and prevents writes through
            // any other value. The heap never moves a live allocation.
            Ok(std::slice::from_raw_parts(at, len))
        }
    }

    /// Borrows items for writing. A snapshot keeps its old items. Only the lists
    /// shared on the way to this one need copying. The length cannot change.
    pub fn slice_mut<T: Flat + Copy>(&mut self, path: &str) -> Result<&mut [T], String> {
        let Value::Object(o) = self else { return Err("this value holds no lists".into()) };
        let version = o.version.clone();
        let _heap = version.heap.lock();
        unsafe {
            // Check before detaching anything, including read-only map keys.
            let (_, len) = Lookup { access: Access::CheckWrite, ..o.lookup() }.numeric::<T>(path)?;
            if len == 0 {
                return Ok(&mut []);
            }
            let (_, x) = o.change(|lookup| lookup.items_for_access(path))?;
            let at = (x as usize + HEADER) as *mut T;
            // change restored the outside count. The exclusive root borrow and
            // uniqueness along the whole path exclude all other item accesses.
            Ok(std::slice::from_raw_parts_mut(at, len))
        }
    }
    /// How many items the list or map at a path has.
    pub fn len_at(&self, path: &str) -> Result<usize, String> {
        let o = self.list()?;
        let _heap = o.version.heap.lock();
        unsafe {
            let (ty, at) = o.lookup().find(path)?;
            if let Ty::List(_) | Ty::Map(_) = ty { Ok(len_of(at.get(0))) } else { Err(format!("{} isn't a list", place(path))) }
        }
    }
    /// Reads one field of all items of a list. An empty path stands for this value itself, and an empty field name
    /// for whole items.
    pub fn read<T: Flat>(&self, list: &str, field: &str) -> Result<Vec<T>, String> {
        let o = self.list()?;
        let _heap = o.version.heap.lock();
        unsafe { o.lookup().column::<T, _>(list, field, |_, c| Ok(c.read())) }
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
                let (l, at) = o.list(list)?;
                let rows = Rows::new::<T>(&version, l)?;
                if rows.raw_cases {
                    version.check_cases(version.lists[l as usize], &items)?;
                }
                let new = rows.list(&items);
                enough().inspect_err(|_| rt_release(new))?;
                rt_release(at.get(0));
                at.set(0, new);
                return Ok(());
            }
            o.column::<T, _>(list, field, |ty, c| {
                if c.len != items.len() {
                    return Err(format!("{} has {} items, not {}", place(list), c.len, items.len()));
                }
                if let Some(ty) = ty {
                    version.check_cases(ty, &items)?;
                }
                c.replace(&items)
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
            let (l, at) = o.list(list)?;
            let v = o.version;
            let (old, item) = (at.get(0), v.lists[l as usize]);
            if let Some(i) = rows.iter().flatten().find(|&&i| i >= len_of(old)) {
                return Err(format!("there is no item `{i}` in a list of {}", len_of(old)));
            }
            let empty = if rows.contains(&None) { v.default_slots(item)? } else { vec![] };
            let new = jit_list(v.code().desc(l), rows.len() as i64);
            enough()?;
            let (from, to, kinds) = (v.items(old, item), v.items(new, item), v.slots(item));
            for (k, row) in rows.iter().enumerate() {
                let slots = match row {
                    Some(i) => {
                        let slots = from(*i).all(kinds.len());
                        retain(&kinds, &slots);
                        slots
                    }
                    None => empty.clone(),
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
        let s = &self.version.structs[self.struct_index(name).ok()?];
        Some(s.fields.iter().map(|f| (f.0.clone(), self.version.show(f.1))).collect())
    }
    /// Whether the code has `const FLOAT_BITS = 32`.
    pub fn single(&self) -> bool {
        self.version.single
    }
    /// The names of an enum's cases.
    pub fn cases(&self, name: &str) -> Option<Vec<String>> {
        let i = Self::type_index(name, "enum", self.version.enums.iter().map(|e| (e.name.as_str(), e.home[0].as_str()))).ok()?;
        let e = &self.version.enums[i];
        Some(e.cases.iter().map(|c| c.0.clone()).collect())
    }
    /// The types of a function's parameters, and what it returns. The new values of `ref` parameters come after that.
    pub fn signature(&self, name: &str) -> Option<(Vec<String>, String)> {
        let f = self.version.functions.get(name)?;
        Some((f.params.iter().map(|p| self.version.show(p.0)).collect(), f.gives.iter().map(|&t| self.version.show(t)).reduce(|a, b| a + ", " + &b).unwrap_or("nothing".into())))
    }
}

// ---- Calls that make nothing but the lists that they give ----

/// Keep small calls and conversions on the stack. A wide list needs scratch space once per column.
#[inline]
fn with_slots<const N: usize, R>(n: usize, f: impl FnOnce(&mut [i64]) -> R) -> R {
    if n > N {
        return f(&mut vec![0; n]);
    }
    let mut local = [MaybeUninit::<i64>::uninit(); N];
    f(zeros(&mut local[..n]))
}

const BAD_CASE: &str = "this enum has no case with that number. Use `cases!` to match the names";

/// A function whose types were compared with Rust's once, so that a call only copies numbers.
/// It stays the function of the code that it came from, also after a reload.
pub struct Quick<A, R> {
    version: Arc<Version>,
    call: Call,
    /// Which slots of the arguments the function doesn't take over, and that hold a text or a list.
    held: Vec<usize>,
    /// Which argument slots need rounding before the call, even without optimization.
    singles: Vec<usize>,
    /// Only arguments supplied through UncheckedCase need a range check.
    checks: Vec<(usize, Ty)>,
    refs: Vec<usize>,
    params: usize,
    gives: usize,
    /// The arguments that are lists or whole values, in order, and the same for the results.
    bigs: [Vec<Big>; 2],
    /// Which results are texts and lists that only get copied.
    ret: Vec<usize>,
    /// Which results are texts and lists that a `Value` takes over.
    whole: Vec<usize>,
    limit: i64,
    stamps: Vec<Stamp>,
    types: std::marker::PhantomData<fn(A) -> R>,
}

impl Script {
    /// Finds a function to call often. Parameters come as one value, or as a tuple.
    ///
    /// ```rust
    /// # fn example(rules: &koob::Script) -> Result<(), String> {
    /// # let mut at = [0.0; 3];
    /// let step = rules.quick::<([f32; 3], f64), [f32; 3]>("step")?;
    /// at = step.call((at, 1.0 / 60.0))?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// A slice stands for a list. The types of its items are only compared here as well:
    ///
    /// ```rust
    /// # fn example(rules: &koob::Script) -> Result<(), String> {
    /// # type Item = i64;
    /// # let near = vec![1_i64, 3];
    /// # let had = 0;
    /// let pick = rules.quick::<(&[Item], i64), i64>("pick")?;
    /// let best = pick.call((&near, had))?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// A `Value` stands for a whole struct, such as the state of a game with all of its lists, and a `Vec` for a list that
    /// comes back. What the function returns comes first, and then its `ref` parameters. With
    /// `function step(ref world: World, events: Event[]): Hit[]` in the code:
    ///
    /// ```rust
    /// # fn example(rules: &koob::Script, world: koob::Value) -> Result<(), String> {
    /// # use koob::Value;
    /// # type Event = i64;
    /// # type Hit = i64;
    /// # let events = vec![1_i64];
    /// let step = rules.quick::<(Value, &[Event]), (Vec<Hit>, Value)>("step")?;
    /// let (hits, world) = step.call((world, &events))?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// Pass `&Value` to keep the original even if a call fails. The rule shares lists until
    /// it changes them. For an in-place update, move the `Value` instead.
    ///
    /// Two fields of the same type, or two cases of an enum, that change places in the code go unnoticed here, unless Rust
    /// has names for them too, see `fields!` and `cases!`.
    pub fn quick<A: Args, R: Gives>(&self, name: &str) -> Result<Quick<A, R>, String> {
        let v = &self.version;
        let f = v.functions.get(name).ok_or_else(|| format!("there is no function `{name}`"))?;
        let slots = f.params.iter().flat_map(|&(ty, own)| v.slots(ty).into_owned().into_iter().map(move |s| (s, own)));
        let (mut held, mut singles) = (vec![], vec![]);
        for (k, (slot, own)) in slots.enumerate() {
            if slot.is_ref() && !own {
                held.push(k);
            }
            if v.single && slot == Slot::Float {
                singles.push(k);
            }
        }
        let (mut a, mut r) = (Takes::default(), Takes::default());
        A::takes(&mut a);
        R::gives(&mut r);
        let params: Vec<_> = f.params.iter().map(|p| p.0).collect();
        let mut checks = vec![];
        let (takes, mut refs, owned) = v.matching(&params, a, &mut checks).map_err(|why| format!("`{name}` takes {why}"))?;
        let (gives, ret, whole) = v.matching(&f.gives, r, &mut vec![]).map_err(|why| format!("`{name}` returns {why}"))?;
        // If a check fails, the call has yet to take ownership of any argument.
        refs.extend(owned);
        let [params, all] = [&params, &f.gives].map(|types| types.iter().map(|&t| v.count(t)).sum());
        Ok(Quick { version: v.clone(), call: f.call, held, singles, checks, refs, params, gives: all, bigs: [takes, gives], ret, whole, limit: self.limit, stamps: self.stamps.clone(), types: std::marker::PhantomData })
    }
}
impl Version {
    /// Compares what the code has with what Rust has. Gives the lists and whole values among it, and which of the slots are
    /// texts and lists outside of whole values.
    fn matching(self: &Arc<Self>, types: &[Ty], rust: Takes, checks: &mut Vec<(usize, Ty)>) -> Result<(Vec<Big>, Vec<usize>, Vec<usize>), String> {
        let kinds: Vec<Slot> = types.iter().flat_map(|&t| self.slots(t).into_owned()).collect();
        let code: Vec<Part> = kinds.iter().map(|&s| part(s)).collect();
        let here: Vec<Name> = types.iter().flat_map(|&t| self.paths(t)).collect();
        let (mut parts, mut names, mut bigs, mut whole) = (vec![], vec![], vec![], vec![]);
        let mut next = rust.bigs.into_iter().peekable();
        for (k, (p, n)) in rust.parts.into_iter().zip(rust.names).enumerate() {
            let at = parts.len();
            match next.next_if(|b| b.0 == k) {
                Some((_, None)) => {
                    let mut start = 0;
                    let ty = types.iter().find(|&&t| {
                        let from = start;
                        start += self.count(t);
                        from == at && start > from
                    });
                    let Some(&ty @ (Ty::Struct(_) | Ty::Enum(_) | Ty::List(_) | Ty::Map(_))) = ty else {
                        let what = ty.map_or("no whole value".into(), |&t| self.show(t));
                        return Err(format!("{what} where Rust has a `Value`, which stands for a whole struct, enum, list or map"));
                    };
                    let to = at + self.count(ty);
                    parts.extend(&code[at..to]);
                    names.extend_from_slice(&here[at..to]);
                    whole.extend(at..to);
                    bigs.push((at, Err(ty)));
                    continue;
                }
                Some((_, Some(fitting))) => bigs.push((at, Ok(fitting))),
                None => {}
            }
            parts.push(p);
            names.push(n);
        }
        if code != parts {
            return Err(other_type((&code, &here), (&parts, &names)).unwrap_or_else(|| format!("{code:?}, and not {parts:?}")));
        }
        if let Some(other) = other_name(&here, &names) {
            return Err(other);
        }
        let mut start = 0;
        for &ty in types {
            let end = start + self.count(ty);
            if names[start..end].iter().any(|n| n.number) {
                checks.push((start, ty));
            }
            start = end;
        }
        let items: Vec<_> = types.iter().flat_map(|&t| self.lists_in(t)).collect();
        let bigs = bigs.into_iter().map(|(at, big)| Ok(match big {
            Err(ty) => Big(Kind::Value(self.clone(), ty, self.slots(ty).into_owned())),
            Ok(fitting) => {
                let list = items[at].ok_or("a map, not a list")?;
                let rows = fitting(self, list).map_err(|why| format!("a list: {why}"))?;
                if rows.raw_cases {
                    checks.push((at, Ty::List(list)));
                }
                Big(Kind::List(rows))
            }
        })).collect::<Result<_, String>>()?;
        let (whole, ret) = (0..kinds.len()).filter(|&k| kinds[k].is_ref()).partition(|k| whole.contains(k));
        Ok((bigs, ret, whole))
    }
}
#[inline]
fn zeros(room: &mut [MaybeUninit<i64>]) -> &mut [i64] {
    if let [one] = room {
        one.write(0);
    } else {
        room.fill(MaybeUninit::new(0));
    }
    // Each of them has a value now.
    unsafe { &mut *(room as *mut [MaybeUninit<i64>] as *mut [i64]) }
}
impl<A: Args, R: Gives> Quick<A, R> {
    pub fn call(&self, args: A::With<'_>) -> Result<R, String> {
        with_slots::<128, _>(self.params + self.gives, |room| {
            let (from, to) = room.split_at_mut(self.params);
            self.run(args, from, to)
        })
    }
    fn run(&self, args: A::With<'_>, from: &mut [i64], to: &mut [i64]) -> Result<R, String> {
        // Dropping a value locks the heap, so this comes first.
        if A::wrong(&args, &mut Bigs { next: self.bigs[0].iter(), spare: None }) {
            return Err("a `Value` here isn't what the function takes, or comes from another version of the code. `adopt` carries it over".into());
        }
        let _heap = self.version.heap.lock();
        let mut bigs = Bigs { next: self.bigs[0].iter(), spare: None };
        A::fill(args, &mut bigs, &mut Sink(from.iter_mut()));
        // Until the call, the arguments that the heap has still belong to this function.
        let give_up = |from: &[i64], why| {
            self.refs.iter().for_each(|&i| unsafe { rt_release(from[i]) });
            Err(why)
        };
        if !self.refs.is_empty() {
            if let Err(why) = enough() {
                return give_up(from, why);
            }
        }
        for &(at, ty) in &self.checks {
            let v = &self.version;
            let valid = if let Ty::List(l) = ty {
                let item = v.lists[l as usize];
                let list = from[at];
                unsafe {
                    let row = v.items(list, item);
                    (0..len_of(list)).all(|i| {
                        let p = row(i);
                        v.cases_fit(item, 0, &|j| p.get(j))
                    })
                }
            } else {
                v.cases_fit(ty, at, &|i| from[i])
            };
            if !valid {
                return give_up(from, BAD_CASE.into());
            }
        }
        for &k in &self.singles {
            from[k] = (f64::from_bits(from[k] as u64) as f32 as f64).to_bits() as i64;
        }
        let mut report = Report::empty();
        let failed = unsafe { jit_call(self.call, self.limit, self.version.given.as_ptr(), from.as_ptr(), to.as_mut_ptr(), &mut report) } != 0;
        if failed {
            return Err(failure(&self.version, &self.stamps, report));
        }
        self.held.iter().for_each(|&k| unsafe { rt_release(from[k]) });
        bigs.next = self.bigs[1].iter();
        // Also if reading the result panics. Then no `Value` has what comes after that place.
        struct Done<'a>(&'a [usize], &'a [usize], &'a [i64], Source<'a>);
        impl Drop for Done<'_> {
            #[inline]
            fn drop(&mut self) {
                for &k in self.0 {
                    unsafe { rt_release(self.2[k]) }
                }
                // A whole value already read owns all its slots.
                let read = self.2.len() - self.3.0.len();
                for &k in self.1 {
                    if k >= read {
                        unsafe { rt_release(self.2[k]) }
                    }
                }
            }
        }
        let mut done = Done(&self.ret, &self.whole, to, Source(to.iter()));
        Ok(R::get(&mut done.3, &mut bigs))
    }
}


/// A numeric rule applied to many independent inputs in order. Obtained from
/// `Script::batch`. Binding and reloading work as for `Quick`.
pub struct Batch<A, R>(Quick<A, R>);

impl Script {
    /// Bind one rule for a slice of calls. Each row must consist entirely of
    /// 64-bit numbers, in slot order, without padding or conversions. For
    /// example, two integer arguments fit `[i64; 2]`. Use `quick` for other types.
    pub fn batch<A: Flat + Args + Copy, R: Flat + Gives + Copy>(&self, name: &str) -> Result<Batch<A, R>, String> {
        let quick = self.quick::<A, R>(name)?;
        let v = &self.version;
        let f = &v.functions[name];
        // The normal signature check includes names. Check actual storage
        // against the code as well: this path never calls Flat::give or take.
        fn direct<T: Flat>(v: &Version, types: impl Iterator<Item = Ty>) -> bool {
            let mut memory = vec![];
            T::memory(0, &mut memory);
            let slots = types.flat_map(|t| v.slots(t).into_owned());
            let mut count = 0;
            for slot in slots {
                let cell = match slot {
                    Slot::Int => Cell::Int,
                    Slot::Float if !v.single => Cell::Float,
                    _ => return false,
                };
                if memory.get(count) != Some(&(count * 8, Some(cell))) {
                    return false;
                }
                count += 1;
            }
            count > 0 && memory.len() == count && size_of::<T>() == count * 8 && align_of::<T>() >= align_of::<i64>()
        }
        if !direct::<A>(v, f.params.iter().map(|p| p.0)) || !direct::<R>(v, f.gives.iter().copied()) {
            return Err(format!("`{name}` needs contiguous 64-bit numbers for a batch. Use quick for conversions"));
        }
        Ok(Batch(quick))
    }
}

impl<A, R> Batch<A, R> {
    /// Fill one output per input. Stops at the first error and reports its
    /// zero-based index. Only earlier rows have complete results. Later rows
    /// stay untouched. Each call gets the script's step limit at binding.
    pub fn call(&self, input: &[A], output: &mut [R]) -> Result<(), String> {
        extern "C" {
            fn jit_batch(call: Call, steps: i64, given: *const i64, input: *const u8, output: *mut u8,
                         len: usize, in_bytes: usize, out_bytes: usize, index: *mut usize, report: *mut Report) -> i32;
        }
        if input.len() != output.len() {
            return Err(format!("{} batch inputs need as many outputs, got {}", input.len(), output.len()));
        }
        if input.is_empty() {
            return Ok(());
        }
        let q = &self.0;
        let _heap = q.version.heap.lock();
        let mut report = Report::empty();
        let mut index = 0;
        // Binding verified complete numeric rows. The slices cannot overlap,
        // and every result bit pattern is valid even if the call stops early.
        let error = unsafe {
            jit_batch(q.call, q.limit, q.version.given.as_ptr(), input.as_ptr().cast(), output.as_mut_ptr().cast(),
                      input.len(), size_of::<A>(), size_of::<R>(), &mut index, &mut report)
        };
        if error != 0 {
            return Err(format!("batch item {index}: {}", failure(&q.version, &q.stamps, report)));
        }
        Ok(())
    }
}
