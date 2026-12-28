//! Type and effect checker. A function has to declare each effect that it reaches, so
//! the signatures alone say which tests are deterministic.
pub use crate::layout::*;
use crate::grow::*;
use crate::syntax::rewrite::{Put, Rewrite};
use crate::syntax::*;
use std::cell::{self, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

// The live compiler numbers block parameters and call results with 16 bits. Check
// while expanding fields too, since a few nested pairs can double in size at each level.
fn check_width(line: u32, slots: usize, what: &str) -> Res<()> {
    if slots > u16::MAX as usize {
        return err(line, format!("{what} needs more than 65535 values including nested fields. Put some of them in a list"));
    }
    Ok(())
}

pub struct StructInfo {
    pub name: Sym,
    /// Name, type and first slot.
    pub fields: Later<(Sym, Ty, usize)>,
    pub slots: Later<Slot>,
    laid: cell::Cell<Laid>,
}

/// How far the compiler is with what a type consists of.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Laid {
    #[default]
    No,
    Now,
    Yes,
}

/// The first slot says which case it is. The cases share the slots after it, and the ones
/// that a case doesn't use hold 0, "" or an empty list, so equal values have equal slots.
pub struct EnumInfo {
    pub name: Sym,
    pub cases: Later<Case>,
    pub slots: Later<Slot>,
    laid: cell::Cell<Laid>,
}

pub struct Case {
    pub name: Sym,
    /// The type and the first slot of each value that it holds.
    pub fields: Vec<(Ty, usize)>,
    /// Which of them hold the enum itself. Such a value is in a list of its own, and `fields`
    /// has the list's type.
    pub boxed: Vec<bool>,
}

impl EnumInfo {
    pub fn find(&self, case: Sym) -> Option<usize> {
        self.cases.iter().position(|c| c.name == case)
    }
}

#[derive(Default)]
pub struct Types {
    pub structs: Grow<StructInfo>,
    pub enums: Grow<EnumInfo>,
    /// What each list type holds.
    lists: RefCell<Vec<Ty>>,
    arrays: RefCell<Vec<Array>>,
    /// The types of each map type's keys and values.
    maps: RefCell<Vec<(Ty, Ty)>>,
}

impl Types {
    pub(crate) fn array(&self, a: u32) -> Array {
        self.arrays.borrow()[a as usize]
    }
    pub fn array_count(&self) -> u32 {
        self.arrays.borrow().len() as u32
    }
    pub(crate) fn array_of(&self, a: Array) -> Ty {
        let mut all = self.arrays.borrow_mut();
        let i = all.iter().position(|x| *x == a).unwrap_or_else(|| {
            all.push(a);
            all.len() - 1
        });
        Ty::Array(i as u32)
    }
    pub fn list_of(&self, t: Ty) -> Ty {
        let mut l = self.lists.borrow_mut();
        let i = l.iter().position(|&x| x == t).unwrap_or_else(|| {
            l.push(t);
            l.len() - 1
        });
        Ty::List(i as u32)
    }
    pub fn item(&self, list: u32) -> Ty {
        self.lists.borrow()[list as usize]
    }
    pub fn map_of(&self, key: Ty, value: Ty) -> Ty {
        let mut m = self.maps.borrow_mut();
        let i = m.iter().position(|&x| x == (key, value)).unwrap_or_else(|| {
            m.push((key, value));
            m.len() - 1
        });
        Ty::Map(i as u32)
    }
    pub fn map(&self, m: u32) -> (Ty, Ty) {
        self.maps.borrow()[m as usize]
    }
    /// The list types that a map consists of.
    pub fn map_lists(&self, m: u32) -> [u32; 2] {
        let (k, v) = self.map(m);
        [k, v].map(|t| {
            let Ty::List(l) = self.list_of(t) else { unreachable!() };
            l
        })
    }
    pub fn map_count(&self) -> u32 {
        self.maps.borrow().len() as u32
    }
    pub fn list_count(&self) -> u32 {
        self.lists.borrow().len() as u32
    }
    fn width(&self, t: Ty) -> usize {
        match t {
            Ty::Struct(s) => self.structs[s as usize].slots.len(),
            Ty::Enum(e) => self.enums[e as usize].slots.len(),
            Ty::Array(i) => {
                let a = self.array(i);
                a.len.saturating_mul(self.width(a.item))
            }
            Ty::Map(_) => 2,
            Ty::Unit | Ty::Never | Ty::Empty => 0,
            _ => 1,
        }
    }
    pub fn slots(&self, t: Ty) -> Vec<Slot> {
        match t {
            Ty::Int => vec![Slot::Int],
            Ty::Bool => vec![Slot::Byte],
            Ty::Enum(e) => self.enums[e as usize].slots.to_vec(),
            Ty::Float => vec![Slot::Float],
            Ty::Text => vec![Slot::Text],
            Ty::Array(i) => {
                let a = self.array(i);
                self.slots(a.item).repeat(a.len)
            }
            Ty::List(l) => vec![Slot::List(l)],
            Ty::Map(m) => self.map_lists(m).map(Slot::List).to_vec(),
            Ty::Struct(s) => self.structs[s as usize].slots.to_vec(),
            Ty::Unit | Ty::Never | Ty::Empty => vec![],
        }
    }
    /// Whether `t` is an enum whose cases hold no values.
    pub fn plain_enum(&self, t: Ty) -> bool {
        matches!(t, Ty::Enum(e) if self.enums[e as usize].slots.len() == 1)
    }
    /// The type of a case's `k`th value, as the code sees it.
    pub fn held(&self, c: &Case, k: usize) -> Ty {
        match c.fields[k].0 {
            Ty::List(l) if c.boxed[k] => self.item(l),
            t => t,
        }
    }
    /// Whether a value of type `t` can have one of type `part` in it, or is one.
    fn contains(&self, t: Ty, part: Ty, seen: &mut Vec<Ty>) -> bool {
        if t == part || seen.contains(&t) {
            return t == part;
        }
        seen.push(t);
        match t {
            Ty::Array(i) => self.contains(self.array(i).item, part, seen),
            Ty::List(l) => self.contains(self.item(l), part, seen),
            Ty::Map(m) => self.contains(self.map(m).0, part, seen) || self.contains(self.map(m).1, part, seen),
            Ty::Struct(s) => self.structs[s as usize].fields.iter().any(|f| self.contains(f.1, part, seen)),
            Ty::Enum(e) => self.enums[e as usize].cases.iter().flat_map(|c| &c.fields).any(|f| self.contains(f.0, part, seen)),
            _ => false,
        }
    }
    pub fn field(&self, s: u32, name: Sym) -> Option<(Ty, usize)> {
        self.structs[s as usize].fields.iter().find(|f| f.0 == name).map(|f| (f.1, f.2))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Global {
    /// Implemented by a runtime function.
    Builtin(usize),
    /// A builtin that takes more than one type.
    Special(Special),
    Func(usize),
    Struct(u32),
    Enum(u32),
    Const(usize),
    /// Something with type parameters. The code only has what is made out of it.
    Generic(usize),
}

pub enum Generic<'a> {
    Func(&'a Func),
    Struct(&'a Struct),
    Enum(&'a Enum),
}
impl<'a> Generic<'a> {
    pub fn types(&self) -> &'a [TypeParam] {
        match self {
            Generic::Func(f) => &f.types,
            Generic::Struct(s) => &s.types,
            Generic::Enum(e) => &e.types,
        }
    }
    pub fn name(&self) -> Sym {
        match self {
            Generic::Func(f) => f.name,
            Generic::Struct(s) => s.name,
            Generic::Enum(e) => e.name,
        }
    }
    pub fn line(&self) -> u32 {
        match self {
            Generic::Func(f) => f.line,
            Generic::Struct(s) => s.line,
            Generic::Enum(e) => e.line,
        }
    }
    pub fn print(&self) -> &'a Print {
        match self {
            Generic::Func(f) => &f.print,
            Generic::Struct(s) => &s.print,
            Generic::Enum(e) => &e.print,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Special {
    Text, Print, Min, Max, Abs, Hash, Sort, SortBy, Float, Int, Floor, Ceil, Round, Trunc, Has, Get, Map, Filter, Any, All, Position, Sum,
    Reduce, Fill, ToList, Includes, IndexOf, Slice, Reverse, CharCode,
}

impl Special {
    /// These take a list and `x => value`.
    pub fn each(self) -> bool {
        matches!(self, Special::Map | Special::Filter | Special::Any | Special::All | Special::Position | Special::Sum | Special::SortBy)
    }
    /// Whether a program can have its own function with this name.
    fn replaceable(self) -> bool {
        self.each() || self as u8 >= Special::Reduce as u8
    }
    fn rounds(self) -> bool {
        matches!(self, Special::Floor | Special::Ceil | Special::Round | Special::Trunc)
    }
}

pub const SPECIALS: [(&str, Special); 31] = [
    ("String", Special::Text), ("console.log", Special::Print), ("Math.min", Special::Min),
    ("Math.max", Special::Max), ("Math.abs", Special::Abs), ("hash", Special::Hash),
    ("sort", Special::Sort), ("sortBy", Special::SortBy), ("Number", Special::Float), ("int", Special::Int),
    ("Math.floor", Special::Floor), ("Math.ceil", Special::Ceil), ("Math.round", Special::Round), ("Math.trunc", Special::Trunc),
    ("has", Special::Has), ("get", Special::Get), ("map", Special::Map),
    ("filter", Special::Filter), ("some", Special::Any), ("every", Special::All),
    ("findIndex", Special::Position), ("sum", Special::Sum), ("reduce", Special::Reduce),
    ("includes", Special::Includes), ("indexOf", Special::IndexOf), ("slice", Special::Slice),
    ("fill", Special::Fill), ("toList", Special::ToList),
    ("reverse", Special::Reverse), ("charCodeAt", Special::CharCode), ("toString", Special::Text),
];

pub fn belongs(name: &str) -> String {
    format!("`{name}` belongs to the language, so this needs another name, such as `{name}_`")
}
/// Those that a program can have its own function in place of.
pub fn replaceable() -> impl Iterator<Item = (&'static str, Special)> {
    SPECIALS.into_iter().filter(|s| s.1.replaceable())
}

const T: Ty = Ty::Text;
const I: Ty = Ty::Int;
const F: Ty = Ty::Float;

/// Builtins whose result is a list of what the table says.
pub const LISTS: [&str; 2] = ["args", "list_files"];
/// (name, parameters, result, effects, the runtime function's name after `rt_`)
pub const BUILTINS: [(&str, &[Ty], Ty, Effects, &str); 37] = [
    ("Date.now", &[], I, 1, "now"),
    ("sleep", &[I], Ty::Unit, 1, "sleep"),
    ("randomInt", &[I], I, 2, "random"),
    ("readFile", &[T], T, 4, "read_file"),
    ("writeFile", &[T, T], Ty::Unit, 4, "write_file"),
    ("fileExists", &[T], Ty::Bool, 4, "file_exists"),
    ("isTextFile", &[T], Ty::Bool, 4, "text_file"),
    ("readInput", &[], T, 8, "read_input"),
    ("listFiles", &[T], T, 4, "list_files"),
    ("args", &[], T, 8, "args"),
    ("console.error", &[T], Ty::Unit, 8, "print_error"),
    ("clear", &[I], Ty::Unit, 16, "clear"),
    ("rect", &[F, F, F, F, I], Ty::Unit, 16, "rect"),
    ("circle", &[F, F, F, I], Ty::Unit, 16, "circle"),
    ("label", &[F, F, F, I, T], Ty::Unit, 16, "label"),
    ("pie", &[F, F, F, F, F, I], Ty::Unit, 16, "pie"),
    ("picture", &[T, F, F, F, F, F], Ty::Unit, 16, "picture"),
    ("line", &[F, F, F, F, F, I], Ty::Unit, 16, "line"),
    // What `drive` uses.
    ("Play.game", &[I], Ty::Unit, 0, "play_game"),
    ("Play.step", &[], Ty::Unit, 0, "play_step"),
    ("Play.record", &[], Ty::Unit, 16, "play_record"),
    ("Play.picture", &[T], Ty::Unit, 16, "play_picture"),
    ("tone", &[F, F, F, F], Ty::Unit, 32, "tone"),
    ("Math.sqrt", &[F], F, 0, "sqrt"),
    ("Math.sin", &[F], F, 0, "sin"),
    ("Math.cos", &[F], F, 0, "cos"),
    ("Math.atan2", &[F, F], F, 0, "atan2"),
    ("Math.exp", &[F], F, 0, "exp"),
    ("Math.log", &[F], F, 0, "ln"),
    ("Math.pow", &[F, F], F, 0, "pow"),
    ("noise", &[I], F, 0, "noise"),
    ("String.fromCodePoint", &[I], T, 0, "char"),
    ("isInt", &[T], Ty::Bool, 0, "is_int"),
    ("parseInt", &[T], I, 0, "parse_int"),
    ("isNumber", &[T], Ty::Bool, 0, "is_float"),
    ("parseFloat", &[T], F, 0, "checked_float"),
    ("Number.parseFloat", &[T], F, 0, "checked_float"),
];

pub struct Signature {
    /// Name, type, and whether the function changes it, so that it needs a copy of its own.
    pub params: Vec<(Sym, Ty, bool)>,
    /// Which parameters are the caller's variables. A call hands their values over, and gets
    /// the new ones back after what the function returns.
    pub refs: Vec<usize>,
    pub ret: Ty,
}

impl Signature {
    /// What comes back to someone outside of the program: `update(ref world: World)` gives a
    /// World, just as `update(world: World): World` does. `None` if that would be more than one thing.
    pub fn gives(&self) -> Option<Ty> {
        match (self.ret, &self.refs[..]) {
            (t, []) => Some(t),
            (Ty::Unit, &[i]) => Some(self.params[i].1),
            _ => None,
        }
    }
    /// All of that: what the function returns, and then the new value of each of the caller's variables.
    pub fn all(&self) -> Vec<Ty> {
        std::iter::once(self.ret).chain(self.refs.iter().map(|&i| self.params[i].1)).filter(|&t| t != Ty::Unit).collect()
    }
}

/// A function that another one gets.
pub struct Given {
    /// Its parameters, and which of them are the caller's variables.
    params: Vec<(Ty, bool)>,
    ret: Ty,
    uses: Effects,
    /// The function's number, or `None` if this only stands for any function with these types. Its first
    /// parameters are `taken`.
    pub func: Option<usize>,
    /// What it takes from around it, and whether it changes that.
    pub taken: Vec<(Sym, Ty, bool)>,
}
impl Given {
    pub fn changes(&self) -> bool {
        self.taken.iter().any(|t| t.2)
    }
}

static PROGRAMS: AtomicU32 = AtomicU32::new(1);

#[derive(Default)]
struct Sizes {
    known: HashMap<Sym, i64>,
    needed: cell::Cell<Option<Sym>>,
}

pub struct Program<'a> {
    /// Those that a file has come first, and then those that are made out of `generics`. The same
    /// goes for structs and enums.
    pub funcs: Grow<(usize, Of<'a, Func>)>,
    pub signatures: Grow<Signature>,
    pub tests: Vec<(usize, &'a Test)>,
    pub rules: Vec<(usize, &'a Rule)>,
    pub consts: Vec<(usize, &'a Const)>,
    pub tables: crate::tables::Tables,
    pub structs: Grow<(usize, Of<'a, Struct>)>,
    pub enums: Grow<(usize, Of<'a, Enum>)>,
    /// What has type parameters.
    pub generics: Vec<(usize, Generic<'a>)>,
    /// What was made out of them so far, for these types.
    made: RefCell<HashMap<(usize, Vec<Ty>), Global>>,
    /// Those whose types are being looked at.
    asking: RefCell<Vec<(usize, Vec<Ty>)>>,
    /// The same the other way around.
    from: RefCell<HashMap<Global, (usize, Vec<Ty>)>>,
    /// What stands for a type parameter while a definition is checked. All that is known about it
    /// is its fields.
    stand_ins: RefCell<HashSet<u32>>,
    /// How many structs and enums are laid out.
    laid: cell::Cell<(usize, usize)>,
    pub by_name: HashMap<Sym, Global>,
    /// The names that each file sees. One that isn't in here sees all.
    sees: HashMap<usize, &'a HashMap<Sym, Sym>>,
    pub changing: Changing,
    pub names: &'a Names,
    sources: Vec<&'a File>,
    sizing: Option<&'a Sizes>,
    pub types: Types,
    pub len: Sym,
    /// Types that a definition uses without naming them: whether it is a test, its number, and
    /// the struct.
    pub inferred: RefCell<Vec<(bool, usize, u32)>>,
    /// The functions made out of generic ones that a definition calls: whether it is a test, its
    /// number, and the function.
    pub calls: RefCell<Vec<(bool, usize, usize)>>,
    /// What functions are when they are given to other functions, by the struct that stands for each.
    /// The struct holds what the function uses from around it.
    pub given: RefCell<HashMap<u32, Rc<Given>>>,
    /// Those that only a name stands for: the function, its parameters, and the struct.
    named: RefCell<HashMap<(Sym, Vec<(Ty, bool)>, Ty), u32>>,
    /// What the checker wrote in the place of such functions, and of calls of them.
    written: Grow<Expr>,
    /// The number of this program, which none before it had.
    stamp: u32,
    /// The names of functions that get others, and of those.
    pub calls_given: HashSet<Sym>,
    /// How many of them each function or test has.
    counts: RefCell<HashMap<(bool, usize), u32>>,
    /// What each handler takes from around it: the names in its body, and their types.
    pub captures: RefCell<HashMap<Sym, Vec<(Sym, Ty)>>>,
    /// The name of a page's state, which is the parameter of `view`.
    pub state: Option<Sym>,
    /// Whether each Float result is rounded to 32 bits, which `const FLOAT_BITS = 32;` asks for.
    pub single: bool,
}

fn err<T>(line: u32, msg: String) -> Res<T> {
    Err(Error { line, msg })
}

impl<'a> Program<'a> {
    /// How the items of a list type are stored.
    pub fn layout(&self, list: u32) -> Layout {
        layout(&self.types.slots(self.types.item(list)), self.single)
    }
    /// Whether a list of this type can hold a decimal somewhere.
    pub fn floats(&self, list: u32) -> bool {
        let (mut seen, mut next) = (HashSet::from([list]), vec![list]);
        while let Some(l) = next.pop() {
            for s in self.types.slots(self.types.item(l)) {
                match s {
                    Slot::Float => return true,
                    Slot::List(l) if seen.insert(l) => next.push(l),
                    _ => {}
                }
            }
        }
        false
    }
    /// The name of the function that `space.name(...)` calls, if `space` isn't a value.
    pub fn spaced(&self, space: Sym, name: Sym) -> Option<Sym> {
        let full = self.names.find(&format!("{}.{}", self.names.get(space), self.names.get(name)))?;
        matches!(self.by_name.get(&full), Some(Global::Func(_))).then_some(full)
    }
    /// The arguments that a call changes. `None` if it isn't a call, or changes none.
    pub fn changes_args<'e>(&self, e: &'e Kind) -> Option<Vec<&'e Expr>> {
        self.changing.args(self.names, e)
    }
    pub fn show(&self, t: Ty) -> String {
        match t {
            Ty::Array(i) => {
                let a = self.types.array(i);
                let size = if a.index == Ty::Int { a.len.to_string() } else { self.show(a.index) };
                format!("{}[{size}]", self.show(a.item))
            }
            Ty::List(l) => format!("{}[]", self.show(self.types.item(l))),
            Ty::Map(m) => {
                let (k, v) = self.types.map(m);
                format!("Record<{}, {}>", self.show(k), self.show(v))
            }
            Ty::Struct(s) => match self.given.borrow().get(&s) {
                Some(g) => {
                    let params: Vec<_> = g.params.iter().map(|q| format!("{}{}", if q.1 { "ref " } else { "" }, self.show(q.0))).collect();
                    format!("a function ({}) => {}", params.join(", "), if g.ret == Ty::Unit { "void".into() } else { self.show(g.ret) })
                }
                None => self.named(self.types.structs[s as usize].name, Global::Struct(s)),
            },
            Ty::Enum(e) => self.named(self.types.enums[e as usize].name, Global::Enum(e)),
            Ty::Unit => "nothing".into(),
            Ty::Empty => "an empty list".into(),
            Ty::Int => "int".into(),
            Ty::Float => "number".into(),
            Ty::Bool => "boolean".into(),
            Ty::Text => "string".into(),
            Ty::Never => "never".into(),
        }
    }
    /// Puts `new` in the place of `e`.
    fn write(&self, e: &Expr, new: Expr) -> &Expr {
        let i = self.written.push(new);
        e.made.set(i as u32);
        e.by.set(self.stamp);
        &self.written[i]
    }
    /// What the checker wrote in the place of `e`.
    pub fn written(&self, e: &Expr) -> Option<&Expr> {
        (e.by.get() == self.stamp).then(|| &self.written[e.made.get() as usize])
    }
    /// What sets a type apart from all others, for hashes.
    pub fn tag(&self, t: Ty) -> String {
        match t {
            Ty::Struct(s) if self.given.borrow().contains_key(&s) => format!("{:?}", self.structs[s as usize].1.print.tokens),
            _ => self.show(t),
        }
    }
    /// `Pair<int, string>`, or only the name of something without type parameters.
    pub fn named(&self, name: Sym, g: Global) -> String {
        let name = self.names.get(name);
        match self.from.borrow().get(&g) {
            Some((_, types)) => format!("{name}<{}>", types.iter().map(|&t| self.show(t)).collect::<Vec<_>>().join(", ")),
            None => name.into(),
        }
    }
    /// The same as it is written, for those outside.
    pub fn shown(&self, name: Sym, g: Global) -> String {
        let mut parts = self.named(name, g);
        while let Some(i) = parts.find(Names::TAG) {
            let digits = parts[i + 1..].bytes().take_while(|c| c.is_ascii_digit()).count();
            parts.replace_range(i..i + 1 + digits, "");
        }
        parts
    }
    /// The types that something was made for, if it was made out of something with type parameters.
    pub fn made_for(&self, g: Global) -> Option<Vec<Ty>> {
        self.from.borrow().get(&g).map(|f| f.1.clone())
    }
    /// Whether two names are written alike, also if they are in different files.
    pub fn same(&self, a: Sym, b: Sym) -> bool {
        a == b || self.names.plain(a) == self.names.plain(b)
    }
    /// Whether function `i` was made out of one with type parameters, so no name stands for it alone.
    pub fn is_made(&self, i: usize) -> bool {
        matches!(self.funcs[i].1, Of::Made(_))
    }
    /// Existing programs may define fill(from, to). Keep such calls working
    /// while allowing the one-argument initializer in an array context.
    pub fn array_fill(&self, n: Sym, count: usize, want: Ty) -> bool {
        if count != 1 || !matches!(want, Ty::Array(_)) || self.names.get(n) != "fill" { return false; }
        let f = match self.by_name.get(&n) {
            Some(&Global::Func(i)) => &*self.funcs[i].1,
            Some(&Global::Generic(k)) => match &self.generics[k].1 {
                Generic::Func(f) => f,
                _ => return false,
            },
            _ => return false,
        };
        f.params.get(1).is_some_and(|q| q.default.is_none())
    }
    /// Initializers have already run. A script needs their values, never their code.
    pub fn runtime_functions(&self) -> impl Iterator<Item = usize> + use<'_, 'a> {
        (0..self.funcs.len()).filter(|&i| {
            !self.is_made(i) || !matches!(self.by_name.get(&self.funcs[i].1.name), Some(Global::Const(_)))
        })
    }
    /// The linker leaves an untagged name only where a caller can pick one definition.
    pub fn entry_name(&self, i: usize) -> Option<&str> {
        let name = self.names.get(self.funcs[i].1.name);
        (!self.is_made(i) && (!name.contains(Names::TAG) || name.starts_with(MADE))).then_some(name)
    }
    /// A type that every program with HTML has.
    fn page_type(&self, name: &str) -> Ty {
        match self.names.find_builtin(name).or_else(|| self.names.find(name)).and_then(|n| self.by_name.get(&n)) {
            Some(&Global::Struct(i)) => Ty::Struct(i),
            Some(&Global::Enum(i)) => Ty::Enum(i),
            _ => Ty::Unit,
        }
    }
    /// Makes sure that a map can have keys of this type.
    fn key(&self, k: Ty, line: u32) -> Res<()> {
        let plain = |e: u32| self.enums[e as usize].1.cases.iter().all(|c| c.1.is_empty());
        if !matches!(k, Ty::Int | Ty::Text) && !matches!(k, Ty::Enum(e) if plain(e)) {
            return err(line, format!("a map's keys can be int, string or an enum without values, not {}", self.show(k)));
        }
        Ok(())
    }
    // Sizes are needed before function signatures or table initializers exist.
    fn fixed_int(e: &Expr, name: &impl Fn(Sym) -> Option<i64>) -> Option<i64> {
        let value = |e| Self::fixed_int(e, name);
        match &e.kind {
            Kind::Int(n) => Some(*n),
            Kind::Neg(x) => value(x)?.checked_neg(),
            Kind::Var(n) => name(*n),
            Kind::Bin(op, x, y) => {
                let (a, b) = (value(x)?, value(y)?);
                match op {
                    Op::Add => a.checked_add(b),
                    Op::Sub => a.checked_sub(b),
                    Op::Mul => a.checked_mul(b),
                    Op::Rem => a.checked_rem(b),
                    _ => None,
                }
            }
            _ => None,
        }
    }
    /// Types can depend on a computed constant before any signatures exist.
    /// Check just its dependencies, using the ordinary evaluator. A program that
    /// in turn needs this layout cannot determine its own size.
    fn integer_constant(&self, i: usize) -> Option<i64> {
        let c = self.consts[i].1;
        if c.ty.is_none() {
            if let Kind::Int(n) = c.value.kind { return Some(n); }
        }
        if let Some(&n) = self.tables.numbers.borrow().get(&i) { return Some(n); }
        if let Some(s) = self.sizing {
            if let Some(&n) = s.known.get(&c.name) {
                self.tables.numbers.borrow_mut().insert(i, n);
                return Some(n);
            }
            s.needed.set(Some(c.name));
            return None;
        }
        // A size may be computed from an array whose size also needs
        // evaluating. Finish the inner size first without recursive checks.
        let mut sizes = Sizes::default();
        for (&k, &n) in self.tables.numbers.borrow().iter() {
            sizes.known.insert(self.consts[k].1.name, n);
        }
        let mut pending = vec![c.name];
        while let Some(&name) = pending.last() {
            if sizes.known.contains_key(&name) {
                pending.pop();
            } else if let Some(values) = self.compute_sizes(name, &sizes) {
                if !values.contains_key(&name) { return None; }
                sizes.known.extend(values);
            } else {
                let next = sizes.needed.take()?;
                if pending.contains(&next) { return None; }
                pending.push(next);
            }
        }
        let mut numbers = self.tables.numbers.borrow_mut();
        for (name, n) in sizes.known {
            if let Some(&Global::Const(j)) = self.by_name.get(&name) {
                numbers.insert(j, n);
            }
        }
        numbers.get(&i).copied()
    }
    fn compute_sizes(&self, name: Sym, sizes: &Sizes) -> Option<HashMap<Sym, i64>> {
        let mut names = HashSet::new();
        let mut todo = vec![name];
        todo.extend(self.consts.iter().filter(|(_, c)| self.names.plain(c.name) == "FLOAT_BITS").map(|(_, c)| c.name));
        while let Some(n) = todo.pop() {
            if !names.insert(n) { continue; }
            let print = match self.by_name.get(&n) {
                Some(&Global::Func(f)) => &self.funcs[f].1.print,
                Some(&Global::Generic(g)) => self.generics[g].1.print(),
                Some(&Global::Struct(s)) => &self.structs[s as usize].1.print,
                Some(&Global::Enum(e)) => &self.enums[e as usize].1.print,
                Some(&Global::Const(i)) => &self.consts[i].1.print,
                _ => continue,
            };
            todo.extend(&print.names);
        }
        let files: Vec<_> = self.sources.iter().map(|f| File {
            file: f.file,
            funcs: f.funcs.iter().filter(|x| names.contains(&x.name)).cloned().collect(),
            structs: f.structs.iter().filter(|x| names.contains(&x.name)).cloned().collect(),
            enums: f.enums.iter().filter(|x| names.contains(&x.name)).cloned().collect(),
            consts: f.consts.iter().filter(|x| names.contains(&x.name)).cloned().collect(),
            ..File::default()
        }).collect();
        let p = check_program(&files.iter().collect::<Vec<_>>(), self.names, None, Some(sizes)).ok()?;
        let mut numbers = HashMap::new();
        for (k, (_, source)) in p.consts.iter().enumerate() {
            if p.tables.types[k].get() == Some(Ty::Int) && p.tables.init[k].is_some() {
                numbers.insert(source.name, p.tables.values[k][0]);
            }
        }
        Some(numbers)
    }
    fn array_width(&self, t: Ty) -> usize {
        match t {
            Ty::Array(i) => {
                let a = self.types.array(i);
                a.len.saturating_mul(self.array_width(a.item))
            }
            Ty::Struct(s) if self.types.structs[s as usize].laid.get() != Laid::Yes => 1,
            Ty::Enum(e) if self.types.enums[e as usize].laid.get() != Laid::Yes => 1,
            _ => self.types.width(t).max(1),
        }
    }
    pub fn resolve(&self, t: &TypeExpr, line: u32) -> Res<Ty> {
        match t {
            TypeExpr::Array(t, size) => {
                let item = self.resolve(t, line)?;
                let (index, n) = match *size {
                    Size::Count(n) => (Ty::Int, n),
                    Size::Name(n) => match self.by_name.get(&n) {
                        Some(&Global::Enum(e)) => {
                            let info = &self.enums[e as usize].1;
                            if info.cases.iter().any(|(_, fields)| !fields.is_empty()) {
                                return err(line, format!("`{}` has cases with values. An array index needs cases without values", self.names.get(n)));
                            }
                            (Ty::Enum(e), info.cases.len() as i64)
                        }
                        Some(&Global::Const(i)) => (Ty::Int, self.integer_constant(i)
                            .ok_or_else(|| Error { line, msg: format!("`{}` needs to be a whole-number constant to size an array", self.names.get(n)) })?),
                        _ => return err(line, format!("`{}` is not a constant or an enum for an array size", self.names.get(n))),
                    },
                };
                if !(1..=65535).contains(&n) {
                    return err(line, "an array size must be between 1 and 65535".into());
                }
                let ty = self.types.array_of(Array { item, index, len: n as usize });
                check_width(line, self.array_width(ty), "this array")?;
                Ok(ty)
            }
            TypeExpr::List(t) => Ok(self.types.list_of(self.resolve(t, line)?)),
            TypeExpr::Map(k, v) => {
                let (k, v) = (self.resolve(k, line)?, self.resolve(v, line)?);
                self.key(k, line)?;
                Ok(self.types.map_of(k, v))
            }
            TypeExpr::Known(t) => Ok(*t),
            TypeExpr::Func(..) => err(line, "only a parameter can be a function. A list, a field or a variable holds data, such as an enum, and `match` picks what to do".into()),
            TypeExpr::With(n, types) => {
                let types = types.iter().map(|t| self.resolve(t, line)).collect::<Res<Vec<_>>>()?;
                match (self.names.get(*n), self.by_name.get(n)) {
                    (_, Some(&Global::Generic(k))) if !matches!(self.generics[k].1, Generic::Func(_)) => self.type_for(k, types, line),
                    (name @ ("int" | "number" | "boolean" | "string"), _) | (name, Some(Global::Struct(_) | Global::Enum(_))) => err(line, format!("`{name}` has no type parameters")),
                    ("Map" | "HashMap" | "Dict", _) => err(line, "a map is `Record<string, int>`, and starts as `{}`".into()),
                    ("Set" | "HashSet", _) => err(line, "a set is `Record<string, boolean>`, and starts as `{}`".into()),
                    ("List" | "Vec", _) => err(line, "a list is `int[]`, and starts as `[]`".into()),
                    (name, _) => err(line, format!("there is no type `{name}`")),
                }
            }
            TypeExpr::Name(n) => match (self.names.get(*n), self.by_name.get(n)) {
                (_, Some(&Global::Struct(i))) => Ok(Ty::Struct(i)),
                (_, Some(&Global::Enum(i))) => Ok(Ty::Enum(i)),
                (name, Some(&Global::Generic(k))) if !matches!(self.generics[k].1, Generic::Func(_)) => {
                    let ints = vec!["int"; self.generics[k].1.types().len()].join(", ");
                    err(line, format!("say what `{name}` is made for, as in `{name}<{ints}>`"))
                }
                ("int", _) => Ok(Ty::Int),
                ("number", _) => Ok(Ty::Float),
                ("boolean" | "bool", _) => Ok(Ty::Bool),
                ("string", _) => Ok(Ty::Text),
                (name, _) => {
                    let same = [("str", "string"), ("String", "string"), ("float", "number"), ("double", "number"), ("f32", "number"), ("f64", "number"),
                        ("integer", "int"), ("Int", "int"), ("i32", "int"), ("i64", "int"), ("u32", "int"), ("bigint", "int")];
                    let hint = same.iter().find(|s| s.0 == name).map_or(String::new(), |s| format!(". Write `{}`", s.1));
                    err(line, format!("there is no type `{name}`{hint}"))
                }
            },
        }
    }
    // ---- Type parameters ----

    fn add_struct(&self, file: usize, s: Of<'a, Struct>) -> u32 {
        self.types.structs.push(StructInfo { name: s.name, fields: Later::default(), slots: Later::default(), laid: cell::Cell::default() });
        self.structs.push((file, s)) as u32
    }
    fn add_enum(&self, file: usize, e: Of<'a, Enum>) -> u32 {
        self.types.enums.push(EnumInfo { name: e.name, cases: Later::default(), slots: Later::default(), laid: cell::Cell::default() });
        self.enums.push((file, e)) as u32
    }
    /// How many types are inside of each other in the names of what `types` are made for.
    fn depth(&self, types: &[Ty]) -> usize {
        let one = |&t: &Ty| match t {
            Ty::Array(a) => 1 + self.depth(&[self.types.array(a).item]),
            Ty::List(l) => 1 + self.depth(&[self.types.item(l)]),
            Ty::Map(m) => 1 + self.depth(&[self.types.map(m).0, self.types.map(m).1]),
            Ty::Struct(s) => match self.given.borrow().get(&s) {
                Some(g) => 1 + self.depth(&g.taken.iter().map(|t| t.1).collect::<Vec<_>>()),
                None => self.from.borrow().get(&Global::Struct(s)).map_or(0, |f| 1 + self.depth(&f.1)),
            },
            Ty::Enum(e) => self.from.borrow().get(&Global::Enum(e)).map_or(0, |f| 1 + self.depth(&f.1)),
            _ => 0,
        };
        types.iter().map(one).max().unwrap_or(0)
    }
    /// What generic `k` is for these types, if it was made already. If not, makes sure that it can be.
    fn already(&self, k: usize, types: &[Ty], line: u32) -> Res<Option<Global>> {
        if let Some(&g) = self.made.borrow().get(&(k, types.to_vec())) {
            return Ok(Some(g));
        }
        let g = &self.generics[k].1;
        let this = (k, types.to_vec());
        if self.asking.borrow().contains(&this) {
            return err(line, format!("what `{}` allows depends on itself", self.names.get(g.name())));
        }
        if self.depth(types) > 12 || self.made.borrow().len() > 20_000 {
            let name = self.names.get(g.name());
            let what = if types.iter().any(|&t| self.as_given(t).is_some()) { "function each time, so there is no end to the functions" } else { "type each time, so there is no end to the types" };
            return err(line, format!("`{name}` leads to itself with another {what} it needs"));
        }
        // After them come the functions that it gets.
        self.asking.borrow_mut().push(this);
        let ok = self.allowed(g, &types[..types.len().min(g.types().len())], line);
        self.asking.borrow_mut().pop();
        ok?;
        Ok(None)
    }
    fn remember(&self, k: usize, types: Vec<Ty>, g: Global) {
        self.from.borrow_mut().insert(g, (k, types.clone()));
        self.made.borrow_mut().insert((k, types), g);
    }
    /// What each type parameter stands for.
    fn meaning(g: &Generic, types: &[Ty]) -> Vec<(Sym, Ty)> {
        g.types().iter().map(|t| t.name).zip(types.iter().copied()).collect()
    }
    /// A struct or an enum for these types.
    fn type_for(&self, k: usize, types: Vec<Ty>, line: u32) -> Res<Ty> {
        let as_type = |g| match g {
            Global::Struct(i) => Ty::Struct(i),
            Global::Enum(i) => Ty::Enum(i),
            _ => unreachable!(),
        };
        // Only a function can have more than its type parameters: the functions that it gets.
        self.as_many(&self.generics[k].1, &types, line)?;
        if let Some(g) = self.already(k, &types, line)? {
            return Ok(as_type(g));
        }
        let (file, g) = &self.generics[k];
        let meaning = Self::meaning(g, &types);
        let mut put = Put(&meaning);
        let new = match g {
            Generic::Struct(s) => {
                let mut s = Struct::clone(s);
                s.fields.iter_mut().for_each(|f| put.ty(&mut f.1));
                Global::Struct(self.add_struct(*file, Of::Made(Box::new(s))))
            }
            Generic::Enum(e) => {
                let mut e = Enum::clone(e);
                e.cases.iter_mut().flat_map(|c| &mut c.1).for_each(|t| put.ty(t));
                Global::Enum(self.add_enum(*file, Of::Made(Box::new(e))))
            }
            Generic::Func(_) => unreachable!(),
        };
        self.remember(k, types, new);
        Ok(as_type(new))
    }
    /// Makes sure that there is a type for each type parameter, and no more.
    fn as_many(&self, g: &Generic, types: &[Ty], line: u32) -> Res<()> {
        let (name, params) = (self.names.get(g.name()), g.types());
        if params.len() == types.len() {
            return Ok(());
        }
        let s = if params.len() == 1 { "" } else { "s" };
        err(line, format!("`{name}` has {} type parameter{s}, not {}", params.len(), types.len()))
    }
    /// Makes sure that these types can take the places of the type parameters.
    fn allowed(&self, g: &Generic, types: &[Ty], line: u32) -> Res<()> {
        self.as_many(g, types, line)?;
        let (name, params) = (self.names.get(g.name()), g.types());
        let meaning = Self::meaning(g, types);
        for (q, &t) in params.iter().zip(types) {
            if matches!(t, Ty::Unit | Ty::Never | Ty::Empty) {
                return err(line, format!("`{}` can't be {} here", self.names.get(q.name), self.show(t)));
            }
            let mut put = Put(&meaning);
            let missing = |fields: &[(Sym, TypeExpr)]| -> Res<Option<Sym>> {
                for (n, want) in fields {
                    let want = self.resolve(&Put(&meaning).of(want), g.line())?;
                    if self.written_field(t, *n)? != Some(want) {
                        return Ok(Some(*n));
                    }
                }
                Ok(None)
            };
            let ok = match &q.limit {
                Limit::Any => Ok(()),
                Limit::Fields(v) => missing(v)?.map_or(Ok(()), |n| {
                    let want = v.iter().find(|f| f.0 == n).map(|f| self.resolve(&put.of(&f.1), g.line())).unwrap();
                    Err(format!("has to have the field `{}: {}`", self.names.get(n), want.map_or(String::new(), |t| self.show(t))))
                }),
                Limit::Types(v) => {
                    let mut names = vec![];
                    let mut found = false;
                    for x in v {
                        let x = self.resolve(&put.of(x), g.line())?;
                        names.push(self.show(x));
                        found |= x == t;
                        if let (Ty::Struct(s), Ty::Struct(_)) = (x, t) {
                            found |= missing(&self.structs[s as usize].1.fields)?.is_none();
                        }
                    }
                    if found { Ok(()) } else { Err(format!("has to be {}", names.join(" or "))) }
                }
            };
            if let Err(why) = ok {
                return err(line, format!("`{}` of `{name}` {why}, and this is {}", self.names.get(q.name), self.show(t)));
            }
        }
        Ok(())
    }
    /// A field's type, also of a struct that isn't laid out yet.
    fn written_field(&self, t: Ty, name: Sym) -> Res<Option<Ty>> {
        let Ty::Struct(s) = t else { return Ok(None) };
        let s = &self.structs[s as usize].1;
        s.fields.iter().find(|f| f.0 == name).map(|f| self.resolve(&f.1, s.line)).transpose()
    }
    /// Types to check a definition with, in the place of its type parameters. If there are several
    /// lists of them, then the definition has to be right with each.
    fn stand_ins(&self, file: usize, g: &Generic) -> Res<Vec<Vec<Ty>>> {
        let mut all: Vec<Vec<Ty>> = vec![vec![]];
        for q in g.types() {
            let first = g.types().iter().map(|t| t.name).zip(all[0].iter().copied()).collect::<Vec<_>>();
            let mut put = Put(&first);
            let mut stand_in = |fields: &[(Sym, TypeExpr)]| {
                let fields: Vec<_> = fields.iter().map(|f| (f.0, put.of(&f.1))).collect();
                // A mistake in them has to come up here, and not where something looks for a type with such fields.
                for f in &fields {
                    self.resolve(&f.1, g.line())?;
                }
                let s = Struct { name: q.name, line: g.line(), types: vec![], fields, print: NO_PRINT };
                let i = self.add_struct(file, Of::Made(Box::new(s)));
                self.stand_ins.borrow_mut().insert(i);
                Ok(Ty::Struct(i))
            };
            let one = match &q.limit {
                Limit::Any => vec![stand_in(&[])?],
                Limit::Fields(v) => vec![stand_in(v)?],
                Limit::Types(v) => {
                    let mut one = vec![];
                    for x in v {
                        one.push(match self.resolve(&Put(&first).of(x), g.line())? {
                            Ty::Struct(s) => stand_in(&self.structs[s as usize].1.fields)?,
                            t => t,
                        });
                    }
                    one
                }
            };
            all = one.iter().flat_map(|&t| all.iter().map(move |a| [&a[..], &[t]].concat())).take(16).collect();
        }
        Ok(all)
    }
    /// Whether `t` stands for a type parameter that can be anything, or anything with some fields.
    fn is_open(&self, t: Ty) -> bool {
        matches!(t, Ty::Struct(s) if self.stand_ins.borrow().contains(&s))
    }
    /// Function `k` for these types.
    fn func_for(&self, k: usize, types: Vec<Ty>, line: u32) -> Res<usize> {
        if let Some(Global::Func(i)) = self.already(k, &types, line)? {
            return Ok(i);
        }
        let (file, g) = &self.generics[k];
        let Generic::Func(f) = g else { unreachable!() };
        let mut f = Func::clone(f);
        Put(&Self::meaning(g, &types)).func(&mut f);
        self.put_given(&mut f, &types[g.types().len()..]);
        let sig = self.signature(*file, &f, &mut vec![]);
        self.signatures.push(sig);
        let i = self.funcs.push((*file, Of::Made(Box::new(f))));
        self.remember(k, types, Global::Func(i));
        Ok(i)
    }
    /// Puts the structs that stand for functions in the place of their types.
    fn put_given(&self, f: &mut Func, all: &[Ty]) {
        let places = f.params.iter_mut().filter(|q| matches!(q.ty, TypeExpr::Func(..)));
        for (q, &t) in places.zip(all) {
            let Ty::Struct(s) = t else { unreachable!() };
            let g = &self.given.borrow()[&s];
            q.ty = TypeExpr::Known(t);
            // What it changes goes in and comes back, like any other variable of the caller.
            q.by_ref = g.changes();
            q.mutable = q.by_ref;
            f.uses |= g.uses;
        }
    }
    /// The parameters and the result of a function's type.
    fn func_type(&self, q: &TypeExpr, line: u32) -> Res<(Vec<(Ty, bool)>, Ty)> {
        let TypeExpr::Func(params, ret) = q else { unreachable!() };
        let params = params.iter().map(|q| Ok((self.resolve(&q.1, line)?, q.0))).collect::<Res<_>>()?;
        Ok((params, ret.as_ref().map_or(Ok(Ty::Unit), |t| self.resolve(t, line))?))
    }
    /// Structs that stand for any functions that `f` could get, to check what it does with them.
    fn any_given(&self, file: usize, f: &Func) -> Res<Vec<Ty>> {
        f.params.iter().filter(|q| matches!(q.ty, TypeExpr::Func(..))).map(|q| {
            let (params, ret) = self.func_type(&q.ty, f.line)?;
            Ok(self.add_given(file, f.line, NO_PRINT, Given { params, ret, uses: 0, func: None, taken: vec![] }))
        }).collect()
    }
    fn add_given(&self, file: usize, line: u32, print: Print, g: Given) -> Ty {
        let fields = g.taken.iter().map(|t| (t.0, TypeExpr::Known(t.1))).collect();
        let s = self.add_struct(file, Of::Made(Box::new(Struct { name: self.names.find("function").unwrap(), line, types: vec![], fields, print })));
        self.given.borrow_mut().insert(s, Rc::new(g));
        Ty::Struct(s)
    }
    /// The function that a value of type `t` is.
    pub fn as_given(&self, t: Ty) -> Option<Rc<Given>> {
        if let Ty::Struct(s) = t { self.given.borrow().get(&s).cloned() } else { None }
    }
    /// What someone who calls `f` needs to know, and all that is wrong with that.
    fn signature(&self, fi: usize, f: &Func, errors: &mut Vec<(usize, Error)>) -> Signature {
        let mut sig = Signature { params: vec![], refs: vec![], ret: Ty::Unit };
        // Of what a handler has, only the page's state can change.
        let fixed = |q: &Param| self.names.get(f.name).starts_with(HANDLER) && self.state != Some(q.name);
        let passes = |q: &Param| q.mutable || !fixed(q) && self.changing.passes(self.names, &f.body, q.name);
        let r = (|| {
            for (k, q) in f.params.iter().enumerate() {
                if sig.params.iter().any(|x| x.0 == q.name) {
                    return err(f.line, format!("there are two parameters `{}`", self.names.get(q.name)));
                }
                match (&q.default, f.params[..k].last()) {
                    (Some(d), _) if !literal(d) => return err(f.line, "a parameter's default has to be a number, a string, `true` or `false`".into()),
                    (None, Some(before)) if before.default.is_some() => return err(f.line, "the parameters with a default have to come last".into()),
                    _ => {}
                }
                if q.by_ref {
                    sig.refs.push(k);
                }
                sig.params.push((q.name, self.resolve(&q.ty, f.line)?, passes(q)));
            }
            if let Some(t) = &f.ret {
                sig.ret = self.resolve(t, f.line)?;
            }
            self.settle().map_err(|e| e.1)
        })();
        errors.extend(r.err().map(|e| (fi, e)));
        if let (Ty::Unit, 0, [], Some(q)) = (sig.ret, f.uses, &sig.refs[..], sig.params.iter().find(|q| q.2)) {
            let (n, q) = (self.names.get(f.name), self.names.get(q.0));
            let msg = format!("`{n}` changes its own copy of `{q}`, and then drops it. Write `ref {q}` in front of its type to change the caller's variable");
            errors.push((fi, Error { line: f.line, msg }));
        }
        // Someone who writes this most likely expects the caller to see it.
        let lost = |q: &&Param| !q.by_ref && !fixed(q) && (f.body.changes_part(q.name) || self.changing.passes(self.names, &f.body, q.name));
        let gives = |t: Ty| self.types.contains(sig.ret, t, &mut vec![]) || sig.refs.iter().any(|&r| sig.params.get(r).is_some_and(|r| self.types.contains(r.1, t, &mut vec![])));
        if let (true, Some((q, _))) = ((sig.ret != Ty::Unit || !sig.refs.is_empty()) && !f.declared, f.params.iter().zip(&sig.params).find(|(q, s)| lost(q) && !gives(s.1))) {
            let (n, q) = (self.names.get(f.name), self.names.get(q.name));
            let msg = if sig.ret != Ty::Unit && sig.ret == self.page_type("Html") {
                format!("this changes `{q}` while the page is shown. To do that later, name it first, as in `const go = () => {q}.count++`, or give it to something that starts with `on`")
            } else {
                format!("`{n}` changes its own copy of `{q}`, and the caller never sees that. Write `ref {q}: ...` to change the caller's variable, or `let own = {q}` first if you want a copy")
            };
            errors.push((fi, Error { line: f.line, msg }));
        }
        if f.declared {
            let list = sig.params.iter().find(|q| self.types.slots(q.1).iter().any(|s| matches!(s, Slot::List(_))));
            let msg = match (sig.params.iter().find(|q| q.2), list) {
                (Some(q), _) => format!("a declared function can't change its parameters, and this changes `{}`", self.names.get(q.0)),
                (_, Some(q)) => format!("`{}` holds a list, and a declared function can't take one", self.names.get(q.0)),
                _ => String::new(),
            };
            if !msg.is_empty() {
                errors.push((fi, Error { line: f.line, msg }));
            }
        }
        // A parameter whose type is unknown isn't in `sig`, and has its own message.
        if let (true, Some(q)) = (self.names.get(f.name).starts_with(RULE), sig.refs.first().and_then(|&k| sig.params.get(k))) {
            errors.push((fi, Error { line: f.line, msg: format!("a rule only looks at the game, so it can't have `ref {}`", self.names.get(q.0)) }));
        }
        sig
    }
    /// Lays out the types that were made since the last time. An error comes with its file.
    fn settle(&self) -> Result<(), (usize, Error)> {
        loop {
            let (s, e) = self.laid.get();
            if e < self.types.enums.len() {
                self.laid.set((s, e + 1));
                self.layout_enum(e).map_err(|x| (self.enums[e].0, x))?;
            } else if s < self.types.structs.len() {
                self.laid.set((s + 1, e));
                self.layout_struct(s).map_err(|x| (self.structs[s].0, x))?;
            } else {
                return Ok(());
            }
        }
    }

    /// Lays out what `t` contains.
    fn layout_inner(&self, t: Ty) -> Res<()> {
        match t {
            Ty::Array(a) => self.layout_inner(self.types.array(a).item),
            Ty::Struct(i) => self.layout_struct(i as usize),
            Ty::Enum(i) => self.layout_enum(i as usize),
            _ => Ok(()),
        }
    }
    fn layout_enum(&self, i: usize) -> Res<()> {
        let info = &self.types.enums[i];
        if info.laid.get() == Laid::Yes {
            return Ok(());
        }
        let e = &self.enums[i].1;
        info.laid.set(Laid::Now);
        let mut cases: Vec<Case> = vec![];
        let mut slots = vec![if e.cases.len() <= 256 { Slot::Byte } else { Slot::Int }];
        for (name, types) in &e.cases {
            if cases.iter().any(|c| c.name == *name) {
                return err(e.line, format!("the case `{}` is declared twice", self.names.get(*name)));
            }
            let mut used = vec![true];
            let mut fields = vec![];
            let mut boxed = vec![];
            for t in types {
                let mut t = self.resolve(t, e.line)?;
                boxed.push(self.holds(t, i, &mut vec![])?);
                if boxed[fields.len()] {
                    t = self.types.list_of(t);
                }
                self.layout_inner(t)?;
                if matches!(t, Ty::Array(_)) {
                    check_width(e.line, self.array_width(t), "this array")?;
                }
                let own = self.types.slots(t);
                used.resize(slots.len(), false);
                let free = |at: &usize| slots[*at..].starts_with(&own) && !used[*at..*at + own.len()].contains(&true);
                let at = (1..slots.len()).find(free).unwrap_or(slots.len());
                if at == slots.len() {
                    check_width(e.line, slots.len() + own.len(), "this enum")?;
                    slots.extend(&own);
                    used.resize(slots.len(), false);
                }
                used[at..at + own.len()].fill(true);
                fields.push((t, at));
            }
            cases.push(Case { name: *name, fields, boxed });
        }
        info.laid.set(Laid::Yes);
        info.cases.set(cases);
        info.slots.set(slots);
        Ok(())
    }
    /// Whether a value of type `t` has one of enum `i` inside, other than in a list or a map.
    fn holds(&self, t: Ty, i: usize, seen: &mut Vec<Ty>) -> Res<bool> {
        if t == Ty::Enum(i as u32) {
            return Ok(true);
        }
        if seen.contains(&t) {
            return Ok(false);
        }
        seen.push(t);
        if let Ty::Array(a) = t { return self.holds(self.types.array(a).item, i, seen); }
        let inner = |t: &TypeExpr, line, seen: &mut _| self.resolve(t, line).and_then(|t| self.holds(t, i, seen));
        match t {
            Ty::Struct(s) => {
                let s = &self.structs[s as usize].1;
                for f in &s.fields {
                    if inner(&f.1, s.line, seen)? {
                        return Ok(true);
                    }
                }
            }
            Ty::Enum(e) => {
                let e = &self.enums[e as usize].1;
                for f in e.cases.iter().flat_map(|c| &c.1) {
                    if inner(f, e.line, seen)? {
                        return Ok(true);
                    }
                }
            }
            _ => {}
        }
        Ok(false)
    }
    /// Lays out struct `i` after what it contains.
    fn layout_struct(&self, i: usize) -> Res<()> {
        let info = &self.types.structs[i];
        let s = &self.structs[i].1;
        if info.laid.get() == Laid::Yes {
            return Ok(());
        }
        if info.laid.get() == Laid::Now {
            let n = self.show(Ty::Struct(i as u32));
            return err(s.line, format!("`{n}` contains itself. A list of `{n}` can"));
        }
        info.laid.set(Laid::Now);
        let mut fields: Vec<(Sym, Ty, usize)> = vec![];
        let mut slots = vec![];
        for (n, t) in &s.fields {
            if fields.iter().any(|f| f.0 == *n) {
                return err(s.line, format!("the field `{}` is declared twice", self.names.get(*n)));
            }
            let t = self.resolve(t, s.line)?;
            self.layout_inner(t)?;
            fields.push((*n, t, slots.len()));
            check_width(s.line, slots.len() + self.types.width(t), "this struct")?;
            slots.extend(self.types.slots(t));
        }
        info.laid.set(Laid::Yes);
        info.fields.set(fields);
        info.slots.set(slots);
        Ok(())
    }
}

/// Each error comes with the index of its file.
pub fn check<'a>(files: &[&'a File], names: &'a Names) -> Result<Program<'a>, Vec<(usize, Error)>> {
    check_with(files, names, None)
}
/// The same for a page, whose state has this name.
pub fn check_with<'a>(files: &[&'a File], names: &'a Names, state: Option<Sym>) -> Result<Program<'a>, Vec<(usize, Error)>> {
    check_program(files, names, state, None)
}

fn check_program<'a>(files: &[&'a File], names: &'a Names, state: Option<Sym>, sizing: Option<&'a Sizes>) -> Result<Program<'a>, Vec<(usize, Error)>> {
    let mut errors = vec![];
    let mut p = Program {
        sizing,
        sources: files.to_vec(),
        funcs: Grow::default(),
        signatures: Grow::default(),
        tests: vec![],
        rules: vec![],
        consts: vec![],
        tables: Default::default(),
        structs: Grow::default(),
        enums: Grow::default(),
        generics: vec![],
        made: RefCell::default(),
        asking: RefCell::default(),
        from: RefCell::default(),
        stand_ins: RefCell::default(),
        laid: cell::Cell::default(),
        by_name: HashMap::new(),
        sees: files.iter().enumerate().filter_map(|(i, f)| Some((f.file.unwrap_or(i), f.sees.as_ref()?))).collect(),
        changing: Changing::new(files),
        names,
        types: Types::default(),
        len: names.find("length").unwrap(),
        inferred: RefCell::default(),
        calls: RefCell::default(),
        given: RefCell::default(),
        named: RefCell::default(),
        written: Grow::default(),
        stamp: PROGRAMS.fetch_add(1, Ordering::Relaxed),
        calls_given: HashSet::new(),
        counts: RefCell::default(),
        captures: RefCell::default(),
        state,
        single: false,
    };
    for (i, b) in BUILTINS.iter().enumerate() {
        p.by_name.insert(names.find(b.0).unwrap(), Global::Builtin(i));
    }
    for (n, s) in SPECIALS {
        p.by_name.insert(names.find(n).unwrap(), Global::Special(s));
    }
    // What the compiler and the library call.
    let all: Vec<_> = p.by_name.iter().filter_map(|(&n, &g)| Some((names.find_builtin(names.get(n))?, g))).collect();
    p.by_name.extend(all);
    let mut by_name = std::mem::take(&mut p.by_name);
    let mut library: HashSet<Sym> = by_name.keys().copied().collect();
    for (fi, f) in files.iter().enumerate() {
        let added = fi == 0 || f.file.is_some();
        let fi = f.file.unwrap_or(fi);
        let mut define = |name: Sym, line: u32, g: Global| {
            let builtin_type = matches!(names.get(name), "int" | "number" | "boolean" | "string");
            let (n, old) = (name, by_name.insert(name, g));
            // A program can have its own function with the name of a list function.
            if old.is_some_and(|o| !matches!(o, Global::Special(s) if s.replaceable())) || builtin_type {
                let name = names.get(name);
                let msg = if name.starts_with(RULE) { "there are two rules with this name".into() } else if library.contains(&n) && !added { belongs(name) } else { format!("`{name}` is already defined") };
                errors.push((fi, Error { line, msg }));
            }
            if added { library.insert(n) } else { library.remove(&n) };
        };
        for s in &f.structs {
            if s.types.is_empty() {
                define(s.name, s.line, Global::Struct(p.add_struct(fi, Of::Read(s))));
            } else {
                define(s.name, s.line, Global::Generic(p.generics.len()));
                p.generics.push((fi, Generic::Struct(s)));
            }
        }
        for e in &f.enums {
            if e.types.is_empty() {
                define(e.name, e.line, Global::Enum(p.add_enum(fi, Of::Read(e))));
            } else {
                define(e.name, e.line, Global::Generic(p.generics.len()));
                p.generics.push((fi, Generic::Enum(e)));
            }
        }
        for c in &f.consts {
            define(c.name, c.line, Global::Const(p.consts.len()));
            p.consts.push((fi, c));
        }
        for func in &f.funcs {
            if func.types.is_empty() && !func.takes_functions() {
                define(func.name, func.line, Global::Func(p.funcs.push((fi, Of::Read(func)))));
            } else {
                define(func.name, func.line, Global::Generic(p.generics.len()));
                p.generics.push((fi, Generic::Func(func)));
                if func.takes_functions() {
                    let name = names.get(func.name);
                    p.calls_given.extend([Some(func.name), name.rsplit('.').next().and_then(|n| names.find(n))].into_iter().flatten());
                    p.calls_given.extend(func.params.iter().filter(|q| matches!(q.ty, TypeExpr::Func(..))).map(|q| q.name));
                }
            }
        }
        if fi == 0 {
            // Code that the compiler writes has these names for the library's functions.
            let same = |f: &Func| Some((names.find_builtin(names.get(f.name))?, by_name[&f.name]));
            let all: Vec<_> = f.funcs.iter().filter_map(same).collect();
            by_name.extend(all);
        }
        p.tests.extend(f.tests.iter().map(|t| (fi, t)));
        p.rules.extend(f.rules.iter().map(|r| (fi, r)));
    }
    p.by_name = by_name;
    if let Err(e) = p.settle() {
        errors.push(e);
        return Err(errors);
    }
    // What has type parameters is checked with types that stand for all others.
    let mut stand_ins = vec![];
    for (fi, g) in &p.generics {
        let all = p.stand_ins(*fi, g).and_then(|all| {
            let own = |g| matches!(p.names.get(g), "int" | "number" | "boolean" | "string");
            if let Some(q) = g.types().iter().find(|q| own(q.name)) {
                return err(g.line(), format!("`{}` is a type already, so a type parameter needs another name", names.get(q.name)));
            }
            Ok(all)
        });
        stand_ins.push(all.unwrap_or_else(|e| {
            errors.push((*fi, e));
            vec![]
        }));
    }
    for (k, (fi, g)) in p.generics.iter().enumerate() {
        if matches!(g, Generic::Func(_)) || !errors.is_empty() {
            continue;
        }
        for types in &stand_ins[k] {
            if let Err(e) = p.type_for(k, types.clone(), g.line()).map_err(|e| (*fi, e)).and_then(|_| p.settle()) {
                errors.push(e);
                break;
            }
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    for (fi, f) in p.funcs.iter() {
        let sig = p.signature(*fi, f, &mut errors);
        p.signatures.push(sig);
    }
    if let Err(e) = p.settle() {
        errors.push(e);
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    p.tables.types.resize_with(p.consts.len(), Default::default);
    for i in crate::tables::type_order(&p) {
        p.constant_type(i, 0).map_err(|e| vec![(p.tables.file.get().unwrap_or(p.consts[i].0), e)])?;
    }
    for (i, &(file, c)) in p.consts.iter().enumerate() {
        let ty = p.tables.types[i].get().unwrap();
        // Literals already have an instruction of their own. Other initializers are
        // ordinary, private, effect-free functions with no arguments.
        let init = if literal(&c.value) && c.ty.is_none() {
            None
        } else {
            let f = Func {
                name: c.name, line: c.line, types: vec![], params: vec![], ret: Some(TypeExpr::Known(ty)), uses: 0,
                body: value_block(c.value.clone()), export: false, declared: false, print: c.print.clone(),
            };
            p.signatures.push(Signature { params: vec![], refs: vec![], ret: ty });
            Some(p.funcs.push((file, Of::Made(Box::new(f)))))
        };
        p.tables.init.push(init);
    }
    // With types that stand for all others first, which finds most mistakes where they are.
    for ((fi, g), all) in p.generics.iter().zip(&stand_ins) {
        let Generic::Func(f) = g else { continue };
        let mut handler = false;
        html::handlers(&f.body, &mut |_| handler = true);
        if handler {
            let n = names.get(f.name);
            errors.push((*fi, Error { line: f.line, msg: format!("`{n}` {}, so it can't have handlers. Put them in a function without", if f.types.is_empty() { "gets a function" } else { "has type parameters" }) }));
            continue;
        }
        for types in all {
            let before = errors.len();
            let mut f = Func::clone(f);
            Put(&Program::meaning(g, types)).func(&mut f);
            match p.any_given(*fi, &f) {
                Ok(all) => p.put_given(&mut f, &all),
                Err(e) => {
                    errors.push((*fi, e));
                    break;
                }
            }
            let sig = p.signature(*fi, &f, &mut errors);
            if errors.len() == before {
                errors.extend(p.function(*fi, &f, &sig, None).err().map(|e| (*fi, p.made_with(g, types, e))));
            }
            if errors.len() > before {
                break;
            }
        }
    }
    let written = p.funcs.len();
    for i in 0..written {
        errors.extend(p.function(p.funcs[i].0, &p.funcs[i].1, &p.signatures[i], Some(i)).err().map(|e| (p.funcs[i].0, e)));
    }
    for (i, &(fi, t)) in p.tests.iter().enumerate() {
        let allowed = t.fakes.iter().fold(t.uses, |a, f| a | 1 << f.0);
        let mut c = Checker::new(&p, fi, Ty::Unit, allowed, "this test".into());
        c.of = Some((true, i));
        if let Err(e) = c.block(&t.body, Ty::Unit).and_then(|ty| c.fits(ty, Ty::Unit, t.line, "the test")) {
            errors.push((fi, e));
        }
    }
    // What was made for certain types can lead to more of that.
    let mut i = written;
    while errors.is_empty() && i < p.funcs.len() {
        if let Err(e) = p.function(p.funcs[i].0, &p.funcs[i].1, &p.signatures[i], Some(i)) {
            let from = p.from.borrow().get(&Global::Func(i)).cloned();
            let e = match from {
                Some((k, types)) => p.made_with(&p.generics[k].1, &types, e),
                None => e,
            };
            errors.push((p.funcs[i].0, e));
        }
        i += 1;
    }
    // It counts for the whole program, also if several files say it.
    let mut said = None;
    for &(file, c) in p.consts.iter().filter(|c| names.plain(c.1.name) == "FLOAT_BITS") {
        match c.value.kind {
            Kind::Int(n @ (32 | 64)) if said.is_none_or(|s| s == n) => {
                said = Some(n);
                p.single = n == 32;
            }
            Kind::Int(32 | 64) => errors.push((file, Error { line: c.line, msg: "FLOAT_BITS is something else in another file, and it counts for the whole program".into() })),
            _ => errors.push((file, Error { line: c.line, msg: "FLOAT_BITS can be 32 or 64".into() })),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    if p.tables.init.iter().any(Option::is_some) {
        crate::tables::evaluate(&mut p).map_err(|e| vec![e])?;
    }
    Ok(p)
}

struct Checker<'p, 'a> {
    p: &'p Program<'a>,
    /// Where this is written.
    file: usize,
    /// Name, type, and whether it can change.
    vars: Vec<(Sym, Ty, bool)>,
    integers: Vec<(usize, i64)>,
    /// Names for the items of a list, each of which is a copy.
    items: Vec<Sym>,
    ret: Ty,
    allowed: Effects,
    owner: String,
    constant: usize,
    loops: u32,
    /// Whether this is a test, and its number or that of the function. `None` if this only looks
    /// for mistakes, because no code comes from it.
    of: Option<(bool, usize)>,
    /// Whether this is inside `x => value`.
    each: bool,
    /// Whether the next expression will be rounded, so a division of two ints can stay exact.
    whole: bool,
    /// What the next call says its type parameters are.
    types: Option<Vec<TypeExpr>>,
    /// For each `x => value` around this that is given to a function: how many variables there are
    /// outside of it, which of them it uses and whether it changes them, and its side effects.
    inside: Vec<(usize, Vec<(usize, bool)>, Effects)>,
    /// What `return` gives back so far, in a function that doesn't say.
    found: Option<Option<Ty>>,
    /// The parameters of such functions, each of which is a copy.
    copies: Vec<Sym>,
    /// Whether a variable can be a function here.
    passing: bool,
}

/// What is known about `x => value` or `double` in the place of a parameter that is a function.
enum Function {
    /// A parameter that is a function, or one that was looked at before.
    Known(Ty),
    New { params: Vec<Sym>, body: Block, taken: Vec<(Sym, Ty, bool)>, uses: Effects, ret: Ty, name: Option<Sym> },
}

impl<'a> Program<'a> {
    /// Find the type in the scope of the declaration, even if the first use
    /// comes earlier or has a local variable with the same name.
    fn constant_type(&self, i: usize, depth: usize) -> Res<Ty> {
        let (file, c) = self.consts[i];
        let name = self.names.get(c.name);
        let slot = &self.tables.types[i];
        if let Some(t) = slot.get() {
            if t == Ty::Never {
                self.tables.file.set(Some(file));
                return err(c.line, format!("the value of `{name}` depends on itself"));
            }
            return Ok(t);
        }
        if depth > 128 {
            return err(c.line, "constants are nested too deeply".into());
        }
        slot.set(Some(Ty::Never));
        let result = (|| {
            let mut check = Checker::new(self, file, Ty::Unit, 0, format!("the constant `{name}`"));
            check.constant = depth + 1;
            let ty = if let Some(t) = &c.ty {
                let t = self.resolve(t, c.line)?;
                check.settle(c.line)?;
                check.value(&c.value, t, "this constant")?;
                t
            } else {
                check.expr(&c.value, Ty::Unit)?
            };
            match ty {
                Ty::Unit | Ty::Never => err(c.line, "this has no value to name".into()),
                Ty::Empty => err(c.line, format!("say what it holds, as in `{name}: int[] = []` or `{name}: Record<string, int> = {{}}`")),
                _ => Ok(ty),
            }
        })();
        if result.is_err() && self.tables.file.get().is_none() {
            self.tables.file.set(Some(file));
        }
        slot.set(result.as_ref().ok().copied());
        result
    }
    /// Checks what a function does. `i` is its number, if there will be code for it.
    fn function(&self, file: usize, f: &Func, sig: &Signature, i: Option<usize>) -> Res<()> {
        // Check the actual signature here, including each use of a generic function.
        let width = |k: usize| self.types.width(sig.params[k].1);
        check_width(f.line, (0..sig.params.len()).map(width).sum(), "this parameter list")?;
        let results = self.types.width(sig.ret) + sig.refs.iter().copied().map(width).sum::<usize>();
        check_width(f.line, results, "this result including `ref` parameters")?;
        let owner = match self.names.get(f.name) {
            n if n.starts_with(HANDLER) => "this handler".into(),
            n if n.starts_with(RULE) => "this rule".into(),
            "function" => "this function".into(),
            n => format!("`{n}`"),
        };
        let mut c = Checker::new(self, file, sig.ret, f.uses, owner);
        c.vars = sig.params.clone();
        c.of = i.map(|i| (false, i));
        for (q, s) in f.params.iter().zip(&sig.params) {
            if let Some(d) = &q.default {
                c.value(d, s.1, "the default")?;
            }
        }
        c.body_value(&f.body, sig.ret, f.line)
    }
    /// Says for which types something is wrong, if it isn't for all.
    fn made_with(&self, g: &Generic, types: &[Ty], e: Error) -> Error {
        let which: Vec<_> = g.types().iter().zip(types).filter(|(_, &t)| !self.is_open(t)).map(|(q, &t)| format!("`{}` is {}", self.names.get(q.name), self.show(t))).collect();
        if which.is_empty() { e } else { Error { msg: format!("{}. This is where {}", e.msg, which.join(" and ")), ..e } }
    }
}

impl<'p, 'a> Checker<'p, 'a> {
    fn new(p: &'p Program<'a>, file: usize, ret: Ty, allowed: Effects, owner: String) -> Self {
        Checker { p, file, vars: vec![], integers: vec![], items: vec![], ret, allowed, owner, constant: 0, loops: 0, of: None, each: false, whole: false, types: None, inside: vec![], found: None, copies: vec![], passing: false }
    }
    fn matches(&self, got: Ty, want: Ty) -> bool {
        got == want || got == Ty::Never || got == Ty::Empty && matches!(want, Ty::List(_) | Ty::Map(_))
    }
    fn fits(&self, got: Ty, want: Ty, line: u32, what: &str) -> Res<()> {
        if self.matches(got, want) {
            Ok(())
        } else {
            let number = |t| matches!(t, Ty::Int | Ty::Float);
            let hint = match (got, want) {
                (t, Ty::Text) if number(t) => ". Write `String(x)`",
                (Ty::List(a), Ty::List(b)) if number(self.p.types.item(a)) && self.p.types.item(b) == Ty::Text => ". Write `list.map(x => String(x))`",
                _ => "",
            };
            err(line, format!("{what} should be {}, but it is {}{hint}", self.p.show(want), self.p.show(got)))
        }
    }
    fn value(&mut self, e: &Expr, want: Ty, what: &str) -> Res<()> {
        let t = self.expr(e, want)?;
        self.becomes(e, t, want, what)
    }
    /// The same for a value that is known to have type `t`.
    fn becomes(&self, e: &Expr, t: Ty, want: Ty, what: &str) -> Res<()> {
        if t == Ty::Int && want == Ty::Float {
            to_float(e);
            return Ok(());
        }
        if t == Ty::Float && want == Ty::Int {
            if divides(e) {
                return err(e.line, format!("{what} should be int, and a division gives a number. Round it, as in `Math.floor(a / b)`"));
            }
            return err(e.line, format!("{what} should be int, but it is number. Round it, as in `Math.floor(x)`"));
        }
        self.fits(t, want, e.line, what)
    }
    /// What `a.n(...)` calls, and with which arguments.
    fn spaced<'e>(&self, n: Sym, args: &'e [Expr]) -> (Sym, &'e [Expr]) {
        match args[0].kind {
            Kind::Var(v) if self.vars.iter().all(|x| x.0 != v) => self.p.spaced(v, n).map_or((n, args), |f| (f, &args[1..])),
            _ => (n, args),
        }
    }
    /// Makes sure that a statement does something.
    fn used(&self, e: &Expr, t: Ty) -> Res<()> {
        if matches!(t, Ty::Unit | Ty::Never) || self.p.changes_args(if let Kind::With(x, _) = &e.kind { &x.kind } else { &e.kind }).is_some() {
            return Ok(());
        }
        let p = self.p;
        let kind = if let Kind::With(x, _) = &e.kind { &x.kind } else { &e.kind };
        let (n, args) = match kind {
            Kind::Call(n, args) => (*n, &args[..]),
            Kind::Method(n, args) => self.spaced(*n, args),
            Kind::If(..) | Kind::Match(..) | Kind::Block(_) => return Ok(()),
            _ => return err(e.line, "nothing uses this value".into()),
        };
        let name = p.names.get(n);
        let uses = match p.by_name.get(&n) {
            Some(&Global::Func(i)) => p.funcs[i].1.uses,
            // What it gets can have side effects.
            Some(&Global::Generic(k)) => if let Generic::Func(f) = p.generics[k].1 { f.uses | f.takes_functions() as u8 } else { 0 },
            Some(&Global::Builtin(i)) => BUILTINS[i].3,
            _ => 0,
        };
        if uses != 0 {
            return Ok(());
        }
        let hint = match args.first().map(|a| &a.kind) {
            Some(Kind::Var(v)) if args[0].ty.get() == t => format!(" It doesn't change `{0}` itself, so write `{0} = {name}({0}{1})`", p.names.get(*v), if args.len() > 1 { ", ..." } else { "" }),
            _ => String::new(),
        };
        err(e.line, format!("`{name}` gives back {}, and nothing uses it.{hint}", p.show(t)))
    }
    /// What a function does. Its last expression can be its value.
    fn body_value(&mut self, b: &Block, want: Ty, line: u32) -> Res<()> {
        let t = self.block(b, want)?;
        if t == Ty::Int && want == Ty::Float {
            block_to_float(b);
            return Ok(());
        }
        if t == Ty::Unit && want != Ty::Unit {
            return err(line, format!("this has to return {} at its end too", self.p.show(want)));
        }
        self.fits(t, want, line, "the body")
    }
    /// `want` says what the block's value is for, or is `Unit`. It only guides `[]`.
    fn block(&mut self, b: &Block, want: Ty) -> Res<Ty> {
        let depth = self.vars.len();
        let mut ends = false;
        for s in &b.stmts {
            self.stmt(s, &mut ends)?;
        }
        let t = match &b.tail {
            Some(e) => self.expr(e, want)?,
            None if ends => Ty::Never,
            None => Ty::Unit,
        };
        self.vars.truncate(depth);
        while self.integers.last().is_some_and(|x| x.0 >= depth) { self.integers.pop(); }
        Ok(if ends { Ty::Never } else { t })
    }
    fn stmt(&mut self, s: &Stmt, ends: &mut bool) -> Res<()> {
        match &s.kind {
            StmtKind::Let { name, mutable, ty, value } => {
                let t = match ty {
                    Some(t) => {
                        let t = self.p.resolve(t, s.line)?;
                        self.settle(s.line)?;
                        self.value(value, t, "this value")?;
                        t
                    }
                    None => self.expr(value, Ty::Unit)?,
                };
                match t {
                    Ty::Unit | Ty::Never => return err(s.line, "this has no value to name".into()),
                    Ty::Empty => {
                        let n = self.p.names.get(*name);
                        return err(s.line, format!("say what it holds, as in `{n}: int[] = []` or `{n}: Record<string, int> = {{}}`"));
                    }
                    _ => {
                        if !mutable && t == Ty::Int {
                            if let Some(n) = self.integer(value, false) { self.integers.push((self.vars.len(), n)); }
                        }
                        self.vars.push((*name, t, *mutable));
                    }
                }
            }
            StmtKind::Assign(place, op, e) => {
                let want = self.place(place)?;
                if *op == Some(Op::Add) && want == Ty::Text {
                    let t = self.expr(e, want)?;
                    return self.to_text(e, t);
                }
                if *op == Some(Op::Div) && want == Ty::Int {
                    return err(s.line, "a division gives a number, and this is an int. Write `x = Math.floor(x / y)`".into());
                }
                let t = self.expr(e, want)?;
                if (want, t) == (Ty::Int, Ty::Float) && divides(e) {
                    return err(e.line, "a division gives a number, and this is an int. Round it, as in `Math.floor(a / b)`".into());
                }
                if let (Kind::Var(n), Ty::Int, Ty::Float) = (&place.kind, want, t) {
                    let n = self.p.names.get(*n);
                    return err(s.line, format!("`{n}` is an int, because it starts as one, and this is a number. Declare it with `let {n}: number`"));
                }
                if t == Ty::Int && want == Ty::Float {
                    to_float(e);
                } else {
                    self.fits(t, want, e.line, "this value")?;
                }
                if let Some(op) = op {
                    self.arithmetic(*op, want, s.line)?;
                }
            }
            StmtKind::Mutate(place, m, arg) => {
                let l = match (self.place(place)?, m, arg) {
                    (Ty::Array(_), ..) => return err(s.line, "an array has a fixed length. Use `.toList()` for a copy that can grow or shrink".into()),
                    (Ty::List(_), Method::Delete, _) => return err(s.line, "`delete` takes a key out of a map. For a list, use `list.splice(i, 1)`".into()),
                    (Ty::List(l), ..) => l,
                    (Ty::Map(t), Method::Delete, Some(e)) => return self.value(e, self.p.types.map(t).0, "the key"),
                    (Ty::Map(_), ..) => return err(s.line, "to add to a map, use `map[key] = value`, and to take a key out, `delete map[key]`".into()),
                    _ => return err(s.line, "only a list can do this".into()),
                };
                match (m, arg) {
                    (Method::Push, Some(e)) => self.value(e, self.p.types.item(l), "the new item")?,
                    (Method::Remove, Some(e)) => self.value(e, Ty::Int, "the index")?,
                    (Method::Pop, None) => {}
                    (Method::Pop, _) => return err(s.line, "`pop` takes no argument".into()),
                    _ => return err(s.line, "this needs an argument".into()),
                }
            }
            StmtKind::While(c, body, step) => {
                self.value(c, Ty::Bool, "the condition")?;
                self.body(body)?;
                if let Some(step) = step {
                    self.stmt(step, &mut false)?;
                }
                *ends |= s.forever();
            }
            StmtKind::For(name, from, body) => {
                let t = match self.expr(from, Ty::Unit)? {
                    Ty::Array(a) => self.p.types.array(a).item,
                    Ty::List(l) => self.p.types.item(l),
                    // Its characters.
                    Ty::Text => Ty::Text,
                    Ty::Map(_) => return err(s.line, "loop over `Object.keys(map)` or `Object.values(map)`".into()),
                    t => {
                        let t = self.p.show(t);
                        return err(s.line, format!("`for` needs a list or a string, not {t}"));
                    }
                };
                self.vars.push((*name, t, false));
                self.items.push(*name);
                self.body(body)?;
                self.vars.pop();
            }
            StmtKind::Return(e) => {
                if self.each {
                    return err(s.line, "`return` doesn't work inside `x => value`".into());
                }
                if let Some(found) = self.found {
                    let t = e.as_ref().map_or(Ok(Ty::Unit), |e| self.expr(e, found.unwrap_or(Ty::Unit)))?;
                    let t = self.one_of(found, t, s.line)?;
                    self.found = Some(Some(t));
                    *ends = true;
                    return Ok(());
                }
                let want = self.ret;
                match e {
                    Some(e) if want == Ty::Unit => {
                        let t = self.expr(e, want)?;
                        if t != Ty::Unit {
                            let t = self.p.show(t);
                            return err(s.line, format!("this returns {t}, so write `: {t}` after the parameters"));
                        }
                    }
                    Some(e) => self.value(e, want, "the returned value")?,
                    None => self.fits(Ty::Unit, want, s.line, "the returned value")?,
                }
                *ends = true;
            }
            StmtKind::Break | StmtKind::Continue => {
                if self.loops == 0 {
                    return err(s.line, "this only works in a loop".into());
                }
                *ends = true;
            }
            StmtKind::Expect(e) => {
                self.value(e, Ty::Bool, "the expectation")?;
            }
            StmtKind::Expr(e) => {
                let t = self.expr(e, Ty::Unit)?;
                self.used(e, t)?;
                *ends |= t == Ty::Never;
            }
        }
        Ok(())
    }
    fn body(&mut self, b: &Block) -> Res<()> {
        self.loops += 1;
        let t = self.block(b, Ty::Unit)?;
        self.loops -= 1;
        self.fits(t, Ty::Unit, b.tail.as_ref().map_or(0, |e| e.line), "the loop's body")
    }
    /// An argument that the function changes: `q` says what it wants, and `before` what came first.
    /// `t` is the argument's type, if that is known.
    fn by_ref(&mut self, name: &str, before: &[Expr], refs: &[usize], a: &Expr, q: &(Sym, Ty, bool), t: Option<Ty>) -> Res<()> {
        let own = self.p.names.get(q.0);
        let Some(n) = root(a) else {
            return err(a.line, format!("`{name}` changes `{own}`, so give it a variable or a part of one. For example, name this value first with `let {own} = ...`"));
        };
        if before.iter().enumerate().any(|(k, b)| refs.contains(&k) && root(b) == Some(n)) {
            return err(a.line, format!("`{name}` changes both of these arguments, so they can't both be parts of `{}`", self.p.names.get(n)));
        }
        let t = t.map_or_else(|| self.place(a), Ok)?;
        a.ty.set(t);
        if t != q.1 {
            return err(a.line, format!("`{name}` changes `{own}`, which is {}, but this is {}", self.p.show(q.1), self.p.show(t)));
        }
        Ok(())
    }
    /// Something that can be changed: a `let` or a parameter, or a part of one.
    fn place(&mut self, e: &Expr) -> Res<Ty> {
        match &e.kind {
            Kind::Var(n) => {
                let name = self.p.names.get(*n);
                match self.var(*n, true) {
                    Some((_, t, true)) => Ok(t),
                    Some(_) if self.owner.starts_with("this handler") => err(e.line, match self.p.state {
                        Some(s) => format!("a handler can only change `{}`, and `{name}` isn't a part of it", self.p.names.get(s)),
                        None => "a page needs `function view(app: App): Html`, and its handlers change `app`".into(),
                    }),
                    Some(_) if self.copies.contains(n) => err(e.line, format!("`{name}` is a copy here, so it can't change. To let this function change it, the one that gets it needs `ref` in its type, as in `f: (ref {name}: ...) => void`")),
                    Some(_) if self.items.contains(n) => err(e.line, format!("`{name}` is a copy of the list's item, so it can't change. Change the item in the list, as in `for (const x of list) x.count++`, which needs a list that has a name")),
                    Some(_) => err(e.line, format!("`{name}` can't change, and neither can anything in it. Declare it with `let`")),
                    None if matches!(self.p.by_name.get(n), Some(Global::Const(_))) => err(e.line, format!("`{name}` is a constant. Make a copy with `let` to change it")),
                    None => err(e.line, format!("there is no variable `{name}`")),
                }
            }
            Kind::Field(x, f) => {
                let t = self.place(x)?;
                self.field(t, *f, e.line)
            }
            Kind::Index(x, i, _) => {
                let (key, what, item) = match self.place(x)? {
                    Ty::Array(a) => return self.array_index(a, i),
                    Ty::List(l) => (Ty::Int, "the index", self.p.types.item(l)),
                    Ty::Map(m) => (self.p.types.map(m).0, "the key", self.p.types.map(m).1),
                    _ => return err(e.line, "only the items of a list or a map can change".into()),
                };
                self.value(i, key, what)?;
                Ok(item)
            }
            _ => err(e.line, "this can't be changed".into()),
        }
    }
    fn integer(&self, e: &Expr, compute: bool) -> Option<i64> {
        Program::fixed_int(e, &|n| {
            if let Some(k) = self.vars.iter().rposition(|v| v.0 == n) {
                return self.integers.iter().rev().find(|x| x.0 == k).map(|x| x.1);
            }
            let Global::Const(i) = *self.p.by_name.get(&n)? else { return None };
            if compute || matches!(self.p.consts[i].1.value.kind, Kind::Int(_)) { self.p.integer_constant(i) } else { None }
        })
    }
    fn array_index(&mut self, i: u32, index: &Expr) -> Res<Ty> {
        let a = self.p.types.array(i);
        self.value(index, a.index, "the array index")?;
        if a.index == Ty::Int {
            if let Some(n) = self.integer(index, true) {
                if n < 0 || n as usize >= a.len {
                    return err(index.line, format!("index {n} is outside {}. Its indexes go from 0 to {}", self.p.show(Ty::Array(i)), a.len - 1));
                }
            }
        }
        Ok(a.item)
    }
    fn field(&self, t: Ty, f: Sym, line: u32) -> Res<Ty> {
        let name = self.p.names.get(f);
        if let Ty::Struct(s) = t {
            if let Some((t, _)) = self.p.types.field(s, f) {
                return Ok(t);
            }
        }
        let hint = match name {
            _ if !matches!(t, Ty::Text | Ty::List(_)) => "",
            "len" | "size" | "count" => ". Did you mean `length`?",
            _ if apart(name, "length") <= 2 => ". Did you mean `length`?",
            _ => "",
        };
        if self.p.is_open(t) {
            let t = self.p.show(t);
            return err(line, format!("{t} can be any type here, so it has no field `{name}`. To allow only types that have it, write `<{t} extends {{ {name}: ... }}>`"));
        }
        err(line, format!("{} has no field `{name}`{hint}", self.p.show(t)))
    }
    /// `known` has the types of those arguments that were looked at already.
    fn case(&mut self, i: u32, case: Sym, args: &[Expr], known: &[Option<Ty>], line: u32) -> Res<Ty> {
        let p = self.p;
        let e = &p.types.enums[i as usize];
        let (n, f) = (p.names.get(e.name), p.names.get(case));
        let Some(c) = e.find(case) else {
            return err(line, format!("`{n}` has no case `{f}`"));
        };
        let fields = &e.cases[c].fields;
        if args.len() != fields.len() {
            return err(line, format!("`{n}.{f}` holds {}, not {}", values(fields.len()), args.len()));
        }
        for (k, a) in args.iter().enumerate() {
            let want = p.types.held(&e.cases[c], k);
            match known.get(k) {
                Some(&Some(t)) => self.becomes(a, t, want, "this value")?,
                _ => self.value(a, want, "this value")?,
            }
        }
        Ok(Ty::Enum(i))
    }
    /// Makes sure that a string is one of an enum's cases.
    fn text_case(&self, i: u32, s: &str, line: u32) -> Res<()> {
        let p = self.p;
        let e = &p.types.enums[i as usize];
        if p.names.find_text(s).and_then(|n| e.find(n)).is_some_and(|c| e.cases[c].fields.is_empty()) {
            return Ok(());
        }
        let all: Vec<String> = e.cases.iter().filter(|c| c.fields.is_empty()).map(|c| format!("\"{}\"", p.names.get(c.name))).collect();
        err(line, format!("`{}` has no case \"{s}\". It has {}", p.names.get(e.name), all.join(", ")))
    }
    /// Names what a pattern takes out of a value of type `t`.
    fn pattern(&mut self, q: &Pattern, t: Ty, arm: &Arm) -> Res<()> {
        let p = self.p;
        if let (Pattern::Text(s), Ty::Enum(i)) = (q, t) {
            return self.text_case(i, s, arm.line);
        }
        match (q, t) {
            (Pattern::Any(name), _) => {
                if arm.patterns.len() > 1 && name.is_some() {
                    return err(arm.line, "patterns that share an arm can't name values".into());
                }
                if let (Some(n), Ty::Enum(i)) = (name, t) {
                    let e = &p.types.enums[i as usize];
                    // An import can have given the name another one.
                    let n = p.names.plain(*p.sees.get(&self.file).and_then(|s| s.get(n)).unwrap_or(n));
                    if e.cases.iter().any(|c| p.names.plain(c.name) == n) {
                        let e = p.names.get(e.name);
                        return err(arm.line, format!("`{n}` names any value here, but it is also a case of `{e}`. Write `{e}.{n}` for the case, or use another name"));
                    }
                }
                self.vars.extend(name.map(|n| (n, t, false)));
                Ok(())
            }
            (Pattern::Int(_), Ty::Int) | (Pattern::Bool(_), Ty::Bool) | (Pattern::Text(_), Ty::Text) => Ok(()),
            (Pattern::Case(n, names, of), Ty::Enum(i)) => {
                let e = &p.types.enums[i as usize];
                let f = p.names.get(*n);
                if let Some(of) = of.filter(|&of| of != e.name) {
                    let (name, right) = (p.names.get(of), p.names.get(e.name));
                    // Without the enum's name, a small letter starts a name for any value.
                    let hint = if f.starts_with(|c: char| c.is_ascii_uppercase()) { format!(". Write only `{f}`") } else { String::new() };
                    return err(arm.line, match (p.same(of, e.name), p.by_name.contains_key(&of)) {
                        (true, false) => format!("there is no enum `{name}`"),
                        (true, true) => format!("this value is the `{right}` of another file{hint}"),
                        _ => format!("this value is `{right}`, not `{name}`{hint}"),
                    });
                }
                let Some(c) = e.find(*n) else {
                    return err(arm.line, format!("`{}` has no case `{f}`", p.names.get(e.name)));
                };
                let Some(names) = names else { return Ok(()) };
                let fields = &e.cases[c].fields;
                if names.len() != fields.len() {
                    return err(arm.line, format!("`{f}` holds {}, not {}", values(fields.len()), names.len()));
                }
                if arm.patterns.len() > 1 && names.iter().any(|n| n.is_some()) {
                    return err(arm.line, "patterns that share an arm can't name values".into());
                }
                for (i, n) in names.iter().enumerate() {
                    if let Some(n) = n {
                        if names[..i].contains(&Some(*n)) {
                            return err(arm.line, format!("`{}` is used twice", p.names.get(*n)));
                        }
                        self.vars.push((*n, p.types.held(&e.cases[c], i), false));
                    }
                }
                Ok(())
            }
            _ => err(arm.line, format!("this pattern doesn't fit {}", p.show(t))),
        }
    }
    fn match_type(&mut self, x: &Expr, arms: &[Arm], want: Ty, line: u32) -> Res<Ty> {
        let t = self.expr(x, Ty::Unit)?;
        if matches!(t, Ty::Unit | Ty::Never | Ty::Empty) {
            return err(line, "this has no value to match".into());
        }
        // Two patterns for the same case are the same, whatever names they give.
        let same = |a: &Pattern, b: &Pattern| match (a, b) {
            (Pattern::Case(a, ..), Pattern::Case(b, ..)) => a == b,
            _ => a == b,
        };
        let mut seen: Vec<&Pattern> = vec![];
        let mut out = None;
        for arm in arms {
            let depth = self.vars.len();
            for q in &arm.patterns {
                self.pattern(q, t, arm)?;
                if seen.iter().any(|s| same(s, q) || matches!(s, Pattern::Any(_))) {
                    return err(arm.line, "an earlier arm already covers this".into());
                }
                seen.push(q);
            }
            let hint = match out {
                None | Some(Ty::Never) => want,
                Some(t) => t,
            };
            let b = self.block(&arm.body, hint)?;
            self.vars.truncate(depth);
            out = Some(match out {
                None => b,
                Some(Ty::Never) => b,
                Some(Ty::Empty) if b != Ty::Never => {
                    self.fits(Ty::Empty, b, arm.line, "an earlier arm")?;
                    b
                }
                Some(Ty::Int) if b == Ty::Float => {
                    arms.iter().take_while(|x| !std::ptr::eq(*x, arm)).for_each(|x| block_to_float(&x.body));
                    b
                }
                Some(Ty::Float) if b == Ty::Int => {
                    block_to_float(&arm.body);
                    Ty::Float
                }
                Some(a) => {
                    self.fits(b, a, arm.line, "this arm")?;
                    a
                }
            });
        }
        let missing: Vec<String> = match t {
            _ if seen.iter().any(|s| matches!(s, Pattern::Any(_))) => vec![],
            Ty::Enum(e) => {
                let cases = self.p.types.enums[e as usize].cases.iter().map(|c| c.name);
                let left = cases.filter(|&n| !seen.iter().any(|s| match s {
                    Pattern::Case(m, ..) => *m == n,
                    Pattern::Text(s) => **s == *self.p.names.get(n),
                    _ => false,
                }));
                left.map(|n| format!("`{}`", self.p.names.get(n))).collect()
            }
            Ty::Bool => [true, false].iter().filter(|&&b| !seen.contains(&&Pattern::Bool(b))).map(|b| format!("`{b}`")).collect(),
            _ => vec!["every other value, with `_`".into()],
        };
        if !missing.is_empty() {
            return err(line, format!("this `match` also has to cover {}", missing.join(", ")));
        }
        out.map_or_else(|| err(line, "this `match` has no arms".into()), Ok)
    }
    /// `map(list, x => value)` and the like. `want` is for the result.
    fn over_list(&mut self, s: Special, name: &str, args: &[Expr], want: Ty) -> Res<Ty> {
        let t = self.expr(&args[0], Ty::Unit)?;
        let item = match t {
            Ty::Array(a) if matches!(s, Special::Map | Special::Sum | Special::Any | Special::All) => self.p.types.array(a).item,
            Ty::List(l) => self.p.types.item(l),
            _ => return err(args[0].line, format!("`{name}` works on a list, not {}", self.p.show(t))),
        };
        if let (Special::Sum, None) = (s, args.get(1)) {
            return if matches!(item, Ty::Int | Ty::Float) { Ok(item) } else { err(args[0].line, format!("`sum` needs numbers, not {}", self.p.show(item))) };
        }
        let Kind::Each(xs, body) = &self.each_of(&args[1], 1).kind else {
            return err(args[1].line, format!("`{name}` needs something like `x => value`"));
        };
        let [x] = &xs[..] else {
            return err(args[1].line, format!("`{name}` gives its function one value, so it is `x => value`"));
        };
        let hint = match (s, want) {
            (Special::Map, Ty::Array(a)) => self.p.types.array(a).item,
            (Special::Map, Ty::List(w)) => self.p.types.item(w),
            _ => Ty::Unit,
        };
        self.vars.push((*x, item, false));
        self.items.push(*x);
        let (loops, each) = (std::mem::replace(&mut self.loops, 0), std::mem::replace(&mut self.each, true));
        let v = self.expr(body, hint)?;
        self.vars.pop();
        (self.loops, self.each) = (loops, each);
        let (ok, out) = match s {
            Special::Map if matches!(t, Ty::Array(_)) => {
                let Ty::Array(i) = t else { unreachable!() };
                let a = Array { item: body.ty.get(), ..self.p.types.array(i) };
                let mapped = self.p.types.array_of(a);
                check_width(body.line, self.p.array_width(mapped), "this array")?;
                (!matches!(a.item, Ty::Unit | Ty::Never | Ty::Empty), mapped)
            }
            Special::Map => (!matches!(body.ty.get(), Ty::Unit | Ty::Never | Ty::Empty), self.p.types.list_of(body.ty.get())),
            Special::Sum => (matches!(v, Ty::Int | Ty::Float), v),
            Special::SortBy => (matches!(v, Ty::Int | Ty::Float | Ty::Text), t),
            Special::Filter => (v == Ty::Bool, t),
            Special::Position => (v == Ty::Bool, Ty::Int),
            _ => (v == Ty::Bool, Ty::Bool),
        };
        if !ok {
            let needs = match s {
                Special::Map => "a value",
                Special::Sum => "a number",
                Special::SortBy => "a number or a string",
                _ => "a boolean",
            };
            return err(body.line, format!("`{name}` needs {needs} for each item, not {}", self.p.show(v)));
        }
        Ok(out)
    }
    /// `x => f(x)` if `e` is the name of a function.
    fn each_of<'e>(&self, e: &'e Expr, takes: usize) -> &'e Expr
    where
        'p: 'e,
    {
        let names: Vec<Sym> = MADE_UP[..takes].iter().map(|n| self.p.names.find(n).unwrap()).collect();
        let Some(call) = called(e, names.iter().map(|&n| Expr::new(e.line, Kind::Var(n))).collect()) else { return e };
        self.p.write(e, Expr::new(e.line, Kind::Each(names, Box::new(Expr::new(e.line, call)))))
    }
    /// `reduce(list, (total, x) => value, start)`.
    fn reduce(&mut self, args: &[Expr], want: Ty) -> Res<Ty> {
        let list = self.expr(&args[0], Ty::Unit)?;
        let (Ty::List(l), Kind::Each(names, body)) = (list, &self.each_of(&args[1], 2).kind) else {
            return err(args[1].line, "`reduce` works like `list.reduce((total, x) => total + x, 0)`".into());
        };
        let [total, x] = names[..] else {
            return err(args[1].line, "`reduce` needs `(total, x) => value`".into());
        };
        let mut t = self.expr(&args[2], want)?;
        if t == Ty::Empty {
            return err(args[2].line, "this list's type isn't clear. Give it a name and a type first".into());
        }
        let (loops, each) = (std::mem::replace(&mut self.loops, 0), std::mem::replace(&mut self.each, true));
        self.vars.push((total, t, false));
        self.vars.push((x, self.p.types.item(l), false));
        let at = self.vars.len() - 2;
        let mut got = self.expr(body, t)?;
        if (t, got) == (Ty::Int, Ty::Float) {
            // `0` is a fine start for a number too.
            to_float(&args[2]);
            t = Ty::Float;
            self.vars[at].1 = t;
            got = self.expr(body, t)?;
        }
        if (t, got) == (Ty::Float, Ty::Int) {
            to_float(body);
            got = t;
        }
        self.vars.truncate(at);
        (self.loops, self.each) = (loops, each);
        self.fits(got, t, body.line, "the value for each item")?;
        Ok(t)
    }
    fn arithmetic(&self, op: Op, t: Ty, line: u32) -> Res<Ty> {
        match (op, t) {
            (_, Ty::Int) | (Op::Add, Ty::Text) => Ok(t),
            (_, Ty::Float) if !op.bits() => Ok(t),
            (_, Ty::Bool) if op.bits() => err(line, format!("{} works on ints. For booleans there are `&&`, `||` and `!=`", symbol(op))),
            _ => err(line, format!("{} doesn't work on {}{}", symbol(op), self.p.show(t), self.open(t))),
        }
    }
    /// How to say that a type parameter stands for a number.
    fn open(&self, t: Ty) -> String {
        if !self.p.is_open(t) {
            return String::new();
        }
        let t = self.p.show(t);
        format!(", and `{t}` can be any type here. To allow only numbers, write `<{t} extends int | number>`")
    }
    fn uses(&mut self, name: &str, uses: Effects, line: u32) -> Res<()> {
        self.inside.iter_mut().for_each(|x| x.2 |= uses);
        let missing = uses & !self.allowed;
        if missing == 0 {
            return Ok(());
        }
        let m = effect_names(missing);
        if self.constant > 0 {
            return err(line, format!("`{name}` uses {m}. A constant can only use functions without effects"));
        }
        let fix = if let Some((true, _)) = self.of {
            format!("Fake it with `test(\"...\", {{ {m}: fake }}, () => ...)`, or allow it with `{m}: real`")
        } else {
            format!("Add `uses {m}` after its parameters and return type")
        };
        err(line, format!("`{name}` uses {m}, but {} doesn't say so. {fix}", self.owner))
    }
    /// Makes a string out of something that has type `t`.
    fn to_text(&self, e: &Expr, t: Ty) -> Res<()> {
        if t == Ty::Text {
            return Ok(());
        }
        if matches!(t, Ty::Unit | Ty::Never | Ty::Empty) {
            return err(e.line, format!("{} can't be shown as a string", self.p.show(t)));
        }
        self.shows(t);
        cast(e, Ty::Text);
        Ok(())
    }
    /// The names of a struct's fields are part of its text, so a cached result depends on them.
    fn shows(&self, t: Ty) {
        let mut todo = vec![t];
        while let Some(t) = todo.pop() {
            match t {
                Ty::List(l) => todo.push(self.p.types.item(l)),
                Ty::Map(m) => todo.push(self.p.types.map(m).1),
                Ty::Struct(s) => self.depends_on(s),
                _ => {}
            }
        }
    }
    fn depends_on(&self, s: u32) {
        if let Some((test, i)) = self.of {
            self.p.inferred.borrow_mut().push((test, i, s));
        }
    }
    /// What someone who wrote this name was probably looking for.
    fn instead(&self, name: &str) -> String {
        // Another file has it.
        if name.contains(Names::TAG) {
            return String::new();
        }
        if let Some(e) = self.p.names.find(name).and_then(|n| self.enum_with(n)) {
            return format!(". Write `{e}.{name}`");
        }
        let last = name.rsplit('.').next().unwrap();
        if last == "test" {
            return ". A test goes next to functions, and not inside of one. There are no regular expressions".into();
        }
        let known = match last {
            "find" => "`list.filter(x => ...)[0]`, or `findIndex`, which gives -1 if there is none",
            "concat" => "`[...a, ...b]` for lists, and `a + b` for strings",
            "unshift" => "`list = [x, ...list]`",
            "at" => "`list[i]`, and `list[list.length - 1]` for the last item",
            "entries" => "`for (const key of Object.keys(map))`, and `map[key]` inside",
            "keys" | "values" => "`Object.keys(map)` and `Object.values(map)`",
            "has" | "hasOwnProperty" => "`key in map`",
            "Array" | "fill" => "`let list: int[] = []` and `push` in a loop",
            "flat" | "flatMap" => "a loop with `list = [...list, ...more]`",
            "lastIndexOf" => "a loop from the end",
            "match" | "exec" | "search" => "`includes`, `indexOf` and `split`. There are no regular expressions",
            "substr" => "`slice(from, to)`",
            "trimStart" | "trimEnd" | "trimLeft" | "trimRight" => "`trim()`",
"chars" => "`s.split(\"\")`",
            "len" | "size" | "count" => "`x.length`, without parentheses",
            "append" | "add" => "`list.push(x)`",
            "toInt" | "toInteger" => "`parseInt(s)` for a string, and `Math.trunc(x)` for a number",
            "toUpper" | "upper" => "`toUpperCase()`",
            "toLower" | "lower" => "`toLowerCase()`",
            "chr" | "toChar" | "char" | "fromCharCode" => "`String.fromCodePoint(n)`",
            "str" | "string" | "toStr" => "`String(x)`",
            "insert" => "`list.splice(i, 0, x)`",
            "codePointAt" | "ord" => "`s.charCodeAt(i)`, which gives a byte",
            "exit" | "panic" => "`expect(false)`, which stops the program with an error",
            "parse" | "stringify" if name.starts_with("JSON") => "`${value}` for a value's text. Nothing reads JSON by itself",
            "readFileSync" => "`readFile(path)`",
            "writeFileSync" => "`writeFile(path, text)`",
            "localeCompare" => "`a < b`, or `sortBy(x => x.name)`",
            "Set" | "Map" => "`Record<string, boolean>`, which starts as `{}`",
            "assert" => "`expect(condition)`",
            _ => "",
        };
        if !known.is_empty() {
            return format!(". Use {known}");
        }
        let all = self.p.by_name.iter().filter(|g| match g.1 {
            Global::Struct(_) | Global::Enum(_) | Global::Const(_) => false,
            Global::Generic(k) => matches!(self.p.generics[*k].1, Generic::Func(_)),
            _ => true,
        });
        let hidden = ["Page.", "Play.", MADE];
        let near = all.map(|g| self.p.names.get(*g.0)).filter(|n| !hidden.iter().any(|h| n.starts_with(h)) && !Names::is_builtin(n));
        let low = last.to_lowercase();
        let of = name.split_once('.').map_or(String::new(), |n| n.0.to_lowercase());
        if low == "log" && of != "math" {
            return ". Use `console.log(x)` to print, or `Math.log(x)` for the logarithm".into();
        }
        if ["console", "output", "out", "stdout", "io", "process"].contains(&&*of) && !low.starts_with("read") && low != "input" && low != "error" {
            return ". Use `console.log(x)`".into();
        }
        if of == "input" || of == "stdin" {
            return ". Use `readInput()` for all of the input, and `readInput().lines()` for its lines".into();
        }
        let near = near.chain(["length"]).map(|n| (apart(&low, &n.rsplit('.').next().unwrap().to_lowercase()), n)).min();
        let starts = |all: &[&str]| all.iter().any(|w| low.starts_with(w));
        match near {
            Some((0, n)) if name.contains('.') || n.contains('.') => format!(". Use `{n}`"),
            _ if starts(&["read", "stdin", "input", "getline", "scan", "prompt"]) && !low.contains("file") => ". Use `readInput()` for all of the input, and `readInput().lines()` for its lines".into(),
            _ if starts(&["print", "write"]) && !low.contains('f') => ". Use `console.log(x)`".into(),
            Some((d, "length")) if d <= 2 => ". Did you mean `.length`? It has no parentheses".into(),
            // A guess for a short word is mostly wrong.
            Some((d, n)) if d <= (last.len() / 4).min(2) => format!(". Did you mean `{n}`?"),
            _ if starts(&["print", "write", "log", "out", "echo", "say", "show", "display", "put", "emit", "console", "stdout"]) => ". Use `console.log(x)`".into(),
            _ => format!(". `console.log(x)` prints, and `{} guide` in the command line lists all there is", crate::NAME),
        }
    }
    /// The name of an enum with this case.
    fn enum_with(&self, case: Sym) -> Option<&'p str> {
        let p = self.p;
        let has = |e: &Enum| e.cases.iter().any(|c| c.0 == case).then_some(e.name);
        let some = p.enums.iter().find_map(|e| has(&e.1)).or_else(|| p.generics.iter().find_map(|g| if let Generic::Enum(e) = g.1 { has(e) } else { None }));
        some.map(|n| p.names.get(n))
    }
    /// Lays out types that this made.
    fn settle(&self, line: u32) -> Res<()> {
        self.p.settle().map_err(|(_, e)| Error { line, ..e })
    }
    /// The struct that `{ ... }` is, going by its fields.
    fn guess(&mut self, entries: &[Entry], line: u32) -> Res<u32> {
        let p = self.p;
        let fits = |s: &Struct| s.fields.len() == entries.len() && s.fields.iter().all(|f| entries.iter().any(|e| e.name == Some(f.0)));
        // What comes from the compiler is in files that don't say what they see, and everyone sees it.
        let sees = |file: usize, n: Sym| p.sees.get(&self.file).is_none_or(|s| s.contains_key(&n)) || !p.sees.contains_key(&file);
        let mut all: Vec<(Sym, Global, bool)> = vec![];
        for (i, (file, s)) in p.structs.iter().enumerate() {
            let i = i as u32;
            if matches!(s, Of::Read(_)) && fits(s) {
                all.push((s.name, Global::Struct(i), sees(*file, s.name)));
            }
        }
        for (k, (file, g)) in p.generics.iter().enumerate() {
            match g {
                Generic::Struct(s) if fits(s) => all.push((s.name, Global::Generic(k), sees(*file, s.name))),
                _ => {}
            }
        }
        // Those that this file sees come first, whatever else there is in other files.
        if all.iter().any(|x| x.2) {
            all.retain(|x| x.2);
        }
        match all[..] {
            [(_, Global::Struct(i), _)] => {
                self.depends_on(i);
                Ok(i)
            }
            [(name, Global::Generic(k), _)] => {
                let Generic::Struct(s) = p.generics[k].1 else { unreachable!() };
                let given: Vec<_> = entries.iter().map(|e| (&s.fields.iter().find(|f| Some(f.0) == e.name).unwrap().1, &e.value, false)).collect();
                let (types, _) = self.infer(k, &given, None, Ty::Unit, line, &mut vec![])?;
                let Ty::Struct(i) = p.type_for(k, types, line)? else { unreachable!("`{}` is a struct", p.names.get(name)) };
                self.settle(line)?;
                self.depends_on(i);
                Ok(i)
            }
            [] => err(line, "no type has just these fields. Say which type this is, as in `const x: Name = { ... }`".into()),
            _ => {
                let names: Vec<_> = all.iter().map(|x| p.names.get(x.0)).collect();
                err(line, format!("this could be {}. Say which, as in `const x: {} = {{ ... }}`", names.join(" or "), names[0]))
            }
        }
    }

    // ---- Type parameters ----

    /// Whether this names a type parameter that nothing is known about yet.
    fn unknown(t: &TypeExpr, known: &[(Sym, Option<Ty>)]) -> bool {
        match t {
            TypeExpr::Name(n) => known.contains(&(*n, None)),
            TypeExpr::Array(t, _) | TypeExpr::List(t) => Self::unknown(t, known),
            TypeExpr::Map(k, v) => Self::unknown(k, known) || Self::unknown(v, known),
            TypeExpr::With(_, v) => v.iter().any(|t| Self::unknown(t, known)),
            TypeExpr::Func(v, ret) => v.iter().any(|t| Self::unknown(&t.1, known)) || ret.as_ref().is_some_and(|t| Self::unknown(t, known)),
            TypeExpr::Known(_) => false,
        }
    }
    /// Learns what the type parameters in `q` are from a value of type `t` in its place. `loose` are
    /// those that only an int says to be int, so they can still be number. A type that doesn't fit is
    /// an error later.
    fn learn(&self, q: &TypeExpr, t: Ty, known: &mut [(Sym, Option<Ty>)], loose: &mut Vec<Sym>, whole: bool) {
        let p = self.p;
        match (q, t) {
            (_, Ty::Unit | Ty::Never | Ty::Empty) => {}
            (TypeExpr::Name(n), _) => {
                let Some(k) = known.iter_mut().find(|k| k.0 == *n) else { return };
                match k.1 {
                    None => {
                        k.1 = Some(t);
                        if whole && t == Ty::Int {
                            loose.push(*n);
                        }
                    }
                    Some(Ty::Int) if loose.contains(n) => {
                        if t == Ty::Float {
                            k.1 = Some(t);
                        }
                        if t == Ty::Float || !whole {
                            loose.retain(|l| l != n);
                        }
                    }
                    _ => {}
                }
            }
            (TypeExpr::Array(q, _), Ty::Array(i)) => self.learn(q, p.types.array(i).item, known, loose, false),
            (TypeExpr::List(q), Ty::List(l)) => self.learn(q, p.types.item(l), known, loose, false),
            (TypeExpr::Map(k, v), Ty::Map(m)) => {
                self.learn(k, p.types.map(m).0, known, loose, false);
                self.learn(v, p.types.map(m).1, known, loose, false);
            }
            (TypeExpr::With(n, types), Ty::Struct(_) | Ty::Enum(_)) => {
                let g = if let Ty::Struct(s) = t { Global::Struct(s) } else if let Ty::Enum(e) = t { Global::Enum(e) } else { return };
                let Some((k, made_for)) = p.from.borrow().get(&g).cloned() else { return };
                if p.by_name.get(n) == Some(&Global::Generic(k)) {
                    types.iter().zip(made_for).for_each(|(q, t)| self.learn(q, t, known, loose, false));
                }
            }
            _ => {}
        }
    }
    /// Whether something has a type only because of where it is used: `[]`, `{}` or `Option.None`.
    fn empty(&self, e: &Expr) -> bool {
        match &e.kind {
            Kind::List(v) => v.is_empty(),
            Kind::Object(None, v) => v.is_empty(),
            Kind::Field(x, _) => matches!(x.kind, Kind::Var(n) if matches!(self.enum_named(n), Some(Global::Generic(_)))),
            _ => false,
        }
    }
    /// Whether the type of `e` may depend on where it is used.
    fn unsure(&self, e: &Expr) -> bool {
        match &e.kind {
            Kind::Object(None, _) => true,
            Kind::List(v) => v.iter().all(|e| self.unsure(e)),
            Kind::Method(n, args) => {
                if let (Kind::Var(v), rest) = (&args[0].kind, &args[1..]) {
                    if let Some(g) = self.enum_named(*v) {
                        return matches!(g, Global::Generic(_)) && rest.iter().all(|e| self.unsure(e));
                    }
                }
                let (n, args) = self.spaced(*n, args);
                matches!(self.p.by_name.get(&n), Some(Global::Generic(_))) && args.iter().all(|e| self.unsure(e))
            }
            Kind::Call(n, args) => matches!(self.p.by_name.get(n), Some(Global::Generic(_))) && args.iter().all(|e| self.unsure(e)),
            _ => self.empty(e),
        }
    }
    /// Whether a call in `e` is of something generic, which can become something else by what it is used as.
    fn has_generic(&self, e: &Expr) -> bool {
        let mut found = false;
        crate::ir::walk(e, &mut |k: &Kind| {
            let n = match k {
                Kind::Call(n, _) => *n,
                Kind::Method(n, args) => self.spaced(*n, args).0,
                _ => return,
            };
            found |= matches!(self.p.by_name.get(&n), Some(Global::Generic(_)));
        });
        found
    }
    /// Looks at one more value for a type parameter that is an int only because of a value before it.
    fn widen(&mut self, (q, e, by_ref): &(&TypeExpr, &Expr, bool), t: &mut Option<Ty>, known: &mut [(Sym, Option<Ty>)], loose: &mut Vec<Sym>) -> Res<()> {
        if t.is_none() && matches!(q, TypeExpr::Name(n) if loose.contains(n)) && !self.unsure(e) && !self.has_generic(e) {
            let own = if *by_ref { self.place(e)? } else { self.expr(e, Ty::Unit)? };
            *t = Some(own);
            self.learn(q, own, known, loose, !by_ref);
        }
        Ok(())
    }
    /// Finds out what the type parameters of generic `k` are, from the values in the places of
    /// certain types, each with whether it is a variable that changes, and from what the whole is
    /// used as. Also returns the types of those values that it had to look at for that.
    fn infer(&mut self, k: usize, given: &[(&TypeExpr, &Expr, bool)], ret: Option<&TypeExpr>, want: Ty, line: u32, functions: &mut Vec<(usize, Function)>) -> Res<(Vec<Ty>, Vec<Option<Ty>>)> {
        let p = self.p;
        let g = &p.generics[k].1;
        let name = p.names.get(g.name());
        let mut types = vec![None; given.len()];
        if let Some(said) = self.types.take() {
            let all = said.iter().map(|t| p.resolve(t, line)).collect::<Res<Vec<_>>>()?;
            p.allowed(g, &all, line)?;
            return Ok((all, types));
        }
        let mut known: Vec<(Sym, Option<Ty>)> = g.types().iter().map(|q| (q.name, None)).collect();
        let mut loose = vec![];
        // Those that say little themselves come last, when most is known.
        // What a function gives back can say what another one gets.
        // Each round but the first two can only go on from what the one before it found.
        let mut round = 0;
        loop {
            let late = round > 0;
            let before = known.clone();
            for (i, (q, e, by_ref)) in given.iter().enumerate() {
                if let TypeExpr::Func(params, ret) = q {
                    if types[i].is_some() || !Self::unknown(q, &known) || params.iter().any(|q| Self::unknown(&q.1, &known)) {
                        continue;
                    }
                    // A value after it can still make an int a number.
                    for j in i + 1..given.len() {
                        self.widen(&given[j], &mut types[j], &mut known, &mut loose)?;
                    }
                    let meaning: Vec<_> = known.iter().filter_map(|k| Some((k.0, k.1?))).collect();
                    let mut put = Put(&meaning);
                    let params = params.iter().map(|q| Ok((p.resolve(&put.of(&q.1), line)?, q.0))).collect::<Res<Vec<_>>>()?;
                    self.settle(line)?;
                    let f = self.function(e, name, &params, None)?;
                    let gives = self.gives(&f);
                    if gives == Ty::Unit {
                        return err(e.line, format!("`{name}` needs a function that gives something back here"));
                    }
                    functions.push((i, f));
                    types[i] = Some(gives);
                    self.learn(ret.as_ref().unwrap(), gives, &mut known, &mut loose, true);
                    continue;
                }
                self.widen(&given[i], &mut types[i], &mut known, &mut loose)?;
                if types[i].is_some() || !Self::unknown(q, &known) || self.unsure(e) && (!late || self.empty(e)) {
                    continue;
                }
                let own = if *by_ref { self.place(e)? } else { self.expr(e, Ty::Unit)? };
                types[i] = Some(own);
                self.learn(q, own, &mut known, &mut loose, !by_ref);
            }
            if let Some(ret) = ret {
                self.learn(ret, want, &mut known, &mut loose, false);
            }
            round += 1;
            if round > 2 && known == before {
                break;
            }
        }
        for (k, q) in known.iter_mut().zip(g.types()) {
            if let (Some(Ty::Int), Limit::Types(v), true) = (k.1, &q.limit, loose.contains(&k.0)) {
                let all = v.iter().map(|t| if let TypeExpr::Name(n) = t { p.names.get(*n) } else { "" }).collect::<Vec<_>>();
                if all.contains(&"number") && !all.contains(&"int") {
                    k.1 = Some(Ty::Float);
                }
            }
        }
        if let Some((n, _)) = known.iter().find(|k| k.1.is_none()) {
            let ints = vec!["int"; known.len()].join(", ");
            let how = if let Generic::Func(_) = g { format!("`{name}<{ints}>(...)`") } else { format!("`const x: {name}<{ints}> = ...`") };
            return err(line, format!("nothing here says what `{}` of `{name}` is. Write it, as in {how}", p.names.get(*n)));
        }
        let mut all: Vec<Ty> = known.iter().map(|k| k.1.unwrap()).collect();
        // `Option.Some([1])` as an `Option<number[]>`: what it is used as says it all, and the values become that.
        if let (Some(TypeExpr::With(..) | TypeExpr::List(_) | TypeExpr::Array(..) | TypeExpr::Map(..)), true) = (ret, functions.is_empty()) {
            let mut used: Vec<(Sym, Option<Ty>)> = known.iter().map(|k| (k.0, None)).collect();
            self.learn(ret.unwrap(), want, &mut used, &mut vec![], false);
            let used: Vec<Ty> = used.iter().filter_map(|k| k.1).collect();
            if used.len() == all.len() && used != all {
                all = used;
                types.fill(None);
            }
        }
        p.allowed(g, &all, line)?;
        Ok((all, types))
    }
    /// A call of generic function `k`. `args` come with the numbers of their parameters.
    fn call_generic(&mut self, e: &Expr, k: usize, args: &[(usize, &Expr)], before: &[Expr], want: Ty) -> Res<Ty> {
        let p = self.p;
        let Generic::Func(f) = p.generics[k].1 else { unreachable!() };
        let name = p.names.get(f.name);
        let given: Vec<_> = args.iter().map(|a| (&f.params[a.0].ty, a.1, f.params[a.0].by_ref)).collect();
        let mut functions = vec![];
        let (mut types, known) = self.infer(k, &given, f.ret.as_ref(), want, e.line, &mut functions)?;
        let meaning = Program::meaning(&p.generics[k].1, &types);
        let mut put = Put(&meaning);
        let types_of: Vec<_> = f.params.iter().map(|q| put.of(&q.ty)).collect();
        let is_function = |i: usize| matches!(types_of[i], TypeExpr::Func(..));
        let params = f.params.iter().zip(&types_of).map(|(q, t)| Ok((q.name, if let TypeExpr::Func(..) = t { Ty::Unit } else { p.resolve(t, e.line)? }, false))).collect::<Res<Vec<_>>>()?;
        let ret = f.ret.as_ref().map_or(Ok(Ty::Unit), |t| p.resolve(&put.of(t), e.line))?;
        self.settle(e.line)?;
        let refs: Vec<usize> = (0..f.params.len()).filter(|&i| f.params[i].by_ref).collect();
        for (&(i, a), t) in args.iter().zip(known) {
            let q = &params[i];
            if is_function(i) {
                continue;
            }
            match t {
                _ if refs.contains(&i) => self.by_ref(name, &before[..i], &refs, a, q, t)?,
                Some(t) => self.becomes(a, t, q.1, "this argument")?,
                None => self.value(a, q.1, "this argument")?,
            }
        }
        self.uses(name, f.uses, e.line)?;
        // What the functions change, and all that they use.
        let (mut changed, mut used): (Vec<(usize, Sym)>, Vec<(usize, Sym)>) = (vec![], vec![]);
        for (at, &(i, a)) in args.iter().enumerate().filter(|a| is_function(a.1.0)) {
            let (want, gives) = p.func_type(&types_of[i], e.line)?;
            self.settle(e.line)?;
            let function = match functions.iter().position(|x| x.0 == at) {
                Some(k) => match functions.swap_remove(k).1 {
                    Function::Known(t) if (p.as_given(t).unwrap().ret, gives) == (Ty::Int, Ty::Float) => self.function(a, name, &want, Some(gives))?,
                    f => f,
                },
                None => self.function(a, name, &want, Some(gives))?,
            };
            let got = self.gives(&function);
            if (got, gives) != (Ty::Int, Ty::Float) {
                self.fits(got, gives, a.line, &format!("what this function gives to `{name}`"))?;
            }
            let taken = match &function {
                Function::Known(t) => {
                    let g = p.as_given(*t).unwrap();
                    if let Kind::Var(n) = a.kind {
                        if g.changes() {
                            changed.push((i, n));
                        }
                        vec![]
                    } else {
                        g.taken.clone()
                    }
                }
                Function::New { taken, .. } => taken.clone(),
            };
            changed.extend(taken.iter().filter(|t| t.2).map(|t| (i, t.0)));
            used.extend(taken.iter().map(|t| (i, t.0)));
            if let Some(s) = self.give(a, function, want, gives)? {
                types.push(s);
            }
        }
        for &(i, a) in args.iter().filter(|a| refs.contains(&a.0)) {
            changed.extend(root(a).map(|n| (i, n)));
        }
        used.extend(&changed);
        if let Some((_, n)) = changed.iter().find(|c| used.iter().any(|u| u.0 != c.0 && u.1 == c.1)) {
            let n = p.names.get(*n);
            return err(e.line, format!("two arguments of `{name}` use `{n}` here, and one of them changes it. Give the other one a copy, as in `const old = {n}`"));
        }
        // A function takes along what its variables hold when it is made, so nothing after it may change them.
        let later = |k: usize, n: Sym| args.iter().skip_while(|a| a.0 != k).skip(1).any(|a| !is_function(a.0) && (a.1.changes(n) || p.changing.passes_in(p.names, a.1, n)));
        if let Some((_, n)) = used.iter().find(|u| is_function(u.0) && later(u.0, u.1)) {
            let n = p.names.get(*n);
            return err(e.line, format!("a function for `{name}` uses `{n}`, and an argument after it changes that. Give that one a line of its own first"));
        }
        if let (Some((_, n)), Kind::Component(..)) = (changed.first(), &e.kind) {
            return err(e.line, format!("this changes `{}`, and a page can't change while it is shown", p.names.get(*n)));
        }
        if let Some((test, i)) = self.of {
            let made = p.func_for(k, types, e.line)?;
            e.made.set(made as u32);
            p.calls.borrow_mut().push((test, i, made));
        }
        Ok(ret)
    }
    /// The variable `n`, if there is one. Each function around this that takes it from outside notes that.
    fn var(&mut self, n: Sym, change: bool) -> Option<(Sym, Ty, bool)> {
        let i = self.vars.iter().rposition(|v| v.0 == n)?;
        for (from, taken, _) in self.inside.iter_mut().filter(|x| i < x.0) {
            debug_assert!(*from <= self.vars.len());
            match taken.iter_mut().find(|t| t.0 == i) {
                Some(t) => t.1 |= change,
                None => taken.push((i, change)),
            }
        }
        Some(self.vars[i])
    }
    /// The type of a value that has to be like others before it.
    fn one_of(&self, before: Option<Ty>, t: Ty, line: u32) -> Res<Ty> {
        Ok(match (before, t) {
            (None | Some(Ty::Never | Ty::Empty), _) => t,
            (Some(Ty::Int), Ty::Float) => t,
            (Some(Ty::Float), Ty::Int) => Ty::Float,
            (Some(b), _) => {
                self.fits(t, b, line, "what this function gives back")?;
                b
            }
        })
    }
    fn gives(&self, f: &Function) -> Ty {
        match f {
            Function::Known(t) => self.p.as_given(*t).unwrap().ret,
            Function::New { ret, .. } => *ret,
        }
    }
    /// Looks at `e` in the place of a function with these parameters, which `name` needs. `want` is
    /// what it has to give back, if that is known.
    fn function(&mut self, e: &Expr, name: &str, want: &[(Ty, bool)], gives: Option<Ty>) -> Res<Function> {
        let p = self.p;
        let made_up = |k: usize| p.names.find(MADE_UP[k]).unwrap();
        let mut named = None;
        let (mut params, mut body) = match &e.kind {
            Kind::Var(n) if self.vars.iter().any(|v| v.0 == *n) => {
                let t = self.var(*n, false).unwrap().1;
                let Some(g) = p.as_given(t) else {
                    return err(e.line, format!("`{name}` needs a function here, and `{}` is {}", p.names.get(*n), p.show(t)));
                };
                if g.changes() {
                    self.var(*n, true);
                }
                if g.params != want {
                    let (got, need) = (g.params.len(), want.len());
                    let how = if got != need { format!("takes {}, and `{name}` gives it {need}", values(got)) } else { format!("is {}, which takes other values than `{name}` gives it", p.show(t)) };
                    return err(e.line, format!("`{}` {how}", p.names.get(*n)));
                }
                if (g.ret, gives) != (Ty::Int, Some(Ty::Float)) {
                    self.uses(name, g.uses, e.line)?;
                    return Ok(Function::Known(t));
                }
                // Its ints have to become numbers, so this is `x => f(x)`.
                let params: Vec<Sym> = (0..want.len()).map(made_up).collect();
                let args = params.iter().map(|&n| Expr::new(e.line, Kind::Var(n))).collect();
                (params, value_block(Expr::new(e.line, Kind::Call(*n, args))))
            }
            Kind::Each(names, body) => {
                if let Some(t) = self.again(e, want, gives)? {
                    return Ok(Function::Known(t));
                }
                if names.len() > want.len() {
                    return err(e.line, format!("`{name}` gives this function {}, not {}", values(want.len()), names.len()));
                }
                (names.clone(), if let Kind::Block(b) = &body.kind { b.clone() } else { value_block(Expr::clone(body)) })
            }
            Kind::Var(_) | Kind::Field(..) => {
                let of = |n: Sym| Some(match p.by_name.get(&n)? {
                    Global::Func(i) => p.funcs[*i].1.params.len(),
                    Global::Generic(k) => if let Generic::Func(f) = p.generics[*k].1 { f.params.len() } else { return None },
                    Global::Builtin(i) => BUILTINS[*i].1.len(),
                    Global::Special(Special::Min | Special::Max | Special::Reduce) => 2,
                    Global::Special(_) => 1,
                    _ => return None,
                });
                let n = match &e.kind {
                    Kind::Var(n) => Some(*n),
                    Kind::Field(x, f) => if let Kind::Var(v) = x.kind { p.spaced(v, *f) } else { None },
                    _ => None,
                };
                let Some((n, takes)) = n.and_then(|n| Some((n, of(n)?))) else {
                    let hint = if let Kind::Var(n) = e.kind { format!("there is no function `{}`{}", p.names.get(n), self.instead(p.names.get(n))) } else { format!("`{name}` needs a function here, as in `x => ...`") };
                    return err(e.line, hint);
                };
                named = Some(n);
                let params: Vec<Sym> = (0..want.len()).map(made_up).collect();
                let args = params.iter().take(takes).map(|&n| Expr::new(e.line, Kind::Var(n))).collect();
                (params, value_block(Expr::new(e.line, Kind::Call(n, args))))
            }
            Kind::Handler(_) => return err(e.line, format!("what starts with `on` is for later, as in `onClick`. Give this parameter of `{name}` another name")),
            _ => return err(e.line, format!("`{name}` needs a function here, as in `x => ...`")),
        };
        // As in JavaScript, a function can leave out the last ones.
        params.extend((params.len()..want.len()).map(made_up));
        if gives == Some(Ty::Unit) {
            discard(&mut body);
        }
        let from = self.vars.len();
        self.vars.extend(params.iter().zip(want).map(|(&n, w)| (n, w.0, w.1)));
        let copies = self.copies.len();
        self.copies.extend(params.iter().zip(want).filter(|x| !x.1.1).map(|x| x.0));
        self.inside.push((from, vec![], 0));
        let old = (std::mem::replace(&mut self.loops, 0), std::mem::replace(&mut self.each, false), std::mem::replace(&mut self.found, Some(gives.filter(|t| *t != Ty::Never))));
        let t = self.block(&body, gives.unwrap_or(Ty::Unit))?;
        let found = std::mem::replace(&mut self.found, old.2).unwrap();
        (self.loops, self.each) = (old.0, old.1);
        let (_, taken, uses) = self.inside.pop().unwrap();
        self.copies.truncate(copies);
        self.vars.truncate(from);
        let line = body.tail.as_ref().map_or(e.line, |x| x.line);
        let ret = match (found, t) {
            (Some(f), Ty::Never) => f,
            (Some(f), Ty::Unit) if f != Ty::Unit => return err(e.line, format!("this function has to give {} at its end too", p.show(f))),
            (found, t) => self.one_of(found, t, line)?,
        };
        if matches!(ret, Ty::Never | Ty::Empty) {
            return err(line, "what this function gives back isn't clear. Give it a name and a type".into());
        }
        let mut taken: Vec<_> = taken.into_iter().map(|(i, c)| (i, self.vars[i], c)).collect();
        taken.sort_by_key(|t| t.0);
        let mut all: Vec<(Sym, Ty, bool)> = vec![];
        for (_, v, c) in taken {
            all.push((v.0, v.1, c));
        }
        Ok(Function::New { params, body, taken: all, uses, ret, name: named })
    }
    /// The struct for `x => value` if this looked at it before, with the same types around it.
    fn again(&mut self, e: &Expr, want: &[(Ty, bool)], gives: Option<Ty>) -> Res<Option<Ty>> {
        let p = self.p;
        let (Some(_), Some(value)) = (self.of, p.written(e)) else { return Ok(None) };
        let t = value.ty.get();
        let g = p.as_given(t).unwrap();
        let same = |v: &(Sym, Ty, bool)| self.vars.iter().rev().find(|x| x.0 == v.0).is_some_and(|x| x.1 == v.1);
        if g.params != want || gives.is_some_and(|t| t != g.ret) || !g.taken.iter().all(same) {
            return Ok(None);
        }
        for v in &g.taken {
            self.var(v.0, v.2);
        }
        self.uses("this function", g.uses, e.line)?;
        Ok(Some(t))
    }
    /// Makes a function out of `f`, and writes down the value that stands for it in the place of `e`.
    /// `None` if no code comes from this.
    fn give(&mut self, e: &Expr, f: Function, want: Vec<(Ty, bool)>, gives: Ty) -> Res<Option<Ty>> {
        let p = self.p;
        let Some(of @ (test, i)) = self.of else { return Ok(None) };
        let (params, body, taken, uses, name) = match f {
            Function::Known(t) => {
                p.calls.borrow_mut().extend(p.as_given(t).and_then(|g| g.func).map(|f| (test, i, f)));
                return Ok(Some(t));
            }
            Function::New { params, body, taken, uses, name, .. } => (params, body, taken, uses, name),
        };
        let write = |t: Ty, all: &[(Sym, Ty, bool)]| {
            let var = |n: Sym, t: Ty| {
                let v = Expr::new(e.line, Kind::Var(n));
                v.ty.set(t);
                v
            };
            let entries = all.iter().map(|v| Entry { name: Some(v.0), key: Expr::new(e.line, Kind::Bool(true)), value: var(v.0, v.1) }).collect();
            let value = Expr::new(e.line, Kind::Object(None, entries));
            value.ty.set(t);
            p.write(e, value);
            e.ty.set(t);
        };
        let key = name.map(|n| (n, want.clone(), gives));
        let known = key.as_ref().and_then(|k| p.named.borrow().get(k).copied());
        if let Some(s) = known {
            p.calls.borrow_mut().extend(p.as_given(Ty::Struct(s)).and_then(|g| g.func).map(|f| (test, i, f)));
            write(Ty::Struct(s), &[]);
            return Ok(Some(Ty::Struct(s)));
        }
        let (file, around) = if test { (p.tests[i].0, &p.tests[i].1.print) } else { (p.funcs[i].0, &p.funcs[i].1.print) };
        // No two of them have the same tokens, and an edit elsewhere doesn't change them.
        let mut h = blake3::Hasher::new();
        let mut names = around.names.clone();
        if let Some(n) = name {
            h.update(p.names.get(n).as_bytes());
            names = vec![n];
        } else {
            let mut counts = p.counts.borrow_mut();
            let count = counts.entry(of).or_default();
            *count += 1;
            h.update(&around.tokens).update(&count.to_le_bytes());
            let types = if test { None } else { p.made_for(Global::Func(i)) };
            for &t in types.iter().flatten() {
                h.update(p.tag(t).as_bytes());
            }
        }
        for t in want.iter().map(|w| w.0).chain([gives]).chain(taken.iter().map(|t| t.1)) {
            h.update(p.tag(t).as_bytes()).update(&[0]);
        }
        let print = Print { tokens: *h.finalize().as_bytes(), names };
        let func = Func {
            name: p.names.find("function").unwrap(),
            line: e.line,
            types: vec![],
            params: taken.iter().map(|&(n, t, c)| (n, t, c)).chain(params.iter().zip(&want).map(|(&n, w)| (n, w.0, w.1)))
                .map(|(name, t, by_ref)| Param { name, ty: TypeExpr::Known(t), mutable: by_ref, by_ref, default: None }).collect(),
            ret: (gives != Ty::Unit).then_some(TypeExpr::Known(gives)),
            uses,
            body,
            export: false,
            declared: false,
            print: print.clone(),
        };
        let mut errors = vec![];
        p.signatures.push(p.signature(file, &func, &mut errors));
        if let Some((_, e)) = errors.pop() {
            return Err(e);
        }
        let made = p.funcs.push((file, Of::Made(Box::new(func))));
        p.calls.borrow_mut().push((test, i, made));
        let t = p.add_given(file, e.line, print, Given { params: want, ret: gives, uses, func: Some(made), taken: taken.clone() });
        self.settle(e.line)?;
        let Ty::Struct(s) = t else { unreachable!() };
        if let Some(k) = key {
            p.named.borrow_mut().insert(k, s);
        }
        write(t, &taken);
        Ok(Some(t))
    }
    /// `f(x)`, where `f` is a parameter.
    fn call_given(&mut self, e: &Expr, n: Sym, g: &Given, args: &[Expr]) -> Res<Ty> {
        let p = self.p;
        let name = p.names.get(n);
        if args.len() != g.params.len() {
            return err(e.line, format!("`{name}` takes {}, not {}", values(g.params.len()), args.len()));
        }
        self.uses(name, g.uses, e.line)?;
        // First what the function takes from around it, which is in `f` itself.
        let from = g.taken.len();
        let mut all: Vec<Expr> = g.taken.iter().map(|t| Expr::new(e.line, Kind::Field(Box::new(Expr::new(e.line, Kind::Var(n))), t.0))).collect();
        all.extend(args.iter().cloned());
        self.passing = true;
        for (a, t) in all.iter().zip(&g.taken) {
            if t.2 {
                a.ty.set(self.place(a)?);
            } else {
                self.expr(a, Ty::Unit)?;
            }
        }
        self.passing = false;
        let refs: Vec<usize> = (0..g.params.len()).filter(|&k| g.params[k].1).collect();
        for (k, (a, q)) in all[from..].iter().zip(&g.params).enumerate() {
            if q.1 {
                let own = p.names.find("value").unwrap_or(n);
                self.by_ref(name, &args[..k], &refs, a, &(own, q.0, false), None)?;
            } else {
                self.value(a, q.0, "this argument")?;
            }
        }
        if let (Some((test, i)), Some(f)) = (self.of, g.func) {
            p.calls.borrow_mut().push((test, i, f));
            p.write(e, Expr::new(e.line, Kind::Call(n, all)));
        }
        Ok(g.ret)
    }
    /// `<List items={x} />`, where `List` has type parameters.
    fn generic_component(&mut self, e: &Expr, k: usize, f: &Func, args: &[(Sym, Expr)]) -> Res<Ty> {
        let p = self.p;
        let name = p.names.get(f.name);
        let mut all = vec![];
        for (a, value) in args {
            let Some(i) = f.params.iter().position(|q| p.same(q.name, *a)) else {
                return err(value.line, format!("`{name}` has no parameter `{}`", p.names.get(*a)));
            };
            all.push((i, value));
        }
        if let Some(q) = f.params.iter().find(|q| q.by_ref) {
            return err(e.line, format!("`{name}` changes `{}`, and a page can't change while it is shown", p.names.get(q.name)));
        }
        if let Some(i) = (0..f.params.len()).find(|&i| f.params[i].default.is_none() && all.iter().all(|a| a.0 != i)) {
            return err(e.line, format!("`<{name}>` also needs `{}`", p.names.get(f.params[i].name)));
        }
        self.call_generic(e, k, &all, &[], Ty::Unit)
    }
    /// The enum that `n` in `n.f` is, unless `n` is a variable. `None` for one with type parameters
    /// that aren't known yet.
    fn enum_named(&self, n: Sym) -> Option<Global> {
        if self.vars.iter().any(|v| v.0 == n) {
            return None;
        }
        match self.p.by_name.get(&n) {
            Some(&g @ Global::Enum(_)) => Some(g),
            Some(&g @ Global::Generic(k)) if matches!(self.p.generics[k].1, Generic::Enum(_)) => Some(g),
            _ => None,
        }
    }
    /// `Option.Some(x)`.
    fn case_named(&mut self, e: &Expr, g: Global, case: Sym, args: &[Expr], want: Ty) -> Res<Ty> {
        let p = self.p;
        let k = match g {
            Global::Enum(i) => return self.case(i, case, args, &[], e.line),
            Global::Generic(k) => k,
            _ => unreachable!(),
        };
        let Generic::Enum(info) = p.generics[k].1 else { unreachable!() };
        let (n, f) = (p.names.get(info.name), p.names.get(case));
        let Some((_, held)) = info.cases.iter().find(|c| c.0 == case) else {
            return err(e.line, format!("`{n}` has no case `{f}`"));
        };
        if args.len() != held.len() {
            return err(e.line, format!("`{n}.{f}` holds {}, not {}", values(held.len()), args.len()));
        }
        let ret = TypeExpr::With(info.name, info.types.iter().map(|q| TypeExpr::Name(q.name)).collect());
        let given: Vec<_> = held.iter().zip(args).map(|(q, a)| (q, a, false)).collect();
        let (types, known) = self.infer(k, &given, Some(&ret), want, e.line, &mut vec![])?;
        let Ty::Enum(i) = p.type_for(k, types, e.line)? else { unreachable!() };
        self.settle(e.line)?;
        e.made.set(i);
        self.case(i, case, args, &known, e.line)
    }
    fn expr(&mut self, e: &Expr, want: Ty) -> Res<Ty> {
        e.cast.set(Cast::None);
        let t = self.find_type(e, want)?;
        // From here on, an empty list is of the type that it is used as.
        e.ty.set(if t == Ty::Empty && matches!(want, Ty::List(_) | Ty::Map(_)) { want } else { t });
        Ok(t)
    }
    fn find_type(&mut self, e: &Expr, want: Ty) -> Res<Ty> {
        let p = self.p;
        let whole = std::mem::take(&mut self.whole);
        if self.types.is_some() {
            let f = match &e.kind {
                Kind::Call(n, _) => Some(*n),
                Kind::Method(n, args) => Some(self.spaced(*n, args).0),
                _ => None,
            };
            if !matches!(f.and_then(|n| p.by_name.get(&n)), Some(Global::Generic(_))) {
                return err(e.line, "what this calls has no type parameters".into());
            }
        }
        Ok(match &e.kind {
            Kind::Int(_) => Ty::Int,
            Kind::Float(_) => Ty::Float,
            Kind::Bool(_) => Ty::Bool,
            Kind::Text(s) => {
                if let Ty::Enum(i) = want {
                    self.text_case(i, s, e.line)?;
                    return Ok(want);
                }
                Ty::Text
            }
            Kind::Var(n) => match (self.var(*n, false), p.by_name.get(n)) {
                (Some(v), _) if !self.passing && p.as_given(v.1).is_some() => {
                    return err(e.line, format!("`{0}` is a function, so this can only call it, as in `{0}(...)`, or give it to another function", p.names.get(*n)));
                }
                (Some(v), _) => v.1,
                (None, Some(&Global::Const(i))) => p.constant_type(i, self.constant)?,
                _ => {
                    let name = p.names.get(*n);
                    let hint = match (self.enum_with(*n), name) {
                        (Some(x), _) => format!(". Write `{x}.{name}`"),
                        (_, "stdin" | "Input") => ". The input is `readInput()`".into(),
                        (_, "stdout" | "Console" | "process") => ". `console.log(x)` prints".into(),
                        (_, "null" | "None" | "nil") => ". Use an `enum` with a case for nothing".into(),
                        _ => String::new(),
                    };
                    return err(e.line, format!("there is no variable `{name}`{hint}"));
                }
            },
            Kind::Field(x, f) => {
                if let Kind::Var(n) = &x.kind {
                    if let Some(g) = self.enum_named(*n) {
                        return self.case_named(e, g, *f, &[], want);
                    }
                }
                let t = self.expr(x, Ty::Unit)?;
                if *f == p.len && matches!(t, Ty::Text | Ty::Array(_) | Ty::List(_) | Ty::Map(_)) {
                    return Ok(Ty::Int);
                }
                if let Ty::Map(m) = t {
                    match p.names.get(*f) {
                        "keys" => return Ok(p.types.list_of(p.types.map(m).0)),
                        "values" => return Ok(p.types.list_of(p.types.map(m).1)),
                        _ => {}
                    }
                }
                self.field(t, *f, e.line)?
            }
            Kind::Index(x, i, _) => {
                let t = self.expr(x, Ty::Unit)?;
                if let Ty::Array(a) = t { return self.array_index(a, i); }
                if let Ty::Map(m) = t {
                    let (key, value) = p.types.map(m);
                    self.value(i, key, "the key")?;
                    return Ok(value);
                }
                self.value(i, Ty::Int, "the index")?;
                match t {
                    Ty::List(l) => p.types.item(l),
                    Ty::Text => Ty::Text,
                    t => return err(e.line, format!("{} has no items", p.show(t))),
                }
            }
            Kind::List(items) if matches!(want, Ty::Array(_)) => {
                let Ty::Array(i) = want else { unreachable!() };
                let a = p.types.array(i);
                if a.index != Ty::Int {
                    return err(e.line, format!("give one value for each case of {} in `{{ }}`", p.show(a.index)));
                }
                if items.len() != a.len {
                    return err(e.line, format!("{} needs {} items, got {}", p.show(want), a.len, items.len()));
                }
                for x in items { self.value(x, a.item, "the array item")?; }
                want
            }
            Kind::List(items) if items.is_empty() && matches!(want, Ty::Map(_)) => return err(e.line, "an empty map is `{}`".into()),
            Kind::List(items) => {
                let mut item = match want {
                    Ty::List(l) => p.types.item(l),
                    _ => Ty::Unit,
                };
                let mut empty = vec![];
                for (k, x) in items.iter().enumerate() {
                    if let Kind::Spread(l) = &x.kind {
                        let hint = if item == Ty::Unit { Ty::Unit } else { p.types.list_of(item) };
                        match self.expr(l, hint)? {
                            Ty::Empty => empty.push((x, l)),
                            Ty::List(l) if item == Ty::Unit => item = p.types.item(l),
                            Ty::List(l) if p.types.item(l) == item => {}
                            t => return err(x.line, format!("`...` needs a list of the same type, not {}", p.show(t))),
                        }
                        x.ty.set(l.ty.get());
                        continue;
                    }
                    let t = self.expr(x, item)?;
                    if item == Ty::Unit {
                        if matches!(t, Ty::Unit | Ty::Never | Ty::Empty) {
                            return err(x.line, "this list's type isn't clear. Give it a name and a type".into());
                        }
                        item = t;
                    }
                    match (t, item) {
                        (Ty::Int, Ty::Float) => to_float(x),
                        (Ty::Float, Ty::Int) if !matches!(want, Ty::List(_)) && !items[..k].iter().any(|x| matches!(x.kind, Kind::Spread(_))) => {
                            items[..k].iter().for_each(to_float);
                            item = t;
                        }
                        _ => self.fits(t, item, x.line, "this item")?,
                    }
                }
                if item == Ty::Unit {
                    return Ok(Ty::Empty);
                }
                let list = p.types.list_of(item);
                // What was empty before the first item is of the same type.
                for (x, l) in empty {
                    self.expr(l, list)?;
                    x.ty.set(l.ty.get());
                }
                list
            }
            Kind::Spread(_) => return err(e.line, "`...` only works in a list, or first in `{ }`".into()),
            Kind::Object(None, entries) if matches!(want, Ty::Array(_)) => {
                let Ty::Array(i) = want else { unreachable!() };
                let a = p.types.array(i);
                let Ty::Enum(index) = a.index else { return err(e.line, format!("write the items of {} in `[ ]`", p.show(want))) };
                let info = &p.types.enums[index as usize];
                let mut seen = vec![false; a.len];
                for x in entries {
                    let Some(k) = x.name.and_then(|n| info.find(n)) else {
                        return err(x.key.line, format!("expected a case of {} as an array index", p.show(a.index)));
                    };
                    if seen[k] { return err(x.key.line, format!("`{}` is given twice", p.names.get(info.cases[k].name))); }
                    seen[k] = true;
                    self.value(&x.value, a.item, "the array item")?;
                }
                if let Some(k) = seen.iter().position(|s| !s) {
                    return err(e.line, format!("{} also needs `{}`", p.show(want), p.names.get(info.cases[k].name)));
                }
                want
            }
            Kind::Object(None, entries) if matches!(want, Ty::Map(_)) || entries.iter().any(|x| x.name.is_none()) => {
                let (mut key, mut value) = if let Ty::Map(m) = want { p.types.map(m) } else { (Ty::Unit, Ty::Unit) };
                for x in entries {
                    for (x, t, what) in [(&x.key, &mut key, "this key"), (&x.value, &mut value, "this value")] {
                        if *t != Ty::Unit {
                            self.value(x, *t, what)?;
                            continue;
                        }
                        *t = self.expr(x, Ty::Unit)?;
                        if matches!(*t, Ty::Unit | Ty::Never | Ty::Empty) {
                            return err(x.line, "this map's type isn't clear. Give it a name and a type".into());
                        }
                    }
                }
                p.key(key, e.line)?;
                p.types.map_of(key, value)
            }
            Kind::Object(None, entries) if entries.is_empty() && matches!(want, Ty::List(_)) => return err(e.line, "an empty list is `[]`".into()),
            Kind::Object(None, entries) if entries.is_empty() && !matches!(want, Ty::Struct(_)) => Ty::Empty,
            Kind::Object(rest, given) => {
                let s = match (rest, want) {
                    (Some(x), _) => match self.expr(x, want)? {
                        Ty::Struct(s) => s,
                        t => return err(e.line, format!("`...` needs a struct here, not {}", p.show(t))),
                    },
                    (None, Ty::Struct(s)) => s,
                    _ => self.guess(given, e.line)?,
                };
                if p.stand_ins.borrow().contains(&s) && rest.is_none() {
                    return err(e.line, format!("{} can be any type here, so `{{ ... }}` can't make one", p.show(want)));
                }
                let name = p.names.get(p.types.structs[s as usize].name);
                for (i, x) in given.iter().enumerate() {
                    let Some(f) = x.name else { return err(x.key.line, format!("`{name}` has fixed fields, so this can't be a key")) };
                    let t = self.field(Ty::Struct(s), f, x.value.line)?;
                    let f_name = p.names.get(f);
                    if given[..i].iter().any(|g| g.name == x.name) {
                        return err(x.value.line, format!("`{f_name}` is given twice"));
                    }
                    self.value(&x.value, t, &format!("`{f_name}`"))?;
                }
                let missing = p.types.structs[s as usize].fields.iter().find(|f| !given.iter().any(|g| g.name == Some(f.0)));
                if let (Some(f), None) = (missing, rest) {
                    return err(e.line, format!("`{name}` also needs `{}`", p.names.get(f.0)));
                }
                Ty::Struct(s)
            }
            Kind::Neg(x) => match self.expr(x, Ty::Unit)? {
                t @ (Ty::Int | Ty::Float) => t,
                t => return err(e.line, format!("`-` doesn't work on {}", p.show(t))),
            },
            Kind::Not(x) => {
                self.value(x, Ty::Bool, "the operand of `!`")?;
                Ty::Bool
            }
            Kind::Bin(Op::And | Op::Or, a, b) => {
                self.value(a, Ty::Bool, "the left operand")?;
                self.value(b, Ty::Bool, "the right operand")?;
                Ty::Bool
            }
            Kind::Bin(op, a, b) => {
                let mut ta = self.expr(a, Ty::Unit)?;
                let mut tb = self.expr(b, if *op == Op::Add { Ty::Unit } else { ta })?;
                if ta == Ty::Never || tb == Ty::Never {
                    return err(e.line, "one of these never has a value".into());
                }
                if let (Kind::Text(_), Ty::Enum(_), true) = (&a.kind, tb, *op != Op::Add) {
                    ta = self.expr(a, tb)?;
                }
                if ta == Ty::Empty && (matches!(tb, Ty::List(_)) || matches!((&a.kind, tb), (Kind::Object(..), Ty::Map(_)))) {
                    ta = tb;
                    a.ty.set(tb);
                }
                match (ta, tb) {
                    (Ty::Int, Ty::Int) if *op == Op::Div && !whole => {
                        to_float(a);
                        to_float(b);
                        return Ok(Ty::Float);
                    }
                    (Ty::Int, Ty::Float) => {
                        to_float(a);
                        ta = Ty::Float;
                    }
                    (Ty::Float, Ty::Int) => {
                        to_float(b);
                        tb = Ty::Float;
                    }
                    (Ty::Text, _) | (_, Ty::Text) if *op == Op::Add => {
                        self.to_text(a, ta)?;
                        self.to_text(b, tb)?;
                        return Ok(Ty::Text);
                    }
                    _ => {}
                }
                if ta != tb && !self.matches(tb, ta) {
                    let (x, y) = (p.show(ta), p.show(tb));
                    if let (true, Kind::Bin(o, ..)) = (op.bits() && tb == Ty::Bool, &b.kind) {
                        return err(e.line, format!("{0} comes first here, before {1}, as in JavaScript. Write `(a {2} b)` with parentheses", symbol(*o), symbol(*op), symbol(*op).trim_matches('`')));
                    }
                    return err(e.line, format!("{} needs two values of one type, not {x} and {y}{}", symbol(*op), if self.p.is_open(ta) { self.open(ta) } else { self.open(tb) }));
                }
                match op {
                    Op::Eq | Op::Ne if !matches!(ta, Ty::Unit | Ty::Never | Ty::Empty) => Ty::Bool,
                    Op::Lt | Op::Le | Op::Gt | Op::Ge if matches!(ta, Ty::Int | Ty::Float | Ty::Text) => Ty::Bool,
                    Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Rem | Op::BitAnd | Op::BitOr | Op::BitXor | Op::Left | Op::Right => self.arithmetic(*op, ta, e.line)?,
                    _ => return err(e.line, format!("{} doesn't work on {}{}", symbol(*op), p.show(ta), self.open(ta))),
                }
            }
            Kind::If(c, a, b) => {
                self.value(c, Ty::Bool, "the condition")?;
                let ta = self.block(a, want)?;
                let tb = match b {
                    Some(b) => self.block(b, if ta == Ty::Never { want } else { ta })?,
                    None => Ty::Unit,
                };
                if b.is_none() && !matches!(ta, Ty::Unit | Ty::Never) {
                    return err(e.line, "this needs an `else`, because its value is used".into());
                }
                if let ((Ty::Int, Ty::Float) | (Ty::Float, Ty::Int), Some(b)) = ((ta, tb), b) {
                    block_to_float(if ta == Ty::Int { a } else { b });
                    return Ok(Ty::Float);
                }
                if ta == Ty::Never || ta == Ty::Empty && tb != Ty::Never {
                    self.fits(ta, tb, e.line, "the first branch")?;
                    if ta == Ty::Empty && matches!(tb, Ty::List(_) | Ty::Map(_)) {
                        // Now we know whether this needs [] or {}.
                        self.block(a, tb)?;
                    }
                    return Ok(tb);
                }
                self.fits(tb, ta, e.line, "the `else` branch")?;
                ta
            }
            Kind::Block(b) => self.block(b, want)?,
            Kind::With(x, types) => {
                self.types = Some(types.clone());
                self.expr(x, want)?
            }
            Kind::Component(n, args) => {
                let name = p.names.get(*n);
                if let Some(&Global::Generic(k)) = p.by_name.get(n) {
                    if let Generic::Func(f) = p.generics[k].1 {
                        return self.generic_component(e, k, f, args);
                    }
                }
                let Some(&Global::Func(i)) = p.by_name.get(n) else {
                    return err(e.line, format!("there is no function `{name}`. `<{name}>` calls one that returns Html"));
                };
                let (sig, func) = (&p.signatures[i], &p.funcs[i].1);
                if let Some(&k) = sig.refs.first() {
                    return err(e.line, format!("`{name}` changes `{}`, and a page can't change while it is shown", p.names.get(sig.params[k].0)));
                }
                for (a, value) in args {
                    let Some(q) = sig.params.iter().find(|q| p.same(q.0, *a)) else {
                        let a = p.names.get(*a);
                        let hint = if a == "children" { format!(". To put something inside `<{name}>`, give it a parameter `children: Html`") } else { String::new() };
                        return err(value.line, format!("`{name}` has no parameter `{a}`{hint}"));
                    };
                    self.value(value, q.1, &format!("`{}`", p.names.get(*a)))?;
                }
                if let Some(q) = func.params.iter().find(|q| q.default.is_none() && !args.iter().any(|a| p.same(a.0, q.name))) {
                    return err(e.line, format!("`<{name}>` also needs `{}`", p.names.get(q.name)));
                }
                self.uses(name, func.uses, e.line)?;
                sig.ret
            }
            Kind::Part(place, x) => {
                let t = self.expr(x, Ty::Unit)?;
                let (html, handler) = (p.page_type("Html"), p.page_type("Handler"));
                let ok = match place {
                    Place::Key => matches!(t, Ty::Int | Ty::Text),
                    Place::Event => matches!(t, Ty::Empty) || t == handler,
                    Place::Attribute => matches!(t, Ty::Int | Ty::Float | Ty::Text | Ty::Bool | Ty::Empty) || p.types.plain_enum(t) && t != handler,
                    Place::Child => matches!(t, Ty::Int | Ty::Float | Ty::Text | Ty::Empty) || p.types.plain_enum(t) || t == html || matches!(t, Ty::List(l) if p.types.item(l) == html),
                };
                if t == handler && *place != Place::Event || !ok {
                    return err(x.line, match (place, t) {
                        (Place::Key, _) => format!("a key has to be int or string, not {}", p.show(t)),
                        (Place::Child, Ty::Bool) => "a page can't show a boolean. Write `{condition ? \"yes\" : \"no\"}`, or `{condition && <p>...</p>}`".into(),
                        (Place::Event, _) => format!("an event needs something to do, as in `() => {}.count++`, not {}", p.state.map_or("app", |s| p.names.get(s)), p.show(t)),
                        _ => format!("a page can't show {} here", p.show(t)),
                    });
                }
                if *place == Place::Key { Ty::Int } else { p.page_type("HtmlPart") }
            }
            Kind::Handler(h) => {
                if p.page_type("Handler") == Ty::Unit {
                    return err(e.line, "`() => ...` only works in HTML, as in `<button onClick={() => app.count++}>`".into());
                }
                let mut used = vec![];
                for (n, x) in &h.captures {
                    let outside = root(x).filter(|r| Some(*r) != p.state && self.vars.iter().any(|v| v.0 == *r));
                    if outside.is_some() {
                        used.push((*n, self.expr(x, Ty::Unit)?));
                    }
                }
                p.captures.borrow_mut().insert(h.name, used);
                p.page_type("Handler")
            }
            Kind::Each(..) if want != Ty::Unit && want == p.page_type("Handler") => return err(e.line, "something that a page does later needs a name first, as in `const go = () => app.count++`. In HTML, it can also be the value of what starts with `on`, as in `onPress={() => app.count++}`".into()),
            Kind::Each(..) => return err(e.line, "`x => value` only works as an argument, as in `list.map(x => x * 2)`. To name a function, write `function double(x: int): int { return x * 2 }`".into()),
            Kind::Match(x, arms) => self.match_type(x, arms, want, e.line)?,
            Kind::Call(n, args) | Kind::Method(n, args) => {
                if let (Kind::Method(..), Kind::Var(v)) = (&e.kind, args.first().map_or(&Kind::Bool(true), |a| &a.kind)) {
                    if let Some(g) = self.enum_named(*v) {
                        return self.case_named(e, g, *n, &args[1..], want);
                    }
                }
                let (n, args) = if let Kind::Method(..) = e.kind { self.spaced(*n, args) } else { (*n, &args[..]) };
                let name = p.names.get(n);
                if let Some(g) = self.var(n, false).and_then(|v| p.as_given(v.1)) {
                    return self.call_given(e, n, &g, args);
                }
                // `Console.line(x)`, where nothing is called `Console`.
                if let (Kind::Method(..), Some(Kind::Var(v))) = (&e.kind, args.first().map(|a| &a.kind)) {
                    let known = self.vars.iter().any(|x| x.0 == *v) || matches!(p.by_name.get(v), Some(Global::Const(_)));
                    let of = p.names.get(*v);
                    if !known && of.starts_with(|c: char| c.is_ascii_uppercase()) {
                        let full = format!("{of}.{name}");
                        return err(e.line, format!("there is no function `{full}`{}", self.instead(&full)));
                    }
                }
                let count = |want: usize| {
                    if want == args.len() {
                        return Ok(());
                    }
                    if matches!(p.by_name.get(&n), Some(Global::Special(Special::Get))) {
                        return err(e.line, "a map's value is `map[key]`, or `map[key] ?? other` if the key can be missing".into());
                    }
                    let s = if want == 1 { "" } else { "s" };
                    err(e.line, format!("`{name}` takes {want} argument{s}, not {}", args.len()))
                };
                let target = if p.array_fill(n, args.len(), want) { Some(&Global::Special(Special::Fill)) } else { p.by_name.get(&n) };
                match target {
                    Some(&Global::Builtin(i)) => {
                        let (_, params, ret, uses, runtime) = BUILTINS[i];
                        count(params.len())?;
                        for (a, &t) in args.iter().zip(params) {
                            self.value(a, t, "this argument")?;
                        }
                        self.uses(name, uses, e.line)?;
                        if LISTS.contains(&runtime) { p.types.list_of(Ty::Text) } else { ret }
                    }
                    Some(Global::Special(Special::Fill)) => {
                        count(1)?;
                        let Ty::Array(a) = want else { return err(e.line, "give `fill` an array type, as in `let scores: int[8] = fill(0)`".into()) };
                        self.value(&args[0], p.types.array(a).item, "the array item")?;
                        want
                    }
                    Some(Global::Special(Special::ToList)) => {
                        count(1)?;
                        let Ty::Array(a) = self.expr(&args[0], Ty::Unit)? else { return err(e.line, "`toList` needs a fixed array".into()) };
                        p.types.list_of(p.types.array(a).item)
                    }
                    Some(&Global::Special(s @ (Special::Has | Special::Get))) => {
                        count(if s == Special::Has { 2 } else { 3 })?;
                        let t = self.expr(&args[0], Ty::Unit)?;
                        let Ty::Map(m) = t else {
                            return err(e.line, format!("`{name}` works on a map, not {}", p.show(t)));
                        };
                        let (key, value) = p.types.map(m);
                        self.value(&args[1], key, "the key")?;
                        if s == Special::Has {
                            return Ok(Ty::Bool);
                        }
                        self.value(&args[2], value, "the value for a missing key")?;
                        value
                    }
                    Some(&Global::Special(s)) if s.each() => {
                        if s != Special::Sum || args.len() != 1 {
                            count(2)?;
                        }
                        self.over_list(s, name, args, want)?
                    }
                    Some(&Global::Special(Special::Reduce)) => {
                        count(3)?;
                        self.reduce(args, want)?
                    }
                    Some(&Global::Special(s @ (Special::Includes | Special::IndexOf | Special::Slice | Special::Reverse | Special::CharCode))) => {
                        let (least, most) = match s {
                            Special::Reverse => (1, 1),
                            Special::Slice => (1, 3),
                            Special::IndexOf => (2, 3),
                            _ => (2, 2),
                        };
                        if args.len() < least || args.len() > most {
                            count(least)?;
                        }
                        let t = self.expr(&args[0], Ty::Unit)?;
                        let item = match t {
                            Ty::List(l) if s != Special::CharCode => p.types.item(l),
                            Ty::Text if s != Special::Reverse => Ty::Text,
                            _ => return err(e.line, format!("{} has no `{name}`", p.show(t))),
                        };
                        let second = if matches!(s, Special::Slice | Special::CharCode) { Ty::Int } else { item };
                        for (a, t) in args[1..].iter().zip([second, Ty::Int]) {
                            self.value(a, t, "this argument")?;
                        }
                        match s {
                            Special::Includes => Ty::Bool,
                            Special::IndexOf | Special::CharCode => Ty::Int,
                            _ => t,
                        }
                    }
                    Some(&Global::Special(s)) if s.rounds() => {
                        count(1)?;
                        self.whole = true;
                        let t = self.expr(&args[0], Ty::Unit)?;
                        if !matches!(t, Ty::Int | Ty::Float) {
                            return err(e.line, format!("`{name}` doesn't work on {}", p.show(t)));
                        }
                        // The other two need the exact number.
                        if t == Ty::Int && matches!(s, Special::Ceil | Special::Round) && matches!(args[0].kind, Kind::Bin(Op::Div, ..)) {
                            self.expr(&args[0], Ty::Unit)?;
                        }
                        Ty::Int
                    }
                    Some(&Global::Special(s)) => {
                        count(if matches!(s, Special::Min | Special::Max) { 2 } else { 1 })?;
                        let t = self.expr(&args[0], Ty::Unit)?;
                        let some = !matches!(t, Ty::Unit | Ty::Never | Ty::Empty);
                        let (ok, ret) = match s {
                            Special::Text => (some, Ty::Text),
                            Special::Print => (some, Ty::Unit),
                            Special::Hash => (some, Ty::Int),
                            Special::Float => (matches!(t, Ty::Int | Ty::Float | Ty::Text), Ty::Float),
                            Special::Int => (matches!(t, Ty::Int | Ty::Float | Ty::Bool) || p.types.plain_enum(t), Ty::Int),
                            Special::Min | Special::Max | Special::Abs => (matches!(t, Ty::Int | Ty::Float), t),
                            Special::Sort => match t {
                                Ty::List(l) => (matches!(p.types.item(l), Ty::Int | Ty::Float | Ty::Text), t),
                                _ => (false, t),
                            },
                            _ => unreachable!(),
                        };
                        if !ok {
                            let hint = if (s, t) == (Special::Int, Ty::Text) { ". Use `parseInt(s)`" } else { "" };
                            return err(e.line, format!("`{name}` doesn't work on {}{hint}", p.show(t)));
                        }
                        if let Some(b) = args.get(1) {
                            // Only once. With many arguments, each is a part of the one before.
                            let tb = self.expr(b, t)?;
                            if (t, tb) == (Ty::Int, Ty::Float) {
                                to_float(&args[0]);
                                return Ok(Ty::Float);
                            }
                            self.becomes(b, tb, t, "the second argument")?;
                        }
                        if matches!(s, Special::Print | Special::Text) {
                            self.shows(t);
                        }
                        if s == Special::Print {
                            self.uses(name, 8, e.line)?;
                        }
                        ret
                    }
                    Some(&Global::Func(i)) => {
                        let sig = &p.signatures[i];
                        let func = &p.funcs[i].1;
                        let least = func.params.iter().take_while(|q| q.default.is_none()).count();
                        if args.len() < least || args.len() > sig.params.len() {
                            count(sig.params.len())?;
                        }
                        for (k, (a, q)) in args.iter().zip(&sig.params).enumerate() {
                            if sig.refs.contains(&k) {
                                self.by_ref(name, &args[..k], &sig.refs, a, q, None)?;
                            } else {
                                self.value(a, q.1, "this argument")?;
                            }
                        }
                        self.uses(name, p.funcs[i].1.uses, e.line)?;
                        sig.ret
                    }
                    Some(&Global::Generic(k)) if matches!(p.generics[k].1, Generic::Func(_)) => {
                        let Generic::Func(f) = p.generics[k].1 else { unreachable!() };
                        let least = f.params.iter().take_while(|q| q.default.is_none()).count();
                        if args.len() < least || args.len() > f.params.len() {
                            count(f.params.len())?;
                        }
                        let all: Vec<_> = args.iter().enumerate().collect();
                        self.call_generic(e, k, &all, args, want)?
                    }
                    _ => return err(e.line, format!("there is no function `{name}`{}", self.instead(name))),
                }
            }
        })
    }
}

/// Turns the value of a block that nobody wants into a statement.
fn discard(b: &mut Block) {
    if let Some(mut e) = b.tail.take() {
        match &mut e.kind {
            Kind::If(_, a, b) => {
                discard(a);
                b.iter_mut().for_each(discard);
            }
            Kind::Block(b) => discard(b),
            Kind::Match(_, arms) => arms.iter_mut().for_each(|a| discard(&mut a.body)),
            _ => {}
        }
        b.stmts.push(Stmt { line: e.line, kind: StmtKind::Expr(*e) });
    }
}
/// How many letters have to be added, taken out or changed to get from one word to another.
fn apart(a: &str, b: &str) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.bytes().enumerate() {
        let mut before = std::mem::replace(&mut row[0], i + 1);
        for (k, y) in b.bytes().enumerate() {
            let change = before + (x != y) as usize;
            before = row[k + 1];
            row[k + 1] = change.min(before + 1).min(row[k] + 1);
        }
    }
    row[b.len()]
}

/// Turns an int into a number where it is used.
fn to_float(e: &Expr) {
    if e.ty.get() == Ty::Int {
        cast(e, Ty::Float);
    }
}
/// Makes `e` give a value of type `to`. If it is a choice, then each branch does that.
fn cast(e: &Expr, to: Ty) {
    if matches!(e.ty.get(), Ty::Never | Ty::Unit) {
        return;
    }
    let from = e.ty.replace(to);
    let block = |b: &Block| b.tail.iter().for_each(|e| cast(e, to));
    match &e.kind {
        Kind::If(_, a, Some(b)) => [a, b].into_iter().for_each(block),
        Kind::Block(b) => block(b),
        Kind::Match(_, arms) => arms.iter().for_each(|a| block(&a.body)),
        _ => e.cast.set(match (to, e.cast.get()) {
            (Ty::Text, Cast::Float) => Cast::NumberText,
            (Ty::Text, _) => Cast::Text(from),
            _ => Cast::Float,
        }),
    }
}
fn block_to_float(b: &Block) {
    if let Some(e) = &b.tail {
        to_float(e);
    }
}

/// Whether a number comes from a division.
fn divides(e: &Expr) -> bool {
    let tail = |b: &Block| b.tail.as_ref().is_some_and(|e| divides(e));
    match &e.kind {
        Kind::Bin(Op::Div, ..) => true,
        Kind::Bin(_, a, b) => divides(a) || divides(b),
        Kind::Neg(x) => divides(x),
        Kind::If(_, a, b) => tail(a) || b.as_ref().is_some_and(tail),
        _ => false,
    }
}
fn literal(e: &Expr) -> bool {
    matches!(e.kind, Kind::Int(_) | Kind::Float(_) | Kind::Bool(_) | Kind::Text(_))
}
fn values(n: usize) -> String {
    format!("{n} value{}", if n == 1 { "" } else { "s" })
}

fn symbol(op: Op) -> &'static str {
    ["`+`", "`-`", "`*`", "`/`", "`%`", "`==`", "`!=`", "`<`", "`<=`", "`>`", "`>=`", "`&&`", "`||`", "`&`", "`|`", "`^`", "`<<`", "`>>`"][op as usize]
}
