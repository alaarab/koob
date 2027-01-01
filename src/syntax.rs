//! Lexer, parser and syntax tree.
use crate::check::Ty;
use crate::ir::{walk, walk_block};
use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

pub mod html;
pub mod sites;
pub mod rewrite;
mod lexer;
#[cfg(live)]
pub(crate) use lexer::{identifier, member_source};
use lexer::{lex, Lexer, Tok};

pub type Sym = u32;

#[derive(Default, Clone)]
pub struct Names {
    /// Only the editor needs source positions and inferred local types.
    pub locate: bool,
    /// A temporary editor check asks for the receiver at one field site.
    #[cfg(live)]
    pub member: Option<(usize, u32, Rc<dyn Fn(&crate::check::Program, Ty)>)>,
    /// Functions in checked files outside the current editor check. Their names
    /// still take part in spelling suggestions.
    pub suggestions: Vec<Sym>,
    map: HashMap<Rc<str>, Sym>,
    /// Strings that are cases of an enum and look like a name with a tag.
    texts: HashMap<Rc<str>, Sym>,
    list: Vec<Rc<str>>,
    /// How many handlers have a name so far.
    handlers: u32,
    /// How many variables the compiler made up outside of the parser.
    made_up: u32,
}

impl Names {
    pub fn intern(&mut self, s: &str) -> Sym {
        if let Some(&i) = self.map.get(s) {
            return i;
        }
        let i = self.list.len() as Sym;
        let s: Rc<str> = s.into();
        self.list.push(s.clone());
        self.map.insert(s, i);
        i
    }
    /// A case of an enum that is written as a string, which can have any characters.
    pub fn text(&mut self, s: &str) -> Sym {
        if !s.contains(Self::TAG) {
            return self.intern(s);
        }
        if let Some(&i) = self.texts.get(s) {
            return i;
        }
        let i = self.list.len() as Sym;
        self.list.push(s.into());
        self.texts.insert(s.into(), i);
        i
    }
    pub fn find_text(&self, s: &str) -> Option<Sym> {
        if s.contains(Self::TAG) { self.texts.get(s).copied() } else { self.find(s) }
    }
    /// A name for one more handler.
    pub fn handler(&mut self) -> Sym {
        self.handlers += 1;
        self.intern(&format!("On{}", self.handlers))
    }
    fn made_up(&mut self) -> Sym {
        self.made_up += 1;
        self.intern(&format!("#in{}", self.made_up))
    }
    /// A new name for a variable that has the same one as another. Errors show the old one.
    fn apart(&mut self, s: Sym) -> Sym {
        self.made_up += 1;
        // Far from the numbers of files, and from those of `own_names`.
        self.tagged(s, 1_000_000_000 + self.made_up as usize)
    }
    pub fn get(&self, s: Sym) -> &str {
        &self.list[s as usize]
    }
    /// What comes between a name and the number of the file that it is in, if several files have
    /// one. No program can write this.
    pub const TAG: char = '\u{1}';
    /// Far from the numbers of files.
    const BUILTIN: usize = 999_999;
    /// The name `s` of file `file`.
    pub fn tagged(&mut self, s: Sym, file: usize) -> Sym {
        self.intern(&format!("{}{}{file}", self.get(s), Self::TAG))
    }
    /// The language's own `slice` and so on, which a program can have one of its own instead of. What
    /// the compiler and the library call is still this one.
    pub fn builtin(&mut self, n: &str) -> Sym {
        let n = self.intern(n);
        self.tagged(n, Self::BUILTIN)
    }
    /// The name as it is written in the program.
    pub fn plain(&self, s: Sym) -> String {
        let name = self.get(s);
        if self.texts.get(name) == Some(&s) { name.into() } else { Self::without_tags(name) }
    }
    pub fn without_tags(s: &str) -> String {
        let mut parts = s.split(Self::TAG);
        let first = parts.next().unwrap().to_string();
        parts.fold(first, |a, p| a + p.trim_start_matches(|c: char| c.is_ascii_digit()))
    }
    /// The same name in code that the compiler writes.
    pub fn written(n: &str) -> String {
        format!("{n}{}{}", Self::TAG, Self::BUILTIN)
    }
    pub fn is_builtin(n: &str) -> bool {
        n.split_once(Self::TAG).is_some_and(|n| n.1.parse() == Ok(Self::BUILTIN))
    }
    pub fn find_builtin(&self, n: &str) -> Option<Sym> {
        self.find(&Self::written(n))
    }
    #[cfg(live)]
    pub(crate) fn spellings(&self) -> impl Iterator<Item = &str> {
        self.list.iter().map(|s| &**s)
    }
    pub fn find(&self, s: &str) -> Option<Sym> {
        self.map.get(s).copied()
    }
}

/// The number of a name that a file uses, but can't see.
pub const HIDDEN: usize = 0;

pub const EFFECTS: [&str; 7] = ["Clock", "Random", "Files", "Console", "Canvas", "Sound", "Engine"];
/// What a function that the program around this one gives uses.
pub const ENGINE: Effects = 1 << 6;

/// A set of effects, one bit for each entry of `EFFECTS`.
pub type Effects = u8;

pub fn effect_names(e: Effects) -> String {
    let v: Vec<_> = (0..EFFECTS.len()).filter(|i| e & (1 << i) != 0).map(|i| EFFECTS[i]).collect();
    v.join(", ")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op { Add, Sub, Mul, Div, Rem, Eq, Ne, Lt, Le, Gt, Ge, And, Or, BitAnd, BitOr, BitXor, Left, Right, AddWrap, SubWrap, MulWrap }

impl Op {
    pub fn compares(self) -> bool {
        matches!(self, Op::Eq | Op::Ne | Op::Lt | Op::Le | Op::Gt | Op::Ge)
    }
    /// Whether this works on the bits of an int.
    pub fn bits(self) -> bool {
        matches!(self, Op::BitAnd | Op::BitOr | Op::BitXor | Op::Left | Op::Right)
    }
    /// Whether this keeps the lowest 64 bits of a result that is too big.
    pub fn wraps(self) -> bool {
        matches!(self, Op::AddWrap | Op::SubWrap | Op::MulWrap)
    }
}

#[derive(Clone)]
pub enum TypeExpr {
    Name(Sym),
    List(Box<TypeExpr>),
    /// `Record<K, V>`.
    Map(Box<TypeExpr>, Box<TypeExpr>),
    /// A type that has parameters of its own, as in `Pair<int, string>`.
    With(Sym, Vec<TypeExpr>),
    /// `(ref x: World, n: int) => string`: whether each parameter is the caller's variable, and what
    /// the function returns, if anything.
    Func(Vec<(bool, TypeExpr)>, Option<Box<TypeExpr>>),
    /// What the checker puts in the place of a type parameter or a function.
    Known(Ty),
}

/// `T` in `function first<T>(list: T[]): T`.
#[derive(Clone)]
pub struct TypeParam {
    /// The editor associates fields in a constraint with this parameter.
    pub site: u32,
    pub name: Sym,
    pub limit: Limit,
}
/// Which types can take the place of a type parameter.
#[derive(Clone)]
pub enum Limit {
    Any,
    /// `T extends { hp: int }`: every type with these fields.
    Fields(Vec<(Sym, TypeExpr)>),
    /// `T extends int | string`: one of these or, if it is a type with fields, one that has them too.
    Types(Vec<TypeExpr>),
}

#[derive(Clone)]
pub struct Expr {
    pub line: u32,
    /// One-based index of a field's token in the editor, zero for generated code.
    pub site: u32,
    pub kind: Kind,
    /// Filled in by the checker: the type, and how the value becomes that.
    pub ty: Cell<Ty>,
    pub cast: Cell<Cast>,
    /// Which one this uses of the functions or enums that the checker made out of one with type
    /// parameters.
    pub made: Cell<u32>,
    /// Which program `written` counts for, if `made` is a place in that. The tree of a file that didn't
    /// change stays from one program to the next.
    pub by: Cell<u32>,
}

/// What happens to a value by itself, because of where it is used.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cast {
    None,
    /// An int where a number is needed.
    Float,
    /// Something next to a string, with its type before conversion.
    Text(Ty),
    /// An int that becomes a number and then text, as in `"" + (c ? 1 : 0.5)`.
    NumberText,
}

impl Expr {
    pub fn new(line: u32, kind: Kind) -> Expr {
        Expr { line, site: 0, kind, ty: Cell::new(Ty::Unit), cast: Cell::new(Cast::None), made: Cell::new(0), by: Cell::new(0) }
    }
}

/// Keep the comparison's operand type when lowering a sort to key lookups.
#[derive(Clone, Copy)]
pub enum SortKey { Number, Descending, Text }

#[derive(Clone)]
pub enum Kind {
    Int(i64),
    Float((f64, f32)),
    Bool(bool),
    Text(Rc<str>),
    Var(Sym),
    Call(Sym, Vec<Expr>),
    /// `x.f(y)`, which is `f(x, y)`, unless `x` is an enum and `f` one of its cases.
    Method(Sym, Vec<Expr>),
    /// `f<int>(x)`: a call that says what the type parameters are.
    With(Box<Expr>, Vec<TypeExpr>),
    Field(Box<Expr>, Sym),
    /// The flag is set for `.at(i)`, where a negative index counts from the end.
    Index(Box<Expr>, Box<Expr>, bool),
    /// What `.at(i)` means for this place now, before a value that can change its length: in a map it is the key itself.
    FromEnd(Box<Expr>, Box<Expr>),
    List(Vec<Expr>),
    /// An empty list with the type of this place, without reading it.
    EmptyLike(Box<Expr>),
    /// `...list` in a list.
    Spread(Box<Expr>),
    /// `{ name: value }`, for a struct or a map. `...x` gives what the names leave out.
    Object(Option<Box<Expr>>, Vec<Entry>),
    Bin(Op, Box<Expr>, Box<Expr>),
    Neg(Box<Expr>),
    SortKey(SortKey, Box<Expr>),
    Not(Box<Expr>),
    If(Box<Expr>, Block, Option<Block>),
    Block(Block),
    Match(Box<Expr>, Vec<Arm>),
    /// `x => value`, which only works as an argument of `map` and the like.
    Each(Vec<Sym>, Box<Expr>),
    /// `<Name a={x} />`, which calls the function with its arguments by name.
    Component(Sym, Vec<(Sym, Expr)>),
    /// What a value becomes in the place that it has in a page.
    Part(Place, Box<Expr>),
    /// `() => { ... }` as something that a page does later.
    Handler(Box<Handler>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place { Child, Attribute, Event, Key }

#[derive(Clone)]
pub struct Handler {
    pub name: Sym,
    pub event: Option<Sym>,
    /// What the body takes from around it, and the name that this has in the body. Some of these
    /// can turn out to be the page's state or something global.
    pub captures: Vec<(Sym, Expr)>,
    pub body: Block,
    pub print: Print,
}

#[derive(Clone)]
pub struct Entry {
    /// `None` for `"text": value` and `[key]: value`, which only maps have.
    pub name: Option<Sym>,
    pub key: Expr,
    pub value: Expr,
}

#[derive(Clone)]
pub struct Arm {
    pub line: u32,
    /// First editor site in this arm, shared by its patterns.
    pub first: u32,
    /// Any of these leads here.
    pub patterns: Vec<Pattern>,
    pub body: Block,
}

#[derive(Clone, PartialEq)]
pub enum Pattern {
    /// `_`, or a name for whatever it is, which starts with a small letter.
    Any(Option<Sym>),
    Int(i64),
    Bool(bool),
    Text(Rc<str>),
    /// A case, and the names for its values, where `_` names nothing. Without the
    /// parentheses, none of them get a name. The last is `Shape` in `Shape.Circle(r)`.
    Case(Sym, Option<Vec<Option<Sym>>>, Option<Sym>),
}

#[derive(Clone)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
}

#[derive(Clone)]
pub struct Stmt {
    pub line: u32,
    pub kind: StmtKind,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Method {
    Push,
    Pop,
    /// Takes an item out of a list.
    Remove,
    /// Takes a key out of a map.
    Delete,
}

#[derive(Clone)]
pub enum StmtKind {
    /// A source binding keeps its site even when lowering introduces more names.
    Let { name: Sym, mutable: bool, ty: Option<TypeExpr>, value: Expr, binding: Option<usize> },
    /// `place = value`, or `place op= value`.
    Assign(Expr, Option<Op>, Expr),
    /// A change to a list in place, such as `place.push(value)`.
    Mutate(Expr, Method, Option<Expr>),
    /// The last part runs after each round, also after `continue`.
    While(Expr, Block, Option<Box<Stmt>>),
    /// `for (const name of list)`.
    For(Sym, Expr, Block),
    Return(Option<Expr>),
    Break,
    Continue,
    Expect(Expr),
    Expr(Expr),
}

/// What hashing needs to know about a definition. Neither part mentions lines, spaces or
/// comments, so reformatting reruns nothing.
#[derive(Clone)]
pub struct Print {
    pub tokens: [u8; 32],
    /// Each name in it, once. Some of them are other definitions.
    pub names: Vec<Sym>,
}

#[derive(Clone)]
pub struct Param {
    pub name: Sym,
    pub ty: TypeExpr,
    /// Whether the function changes it. It has its own copy then.
    pub mutable: bool,
    /// Whether it is the caller's variable that changes: `ref world: World`.
    pub by_ref: bool,
    /// What it is if a call leaves it out.
    pub default: Option<Expr>,
}

#[derive(Clone)]
pub struct Func {
    pub name: Sym,
    pub line: u32,
    pub types: Vec<TypeParam>,
    pub params: Vec<Param>,
    pub ret: Option<TypeExpr>,
    pub uses: Effects,
    pub body: Block,
    /// Whether TypeScript can import it.
    pub export: bool,
    /// Whether a program in Rust can put its own function in place of this one.
    pub declared: bool,
    pub print: Print,
}

impl Func {
    pub fn takes_functions(&self) -> bool {
        self.params.iter().any(|q| matches!(q.ty, TypeExpr::Func(..)))
    }
}

#[derive(Clone)]
pub struct Test {
    pub name: String,
    pub line: u32,
    /// Effects that reach the real world, so the result can't be cached.
    pub uses: Effects,
    /// Effects replaced by a deterministic fake, with its starting value.
    pub fakes: Vec<(u8, i64)>,
    pub body: Block,
    pub print: Print,
}

/// `never("the score goes down", (before: World, world: World) => ...)`: what must not be true
/// after any step of a game. The condition is a function like any other.
#[derive(Clone)]
pub struct Rule {
    pub title: String,
    pub line: u32,
    pub func: Sym,
}
/// How the functions behind rules start. The rest comes from the rule's title.
pub const RULE: &str = "Play\u{1}999999.rule_";
/// What the compiler's own functions around a program are in, as `Play.run`. No program can write it.
pub const MADE: &str = "Play\u{1}999999";
/// The start of a handler's name once it is a function.
pub const HANDLER: &str = "Play\u{1}999999.On";

#[derive(Clone)]
pub struct Struct {
    pub name: Sym,
    pub line: u32,
    pub types: Vec<TypeParam>,
    pub fields: Vec<(Sym, TypeExpr)>,
    pub print: Print,
}

#[derive(Clone)]
pub struct Enum {
    pub name: Sym,
    pub line: u32,
    pub types: Vec<TypeParam>,
    /// Each case, and the types of the values that it holds.
    pub cases: Vec<(Sym, Vec<TypeExpr>)>,
    /// Whether it was written as `"a" | "b"`.
    pub strings: bool,
    pub print: Print,
}

#[derive(Clone)]
pub struct Const {
    pub ty: Option<TypeExpr>,
    pub name: Sym,
    pub line: u32,
    pub value: Expr,
    pub print: Print,
}

/// `import { hurt, Enemy as Foe } from "./enemies"`.
#[derive(Clone)]
pub struct Import {
    pub line: u32,
    /// Each name there, and what it is called here.
    pub names: Vec<(Sym, Sym)>,
    pub from: String,
}

#[derive(Default, Clone)]
pub struct File {
    pub imports: Vec<Import>,
    /// The names that other files can import.
    pub exports: Vec<Sym>,
    /// The names that it sees, if files import from each other. Without that it sees all.
    /// Each comes with what the file calls it.
    pub sees: Option<HashMap<Sym, Sym>>,
    pub funcs: Vec<Func>,
    pub tests: Vec<Test>,
    pub rules: Vec<Rule>,
    pub structs: Vec<Struct>,
    pub enums: Vec<Enum>,
    pub consts: Vec<Const>,
    /// Whether there is any HTML in here.
    pub page: bool,
    /// Whose file this counts as, if the compiler wrote it.
    pub file: Option<usize>,
}

#[derive(Debug)]
pub struct Error {
    pub line: u32,
    pub msg: String,
}

pub type Res<T> = Result<T, Error>;

/// `line` is where the text starts.
fn unescape(s: &str, mut line: u32) -> Res<Rc<str>> {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        line += (c == '\n') as u32;
        out.push(match c {
            '\\' => match it.next() {
                Some('n') => '\n',
                Some('t') => '\t',
                Some('r') => '\r',
                Some(c @ ('"' | '\'' | '`' | '$' | '\\')) => c,
                Some('0') => '\0',
                Some('b') => '\u{8}',
                Some('f') => '\u{c}',
                Some('v') => '\u{b}',
                // `\x41`, `\u0041` and `\u{1f600}`.
                Some(kind @ ('x' | 'u')) => {
                    let rest = it.as_str();
                    let end = rest.find('}').filter(|_| kind == 'u' && rest.starts_with('{'));
                    let (digits, all) = match end {
                        Some(e) => (&rest[1..e], e + 1),
                        None => (rest.get(..if kind == 'x' { 2 } else { 4 }).unwrap_or(""), if kind == 'x' { 2 } else { 4 }),
                    };
                    let code = u32::from_str_radix(digits, 16).ok().and_then(char::from_u32);
                    let Some(c) = code.filter(|_| !digits.starts_with('+')) else {
                        return Err(Error { line, msg: format!("`\\{kind}` needs the number of a character, as in `\\x41`, `\\u0041` or `\\u{{1f600}}`") });
                    };
                    it = rest[all..].chars();
                    c
                }
                c => {
                    let msg = format!("unknown escape `\\{}`. Write `\\\\` for a backslash", c.unwrap_or(' '));
                    return Err(Error { line, msg });
                }
            },
            c => c,
        });
    }
    Ok(out.into())
}

struct Parser<'a, 'n> {
    toks: Vec<(Tok<'a>, u32)>,
    sites: Option<&'n mut sites::Sites>,
    pos: usize,
    names: &'n mut Names,
    depth: u32,
    /// How many expressions are inside of each other in what was read, at most. In `a + b + c`, that
    /// is three, while `depth` stays the same.
    height: u32,
    /// How many names were made up so far.
    hidden: u32,
    /// The variables that `merge` puts sorted lists in.
    merged: Vec<Sym>,
    /// Whether there was any HTML.
    page: bool,
    /// Whether a type can't have `|` after it.
    alone: bool,
    /// The program's own functions with the name of one in `OPERATIONS`, as `pop` or `Stack.pop`, that this file sees.
    own: Operations,
    /// The parameters of the function that this is in, and whether each is a function.
    given: Vec<(Sym, bool)>,
}

/// Words that can't be names. `of` isn't one, because it only means something in the head of a loop,
/// and `type` and `test` aren't, because they only do at the start of a definition. `match` is:
/// up to its `{`, `match (x) { ... }` would look like a call.
const KEYWORDS: [&str; 21] = [
    "function", "interface", "enum", "const", "let", "while", "for", "in", "if", "else", "match", "return",
    "break", "continue", "expect", "uses", "true", "false", "export", "import", "delete",
];

/// What to write instead of the parts of JavaScript that aren't here.
const INSTEAD: [(&str, &str); 21] = [
    ("var", "use `let`"),
    ("switch", "use `match (x) { \"a\" => ..., _ => ... }`"),
    ("class", "use `type Name = { ... }` for the data, and functions for the rest"),
    ("this", "give the function what it needs as a parameter"),
    ("new", "write the value itself, such as `[]` or `{ x: 1 }`"),
    ("null", "use an `enum` with a case for nothing, such as `enum Target { None, At(number, number) }`"),
    ("undefined", "use an `enum` with a case for nothing, such as `enum Target { None, At(number, number) }`"),
    ("async", "every call waits for its result"),
    ("await", "every call waits for its result"),
    ("do", "use `while`"),
    ("try", "check first, as in `if (key in map)`"),
    ("throw", "return an `enum` with a case for each way that it can go wrong"),
    ("typeof", "every type is known before the program runs"),
    ("instanceof", "use `match`"),
    ("void", "leave the return type out"),
    ("any", "say which type it is"),
    ("unknown", "say which type it is"),
    ("fn", "use `function`"),
    ("struct", "use `type Name = { ... }`"),
    ("++", "it gives no value. Write `i++` as a statement of its own, before or after this one"),
    ("--", "it gives no value. Write `i--` as a statement of its own, before or after this one"),
];

/// Names in front of a dot that aren't values.
pub const SPACES: [&str; 8] = ["Math", "console", "Date", "Object", "String", "Number", "Play", "Page"];
/// What is a statement, and has no value.
const CHANGES: [&str; 5] = ["push", "pop", "shift", "splice", "forEach"];
/// Functions of lists that the parser turns into other code, unless a program has its own.
const OPERATIONS: [&str; 10] = ["push", "pop", "shift", "splice", "forEach", "at", "sort", "sortBy", "reverse", "localeCompare"];
/// The same for functions in a space.
const KNOWN: [&str; 6] = ["Math.min", "Math.max", "console.log", "console.error", "Object.keys", "Object.values"];
pub type Operations = BTreeSet<String>;

/// What a file and those around it need to know about each other before they can be read. It comes
/// from the tokens, because a file may only be right once this is known.
#[derive(Default)]
pub struct Shared {
    pub sites: Option<Box<sites::Sites>>,
    /// The functions in it, as `pop` or `Stack.pop`.
    pub functions: Operations,
    pub imports: Vec<Brought>,
}
/// `import { name as new } from "./file"`.
#[derive(Default)]
pub struct Brought {
    pub from: String,
    pub names: Vec<(String, String)>,
}
/// Those of these functions that take the place of one in `OPERATIONS`.
pub fn operations<'a>(functions: impl IntoIterator<Item = &'a String>) -> Operations {
    functions.into_iter().filter(|n| OPERATIONS.contains(&n.rsplit('.').next().unwrap()) || KNOWN.contains(&&***n)).cloned().collect()
}
impl Shared {
    fn new(toks: &[(Tok<'_>, u32)]) -> Shared {
        let mut out = Shared::default();
        let at = |i: usize| toks.get(i).map_or(Tok::End, |t| t.0);
        let mut braces = false;
        for i in 0..toks.len() {
            match (at(i), at(i + 1)) {
                (Tok::Ident("import"), next) => {
                    braces = next == Tok::P("{") || next == Tok::Ident("type") && at(i + 2) == Tok::P("{");
                    if braces {
                        out.imports.push(Brought::default());
                    }
                }
                (Tok::P("}"), next) if braces => {
                    braces = false;
                    if let (Tok::Ident("from"), Tok::Str(from)) = (next, at(i + 2)) {
                        out.imports.last_mut().unwrap().from = unescape(from, 0).map_or(String::new(), |s| s.to_string());
                    }
                }
                (Tok::Ident(n), next) if braces => {
                    // Not the `type` in `type Enemy`, nor what comes after `as`.
                    let first = match at(i - 1) {
                        Tok::P("{" | ",") => n != "type" || !matches!(next, Tok::Ident(n) if n != "as"),
                        Tok::Ident("type") => n != "as" && matches!(at(i - 2), Tok::P("{" | ",")),
                        _ => false,
                    };
                    if first {
                        let new = if let (Tok::Ident("as"), Tok::Ident(new)) = (next, at(i + 2)) { new } else { n };
                        out.imports.last_mut().unwrap().names.push((n.into(), new.into()));
                    }
                }
                (Tok::Ident(word @ ("function" | "const")), Tok::Ident(n)) => {
                    let (name, then) = match (at(i + 2), at(i + 3)) {
                        (Tok::P("."), Tok::Ident(part)) => (format!("{n}.{part}"), i + 4),
                        _ => (n.to_string(), i + 2),
                    };
                    // `const pop = (xs: int[]) => ...`, but not `const pop = (1 + 2)`.
                    if word == "function" || (at(then), at(then + 1)) == (Tok::P("="), Tok::P("(")) && (at(then + 2) == Tok::P(")") || at(then + 3) == Tok::P(":")) {
                        out.functions.insert(name);
                    }
                }
                _ => {}
            }
        }
        out
    }
}
impl Brought {
    /// What this makes of the functions in the file that it is from.
    pub fn operations(&self, functions: &Operations) -> Operations {
        let mut out = Operations::new();
        for (n, new) in &self.names {
            out.extend(functions.contains(n).then(|| new.clone()));
            out.extend(functions.iter().filter_map(|x| x.strip_prefix(&**n)?.strip_prefix('.')).map(|part| format!("{new}.{part}")));
        }
        operations(&out)
    }
}

/// The names of the parameters of functions that the checker makes up.
pub const MADE_UP: [&str; 8] = ["#0", "#1", "#2", "#3", "#4", "#5", "#6", "#7"];

/// `others` is what this file sees of the `Operations` in others.
pub fn parse(src: &str, names: &mut Names, others: &Operations) -> (Shared, Res<File>) {
    let toks = match lex(src) {
        Ok(toks) => toks,
        Err(e) => return (Shared::default(), Err(e)),
    };
    let mut shared = Shared::new(&toks);
    if let Some(t) = toks.iter().find(|t| matches!(t.0, Tok::Ident(n) if n.contains(Names::TAG))) {
        return (shared, Err(Error { line: t.1, msg: format!("unexpected character `{}`", Names::TAG.escape_default()) }));
    }
    shared.sites = names.locate.then(|| Box::new(sites::Sites::new(src, &toks)));
    let file = parse_tokens(toks, names, operations(shared.functions.union(others)), shared.sites.as_deref_mut());
    if let Some(s) = &mut shared.sites { s.finish(); }
    (shared, file)
}
/// The same for what the compiler wrote, which can have names that no program can.
pub fn parse_own(src: &str, names: &mut Names, own: &Operations) -> Res<File> {
    parse_tokens(lex(src)?, names, own.clone(), None)
}
fn parse_tokens(toks: Vec<(Tok<'_>, u32)>, names: &mut Names, own: Operations, sites: Option<&mut sites::Sites>) -> Res<File> {
    for n in MADE_UP.into_iter().chain(["function"]) {
        names.intern(n);
    }
    let mut p = Parser { toks, sites, pos: 0, names, depth: 0, height: 0, hidden: 0, merged: vec![], page: false, alone: true, own, given: vec![] };
    let mut file = File::default();
    loop {
        let line = p.line();
        let start = p.pos;
        p.given.clear();
        p.leave(0);
        if let Some(s) = &mut p.sites { s.owner = start; }
        if p.peek() == Tok::End {
            file.page = p.page;
            return Ok(file);
        }
        if p.word("import") {
            let i = p.import(line, file.imports.len())?;
            file.imports.push(i);
            continue;
        }
        let export = p.word("export");
        if export {
            p.exported()?;
        }
        // This isn't a keyword, so a program can still have a variable with that name.
        let declared = p.after() == Tok::Ident("function") && p.word("declare");
        if p.word("function") {
            let mut name = p.new_name()?;
            p.top(name, p.at("."));
            if p.eat(".") {
                let part = p.member()?;
                let full = format!("{}.{part}", p.names.get(name));
                name = p.names.intern(&full);
                p.top(name, false);
            }
            let mut f = p.func(name, line, false)?;
            f.export = export;
            file.exports.extend(export.then_some(name));
            if declared {
                if !f.types.is_empty() {
                    return Err(Error { line, msg: "a declared function can't have type parameters, because the program around this one has no types to give it".into() });
                }
                f.declared = true;
                f.uses |= ENGINE;
            }
            f.print = p.print(start);
            file.funcs.push(f);
        } else if p.word("test") {
            let mut t = p.test(line)?;
            t.print = p.print(start);
            file.tests.push(t);
        } else if p.at_rule() {
            p.pos += 2;
            let Tok::Str(title) = p.peek() else { return p.fail("expected a few words for what must never be true") };
            let title = unescape(title, line)?.to_string();
            p.pos += 1;
            p.need(",")?;
            let name = format!("{RULE}r{}", &blake3::hash(title.as_bytes()).to_hex()[..12]);
            let name = p.names.intern(&name);
            let boolean = TypeExpr::Name(p.names.intern("boolean"));
            let mut f = p.func_with(name, line, true, Some(boolean))?;
            p.eat(",");
            p.need(")")?;
            p.end()?;
            f.print = p.print(start);
            file.rules.push(Rule { title, line, func: name });
            file.funcs.push(f);
        } else if p.word("interface") {
            let name = p.new_name()?;
            p.top(name, false);
            file.exports.extend(export.then_some(name));
            let types = p.type_params()?;
            p.need("{")?;
            let fields = p.fields(sites::Role::FieldDefinition(name))?;
            file.structs.push(Struct { name, line, types, fields, print: p.print(start) });
        } else if p.word("type") {
            let name = p.new_name()?;
            p.top(name, false);
            file.exports.extend(export.then_some(name));
            let types = p.type_params()?;
            p.need("=")?;
            if p.eat("{") {
                let fields = p.fields(sites::Role::FieldDefinition(name))?;
                p.end()?;
                file.structs.push(Struct { name, line, types, fields, print: p.print(start) });
                continue;
            }
            p.eat("|");
            let mut cases = vec![];
            while let Tok::Str(s) = p.peek() {
                let s = unescape(s, p.line())?;
                p.pos += 1;
                cases.push((p.names.text(&s), vec![]));
                if !p.eat("|") {
                    break;
                }
            }
            if cases.is_empty() {
                return p.fail("a type is `{ field: type }`, or strings such as `\"idle\" | \"busy\"`");
            }
            p.end()?;
            file.enums.push(Enum { name, line, types, strings: true, cases, print: p.print(start) });
        } else if p.word("enum") {
            let name = p.new_name()?;
            p.top(name, false);
            file.exports.extend(export.then_some(name));
            let types = p.type_params()?;
            p.need("{")?;
            let cases = p.list("}", |p| {
                let n = p.new_name()?;
                p.variant(name, n);
                let one = |p: &mut Self_| {
                    // A value can have a name, which only tells the reader what it is.
                    if matches!(p.ahead(1), Tok::P(":")) {
                        p.name()?;
                        p.need(":")?;
                    }
                    p.ty()
                };
                Ok((n, if p.eat("(") { p.list(")", one)? } else { vec![] }))
            })?;
            file.enums.push(Enum { name, line, types, strings: false, cases, print: p.print(start) });
        } else if p.word("const") {
            let mut name = p.new_name()?;
            p.top(name, p.at("."));
            if p.eat(".") {
                let part = p.member()?;
                let full = format!("{}.{part}", p.names.get(name));
                name = p.names.intern(&full);
                p.top(name, false);
            }
            file.exports.extend(export.then_some(name));
            let ty = if p.eat(":") { Some(p.ty()?) } else { None };
            p.need("=")?;
            // `const double = (x: int): int => x * 2` is a function like any other.
            if ty.is_none() && p.at("(") && (p.after() == Tok::P(")") || matches!(p.ahead(2), Tok::P(":"))) {
                let mut f = p.func(name, line, true)?;
                p.end()?;
                f.export = export;
                f.print = p.print(start);
                file.funcs.push(f);
                continue;
            }
            let value = p.expr()?;
            p.end()?;
            file.consts.push(Const { name, line, ty, value, print: p.print(start) });
        } else {
            return p.fail("expected `function`, `test`, `never`, `type`, `enum` or `const`");
        }
    }
}
type Self_<'a, 'n> = Parser<'a, 'n>;

pub const NO_PRINT: Print = Print { tokens: [0; 32], names: vec![] };

/// A value in the place of a block.
/// A call of the function that `f` names, as in `double` or `Math.sqrt`.
pub fn called(f: &Expr, mut args: Vec<Expr>) -> Option<Kind> {
    match &f.kind {
        Kind::Var(n) => Some(Kind::Call(*n, args)),
        Kind::Field(x, n) if matches!(x.kind, Kind::Var(_)) => {
            args.insert(0, Expr::new(f.line, x.kind.clone()));
            Some(Kind::Method(*n, args))
        }
        _ => None,
    }
}
pub fn value_block(e: Expr) -> Block {
    Block { stmts: vec![], tail: Some(Box::new(e)) }
}
/// The variable that a place is a part of.
pub fn root(e: &Expr) -> Option<Sym> {
    match &e.kind {
        Kind::Var(n) => Some(*n),
        Kind::Field(x, _) | Kind::Index(x, _, _) => root(x),
        _ => None,
    }
}

impl Expr {
    /// Calls `f` with each part, and each part's parts.
    pub fn each_mut(&mut self, f: &mut impl FnMut(&mut Expr)) {
        f(self);
        match &mut self.kind {
            Kind::Int(_) | Kind::Float(_) | Kind::Bool(_) | Kind::Text(_) | Kind::Var(_) => {}
            Kind::Call(_, v) | Kind::Method(_, v) | Kind::List(v) => v.iter_mut().for_each(|e| e.each_mut(f)),
            Kind::Component(_, v) => v.iter_mut().for_each(|e| e.1.each_mut(f)),
            Kind::Handler(h) => h.captures.iter_mut().for_each(|c| c.1.each_mut(f)),
            Kind::Object(x, v) => {
                x.iter_mut().for_each(|x| x.each_mut(f));
                for e in v {
                    e.key.each_mut(f);
                    e.value.each_mut(f);
                }
            }
            Kind::Field(e, _) | Kind::Neg(e) | Kind::SortKey(_, e) | Kind::Not(e) | Kind::Spread(e) | Kind::Each(_, e) | Kind::Part(_, e) | Kind::With(e, _) | Kind::EmptyLike(e) => e.each_mut(f),
            Kind::Index(a, b, _) | Kind::FromEnd(a, b) | Kind::Bin(_, a, b) => {
                a.each_mut(f);
                b.each_mut(f);
            }
            Kind::If(c, a, b) => {
                c.each_mut(f);
                a.each_mut(f);
                b.iter_mut().for_each(|b| b.each_mut(f));
            }
            Kind::Block(b) => b.each_mut(f),
            Kind::Match(x, arms) => {
                x.each_mut(f);
                arms.iter_mut().for_each(|a| a.body.each_mut(f));
            }
        }
    }
}
/// What to look for that happens to a variable.
#[derive(Clone, Copy)]
enum Touch<'a> {
    /// It or a part of it changes.
    Any,
    /// Only a part of it does.
    Part,
    /// It goes to a function that changes it.
    Given(&'a Changing, &'a Names),
}
impl Pattern {
    /// Whether it gives something this name.
    fn names(&self, n: Sym) -> bool {
        match self {
            Pattern::Any(name) => *name == Some(n),
            Pattern::Case(_, names, _) => names.iter().flatten().any(|x| *x == Some(n)),
            _ => false,
        }
    }
}
impl Block {
    pub fn each_mut(&mut self, f: &mut impl FnMut(&mut Expr)) {
        self.stmts.iter_mut().for_each(|s| s.each_mut(f));
        self.tail.iter_mut().for_each(|e| e.each_mut(f));
    }
    /// Whether anything in here changes a part of the variable `n`, other than by giving all of
    /// it a new value.
    pub fn changes_part(&self, n: Sym) -> bool {
        self.touches(n, Touch::Part)
    }
    /// Whether anything in here changes the variable `n`, or a part of it.
    pub fn changes(&self, n: Sym) -> bool {
        self.touches(n, Touch::Any)
    }
    fn touches(&self, n: Sym, how: Touch) -> bool {
        for s in &self.stmts {
            if s.touches(n, how) {
                return true;
            }
            // From here on, this name is another variable.
            if matches!(s.kind, StmtKind::Let { name, .. } if name == n) {
                return false;
            }
        }
        self.tail.as_ref().is_some_and(|e| e.touches(n, how))
    }
}
/// What a statement can end: only the loop around it, as `break` does, also a round of it, also the function, or only the function.
#[derive(Clone, Copy, PartialEq)]
enum Ends {
    Loop,
    LoopOrRound,
    Round,
    Function,
}
impl Block {
    /// The first statement that makes the tail unreachable, after checking the statements.
    pub fn first_exit(&self) -> Option<usize> {
        self.stmts.iter().position(|s| match &s.kind {
            StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue => true,
            StmtKind::Expr(e) => e.ty.get() == Ty::Never,
            StmtKind::While(..) => s.forever(),
            _ => false,
        })
    }
    fn ends(&self, what: Ends) -> bool {
        self.stmts.iter().any(|s| s.ends(what)) || self.tail.as_ref().is_some_and(|e| e.ends(what))
    }
}
impl Expr {
    fn ends(&self, what: Ends) -> bool {
        match &self.kind {
            Kind::Int(_) | Kind::Float(_) | Kind::Bool(_) | Kind::Text(_) | Kind::Var(_) | Kind::Handler(_) | Kind::Each(..) => false,
            Kind::Call(_, v) | Kind::Method(_, v) | Kind::List(v) => v.iter().any(|e| e.ends(what)),
            Kind::Component(_, v) => v.iter().any(|e| e.1.ends(what)),
            Kind::Object(x, v) => x.as_ref().is_some_and(|x| x.ends(what)) || v.iter().any(|e| e.key.ends(what) || e.value.ends(what)),
            Kind::Field(e, _) | Kind::Neg(e) | Kind::SortKey(_, e) | Kind::Not(e) | Kind::Spread(e) | Kind::Part(_, e) | Kind::With(e, _) | Kind::EmptyLike(e) => e.ends(what),
            Kind::Index(a, b, _) | Kind::FromEnd(a, b) | Kind::Bin(_, a, b) => a.ends(what) || b.ends(what),
            Kind::If(c, a, b) => c.ends(what) || a.ends(what) || b.as_ref().is_some_and(|b| b.ends(what)),
            Kind::Block(b) => b.ends(what),
            Kind::Match(x, arms) => x.ends(what) || arms.iter().any(|a| a.body.ends(what)),
        }
    }
    /// Whether a `break` or `continue` in here, or also a `return`, can go on elsewhere before this has a value.
    pub fn leaves(&self, returns: bool) -> bool {
        self.ends(if returns { Ends::Round } else { Ends::LoopOrRound })
    }
    /// The same for an expression.
    pub fn changes(&self, n: Sym) -> bool {
        self.touches(n, Touch::Any)
    }
    fn touches(&self, n: Sym, how: Touch) -> bool {
        if let Touch::Given(c, names) = how {
            if c.args(names, &self.kind).is_some_and(|v| v.iter().any(|a| root(a) == Some(n))) {
                return true;
            }
        }
        match &self.kind {
            Kind::Int(_) | Kind::Float(_) | Kind::Bool(_) | Kind::Text(_) | Kind::Var(_) => false,
            Kind::Call(_, v) | Kind::Method(_, v) | Kind::List(v) => v.iter().any(|e| e.touches(n, how)),
            Kind::Component(_, v) => v.iter().any(|e| e.1.touches(n, how)),
            Kind::Handler(h) => h.captures.iter().any(|c| c.1.touches(n, how)),
            Kind::Each(names, _) if names.contains(&n) => false,
            Kind::Object(x, v) => x.as_ref().is_some_and(|x| x.touches(n, how)) || v.iter().any(|e| e.key.touches(n, how) || e.value.touches(n, how)),
            Kind::Field(e, _) | Kind::Neg(e) | Kind::SortKey(_, e) | Kind::Not(e) | Kind::Spread(e) | Kind::Each(_, e) | Kind::Part(_, e) | Kind::With(e, _) | Kind::EmptyLike(e) => e.touches(n, how),
            Kind::Index(a, b, _) | Kind::FromEnd(a, b) | Kind::Bin(_, a, b) => a.touches(n, how) || b.touches(n, how),
            Kind::If(c, a, b) => c.touches(n, how) || a.touches(n, how) || b.as_ref().is_some_and(|b| b.touches(n, how)),
            Kind::Block(b) => b.touches(n, how),
            Kind::Match(x, arms) => x.touches(n, how) || arms.iter().any(|a| !a.patterns.iter().any(|p| p.names(n)) && a.body.touches(n, how)),
        }
    }
}
impl Stmt {
    /// Whether something in here ends what is around it.
    fn ends(&self, what: Ends) -> bool {
        match &self.kind {
            StmtKind::Break => what != Ends::Function,
            StmtKind::Continue => matches!(what, Ends::LoopOrRound | Ends::Round),
            StmtKind::Return(_) if matches!(what, Ends::Round | Ends::Function) => true,
            // Of what is in their bodies, only a `return` ends more than these.
            StmtKind::While(_, b, _) | StmtKind::For(_, _, b) if matches!(what, Ends::Round | Ends::Function) && b.ends(Ends::Function) => true,
            StmtKind::While(c, _, step) => c.ends(what) || step.as_ref().is_some_and(|s| s.ends(what)),
            StmtKind::For(_, list, _) => list.ends(what),
            StmtKind::Let { value: e, .. } | StmtKind::Return(Some(e)) | StmtKind::Expect(e) | StmtKind::Expr(e) => e.ends(what),
            StmtKind::Assign(a, _, b) => a.ends(what) || b.ends(what),
            StmtKind::Mutate(a, _, b) => a.ends(what) || b.as_ref().is_some_and(|b| b.ends(what)),
            StmtKind::Return(None) => false,
        }
    }
    /// Whether this is a loop that only a `return` can end.
    pub fn forever(&self) -> bool {
        matches!(&self.kind, StmtKind::While(Expr { kind: Kind::Bool(true), .. }, b, _) if !b.ends(Ends::Loop))
    }
    fn each_mut(&mut self, f: &mut impl FnMut(&mut Expr)) {
        match &mut self.kind {
            StmtKind::Let { value: e, .. } | StmtKind::Expect(e) | StmtKind::Expr(e) | StmtKind::Return(Some(e)) => e.each_mut(f),
            StmtKind::Assign(a, _, b) => {
                a.each_mut(f);
                b.each_mut(f);
            }
            StmtKind::Mutate(a, _, b) => {
                a.each_mut(f);
                b.iter_mut().for_each(|b| b.each_mut(f));
            }
            StmtKind::While(c, b, step) => {
                c.each_mut(f);
                b.each_mut(f);
                step.iter_mut().for_each(|x| x.each_mut(f));
            }
            StmtKind::For(_, a, b) => {
                a.each_mut(f);
                b.each_mut(f);
            }
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
        }
    }
    fn touches(&self, n: Sym, how: Touch) -> bool {
        match &self.kind {
            StmtKind::Assign(p, _, e) => !matches!(how, Touch::Given(..)) && root(p) == Some(n) && (matches!(how, Touch::Any) || !matches!(p.kind, Kind::Var(_))) || p.touches(n, how) || e.touches(n, how),
            StmtKind::Mutate(p, _, e) => !matches!(how, Touch::Given(..)) && root(p) == Some(n) || p.touches(n, how) || e.as_ref().is_some_and(|e| e.touches(n, how)),
            StmtKind::While(c, b, step) => c.touches(n, how) || b.touches(n, how) || step.as_ref().is_some_and(|s| s.touches(n, how)),
            StmtKind::For(item, list, b) => list.touches(n, how) || *item != n && b.touches(n, how),
            StmtKind::Let { value: e, .. } | StmtKind::Return(Some(e)) | StmtKind::Expect(e) | StmtKind::Expr(e) => e.touches(n, how),
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => false,
        }
    }
}
/// Gives what a block declares names of their own, so that nothing after it can mean them.
fn set_apart(b: &mut Block, names: &mut Names) {
    for k in 0..b.stmts.len() {
        let StmtKind::Let { name, .. } = &mut b.stmts[k].kind else { continue };
        let mut one = One(*name, names.apart(*name));
        *name = one.1;
        b.stmts[k + 1..].iter_mut().for_each(|s| rewrite::Rewrite::stmt(&mut one, s));
        b.tail.iter_mut().for_each(|e| rewrite::Rewrite::expr(&mut one, e));
        b.each_mut(&mut |e| one.keep_calls(e));
    }
}
/// Gives one variable another name.
struct One(Sym, Sym);
impl rewrite::Rewrite for One {
    fn name(&mut self, n: &mut Sym) {
        if *n == self.0 {
            *n = self.1;
        }
    }
    // The function in `x.f()` is no variable.
    fn is_part(&self, _: &Expr, _: Sym) -> bool {
        true
    }
}
impl One {
    /// What is called is a function, and keeps its name.
    fn keep_calls(&self, e: &mut Expr) {
        if let Kind::Call(n, _) | Kind::Component(n, _) = &mut e.kind {
            if *n == self.1 {
                *n = self.0;
            }
        }
    }
}
/// The variables that code names.
fn variables(e: &Expr) -> HashSet<Sym> {
    let mut out = HashSet::new();
    walk(e, &mut |k| if let Kind::Var(n) = k { out.insert(*n); });
    out
}
/// The body of an `x => { ... }`, with the values that it returns as values of the block. What
/// comes after `if (a) return b` becomes its `else`. A `return` in a loop stays.
fn returned(mut b: Block, names: &mut Names) -> Block {
    let leaves = |b: &Block| b.tail.is_none() && matches!(b.stmts.last(), Some(Stmt { kind: StmtKind::Return(Some(_)), .. }));
    let early = b.stmts.iter().position(|s| matches!(&s.kind, StmtKind::Expr(Expr { kind: Kind::If(_, a, _), .. }) if leaves(a)));
    if let Some(k) = early {
        let rest = b.stmts.split_off(k + 1);
        let Some(Stmt { line, kind: StmtKind::Expr(Expr { kind: Kind::If(c, a, other), .. }) }) = b.stmts.pop() else { unreachable!() };
        let mut other = other.unwrap_or(NOTHING);
        if !leaves(&other) {
            if !rest.is_empty() || b.tail.is_some() {
                set_apart(&mut other, names);
                // Its last value isn't the result then, but what it does counts.
                if let Some(e) = other.tail.take() {
                    other.stmts.push(Stmt { line: e.line, kind: StmtKind::Expr(*e) });
                }
            }
            other.stmts.extend(rest);
            other.tail = b.tail.take().or(other.tail);
        }
        b.tail = Some(Box::new(Expr::new(line, Kind::If(c, returned(a, names), Some(returned(other, names))))));
    } else if leaves(&b) {
        let Some(Stmt { kind: StmtKind::Return(Some(e)), .. }) = b.stmts.pop() else { unreachable!() };
        b.tail = Some(Box::new(e));
    }
    b
}
/// Sorts `sortThese` by any comparison. Like the other ways to sort, it keeps the order of equal items.
const MERGE: &str = "function f() {
  let sortFrom = sortThese
  let sortTo = sortFrom
  const sortCount = sortFrom.length
  let sortWidth = 1
  while (sortWidth < sortCount) {
    for (let sortStart = 0; sortStart < sortCount; sortStart += sortWidth * 2) {
      const sortMiddle = Math.min(sortStart + sortWidth, sortCount)
      const sortEnd = Math.min(sortMiddle + sortWidth, sortCount)
      let sortI = sortStart
      let sortJ = sortMiddle
      for (let sortK = sortStart; sortK < sortEnd; sortK++) {
        let sortFirst = sortJ >= sortEnd
        if (sortI < sortMiddle && sortJ < sortEnd) {
          const sortA = sortFrom[sortI]
          const sortB = sortFrom[sortJ]
          // NaN says that they are equal.
          sortFirst = !(sortCompare > 0)
        }
        if (sortFirst) {
          sortTo[sortK] = sortFrom[sortI]
          sortI++
        } else {
          sortTo[sortK] = sortFrom[sortJ]
          sortJ++
        }
      }
    }
    const sortSwap = sortFrom
    sortFrom = sortTo
    sortTo = sortSwap
    sortWidth *= 2
  }
}";
const NOTHING: Block = Block { stmts: vec![], tail: None };
/// Whether the items of this list can change in a loop that calls them `name`.
fn can_change(list: &Expr, name: Sym) -> bool {
    // A list that depends on another variable of this name would lead in a circle.
    let mut again = false;
    list.clone().each_mut(&mut |e| again |= matches!(e.kind, Kind::Var(n) if n == name));
    root(list).is_some() && !again
}
/// `i < 0 ? back : i`
fn from_end(i: Expr, back: Expr) -> Expr {
    let line = i.line;
    let below = Expr::new(line, Kind::Bin(Op::Lt, Box::new(i.clone()), Box::new(Expr::new(line, Kind::Int(0)))));
    Expr::new(line, Kind::If(Box::new(below), value_block(back), Some(value_block(i))))
}
/// Whether code can do more than give a value, as far as the syntax says.
fn acts(e: &Expr) -> bool {
    let mut found = false;
    walk(e, &mut |k| found |= match k {
        Kind::Call(..) | Kind::Method(..) | Kind::Component(..) => true,
        Kind::Block(b) => !b.stmts.is_empty(),
        Kind::If(_, a, b) => !a.stmts.is_empty() || b.as_ref().is_some_and(|b| !b.stmts.is_empty()),
        Kind::Match(_, arms) => arms.iter().any(|a| !a.body.stmts.is_empty()),
        _ => false,
    });
    found
}
/// Whether an index in this place does.
fn acting_place(place: &Expr) -> bool {
    match &place.kind {
        Kind::Field(x, _) => acting_place(x),
        Kind::Index(x, i, _) => acting_place(x) || acts(i),
        _ => false,
    }
}
/// `place = value` and the like. The indices come first, from left to right, and then the value. Where neither can do anything, nobody can
/// tell, and the code stays simple.
fn in_order(line: u32, mut kind: StmtKind, names: &mut Names) -> StmtKind {
    let (StmtKind::Assign(place, _, _) | StmtKind::Mutate(place, _, _)) = &mut kind else { return kind };
    let mut place = std::mem::replace(place, Expr::new(line, Kind::Int(0)));
    let value = match &kind {
        StmtKind::Assign(_, _, v) | StmtKind::Mutate(_, _, Some(v)) => acts(v),
        _ => false,
    };
    let mut stmts = vec![];
    if root(&place).is_some() && (value || acting_place(&place)) {
        pin(&mut place, true, &mut stmts, names);
    }
    if let StmtKind::Assign(p, ..) | StmtKind::Mutate(p, ..) = &mut kind {
        *p = place;
    }
    if stmts.is_empty() {
        return kind;
    }
    stmts.push(Stmt { line, kind });
    StmtKind::Expr(Expr::new(line, Kind::Block(Block { stmts, tail: None })))
}
/// Gives each index in a place that calls something a name, in `out`, so that the place can be named several times. With `all`, also each
/// that isn't a constant, and what counts from the end counts from the start then, because the list can grow.
fn pin(place: &mut Expr, all: bool, out: &mut Vec<Stmt>, names: &mut Names) {
    match &mut place.kind {
        Kind::Field(x, _) => pin(x, all, out, names),
        Kind::Index(x, i, relative) => {
            pin(x, all, out, names);
            let mut calls = all && !matches!(i.kind, Kind::Int(0..) | Kind::Text(_));
            i.each_mut(&mut |e| calls |= !matches!(e.kind, Kind::Int(_) | Kind::Float(_) | Kind::Bool(_) | Kind::Text(_) | Kind::Var(_) | Kind::Field(..) | Kind::Index(..) | Kind::FromEnd(..) | Kind::Bin(..) | Kind::Neg(_) | Kind::Not(_)));
            if calls {
                let line = i.line;
                let mut named = |value| {
                    let name = names.made_up();
                    out.push(Stmt { line, kind: StmtKind::Let { binding: None, name, mutable: false, ty: None, value } });
                    Expr::new(line, Kind::Var(name))
                };
                let mut at = named(std::mem::replace(&mut **i, Expr::new(line, Kind::Int(0))));
                if all && std::mem::take(relative) {
                    let name = names.made_up();
                    let value = Expr::new(line, Kind::FromEnd(x.clone(), Box::new(at.clone())));
                    out.push(Stmt { line, kind: StmtKind::Let { binding: None, name, mutable: false, ty: None, value } });
                    at = Expr::new(line, Kind::Var(name));
                }
                **i = at;
            }
        }
        _ => {}
    }
}
/// A loop whose body changes the item changes the item in the list. So `name` stands for
/// `list[i]` in it.
fn through(name: Sym, mut list: Expr, mut body: Block, names: &mut Names) -> StmtKind {
    let line = list.line;
    let new = |k| Expr::new(line, k);
    let (i, length) = (names.made_up(), names.intern("length"));
    // The body can change what the list's place depends on, such as `k` in `rows[k]`.
    let mut stmts = vec![];
    pin(&mut list, true, &mut stmts, names);
    // Items that the body adds are not gone through, the same as in other loops.
    let whole = root(&list).unwrap_or(name);
    let mut grows = body.changes(whole);
    walk_block(&body, &mut |k| if let Kind::Call(n, v) | Kind::Method(n, v) = k {
        grows |= !names.get(*n).starts_with("Math.") && v.iter().any(|a| root(a) == Some(whole));
    });
    let size = || Box::new(new(Kind::Field(Box::new(list.clone()), length)));
    let end = grows.then(|| names.made_up());
    stmts.extend(end.map(|n| Stmt { line, kind: StmtKind::Let { binding: None, name: n, mutable: false, ty: None, value: *size() } }));
    let item = Kind::Index(Box::new(list.clone()), Box::new(new(Kind::Var(i))), false);
    let mut taken = vec![i];
    list.clone().each_mut(&mut |e| if let Kind::Var(n) = e.kind { taken.push(n) });
    Replace { seen: vec![(name, Some(item))], taken, names: Some(names) }.block(&mut body);
    let before = |end| Kind::Bin(Op::Lt, Box::new(new(Kind::Var(i))), end);
    let mut cond = before(size());
    if let Some(n) = end {
        cond = Kind::Bin(Op::And, Box::new(new(before(Box::new(new(Kind::Var(n)))))), Box::new(new(cond)));
    }
    let step = StmtKind::Assign(new(Kind::Var(i)), Some(Op::Add), new(Kind::Int(1)));
    stmts.push(Stmt { line, kind: StmtKind::Let { binding: None, name: i, mutable: true, ty: None, value: new(Kind::Int(0)) } });
    stmts.push(Stmt { line, kind: StmtKind::While(new(cond), body, Some(Box::new(Stmt { line, kind: step }))) });
    StmtKind::Expr(new(Kind::Block(Block { stmts, tail: None })))
}

/// Which functions have `ref` parameters, and which of them those are.
#[derive(Default, Clone)]
pub struct Changing(HashMap<Sym, Vec<usize>>);

impl Changing {
    pub fn new(files: &[&File]) -> Changing {
        let refs = |f: &Func| (0..f.params.len()).filter(|&k| f.params[k].by_ref).collect::<Vec<_>>();
        let funcs = files.iter().flat_map(|f| &f.funcs);
        // A parameter that is a function has a name of its own, thanks to `own_names`.
        let given = funcs.clone().flat_map(|f| &f.params).filter_map(|q| match &q.ty {
            TypeExpr::Func(v, _) => Some((q.name, (0..v.len()).filter(|&k| v[k].0).collect())),
            _ => None,
        });
        Changing(funcs.map(|f| (f.name, refs(f))).chain(given).filter(|f| !f.1.is_empty()).collect())
    }
    pub fn any(&self) -> bool {
        !self.0.is_empty()
    }
    /// The arguments that a call changes. `None` if it isn't a call, or changes none.
    pub fn args<'e>(&self, names: &Names, e: &'e Kind) -> Option<Vec<&'e Expr>> {
        if self.0.is_empty() {
            return None;
        }
        let (refs, args) = match e {
            Kind::Call(n, args) => (self.0.get(n)?, &args[..]),
            Kind::Method(n, args) => {
                let spaced = match args[0].kind {
                    Kind::Var(v) => names.find(&format!("{}.{}", names.get(v), names.get(*n))).and_then(|f| self.0.get(&f)),
                    _ => None,
                };
                match spaced {
                    Some(refs) => (refs, &args[1..]),
                    None => (self.0.get(n)?, &args[..]),
                }
            }
            _ => return None,
        };
        Some(refs.iter().filter_map(|&k| args.get(k)).collect())
    }
    /// Whether anything in `b` gives the variable `n`, or a part of it, to a function that changes it.
    pub fn passes(&self, names: &Names, b: &Block, n: Sym) -> bool {
        !self.0.is_empty() && b.touches(n, Touch::Given(self, names))
    }
    /// The same for an expression.
    pub fn passes_in(&self, names: &Names, e: &Expr, n: Sym) -> bool {
        !self.0.is_empty() && e.touches(n, Touch::Given(self, names))
    }
    /// The files in which a loop gives its item to such a function, with loops that go through
    /// the list itself. The parser can't know this, because the function can be in another file.
    pub fn loops(&self, files: &[&File], names: &mut Names) -> Vec<Option<File>> {
        let last = |n: &Sym| names.get(*n).rsplit('.').next().and_then(|n| names.find(n));
        let plain = |n: &Sym| names.find(&names.plain(*n));
        let called: Vec<Sym> = self.0.keys().filter_map(last).chain(self.0.keys().filter_map(plain)).collect();
        let calls = |p: &Print| p.names.iter().any(|n| called.contains(n));
        let some: Vec<bool> = files.iter().map(|f| f.funcs.iter().any(|f| calls(&f.print)) || f.tests.iter().any(|t| calls(&t.print))).collect();
        files.iter().zip(some).map(|(f, some)| {
            let mut f = if some { File::clone(f) } else { return None };
            f.funcs.iter_mut().map(|f| &mut f.body).chain(f.tests.iter_mut().map(|t| &mut t.body)).for_each(|b| self.loops_in(b, names));
            Some(f)
        }).collect()
    }
    /// The same for one block.
    pub fn loops_in(&self, b: &mut Block, names: &mut Names) {
        fn each(c: &Changing, b: &mut Block, names: &mut Names, some: &mut bool) {
            for s in &mut b.stmts {
                match &mut s.kind {
                    StmtKind::While(_, b, _) => each(c, b, names, some),
                    StmtKind::For(name, list, b) => {
                        each(c, b, names, some);
                        if can_change(list, *name) && c.passes(names, b, *name) {
                            s.kind = through(*name, list.clone(), std::mem::replace(b, NOTHING), names);
                            *some = true;
                        }
                    }
                    _ => {}
                }
            }
        }
        // A loop that changed can be inside of another one, which then changes its item too.
        let mut some = true;
        while std::mem::take(&mut some) {
            each(self, b, names, &mut some);
            b.each_mut(&mut |e| match &mut e.kind {
                Kind::Block(b) => each(self, b, names, &mut some),
                Kind::If(_, a, b) => {
                    each(self, a, names, &mut some);
                    b.iter_mut().for_each(|b| each(self, b, names, &mut some));
                }
                Kind::Match(_, arms) => arms.iter_mut().for_each(|a| each(self, &mut a.body, names, &mut some)),
                _ => {}
            });
        }
    }
}

/// Whether `a` says about `x` what `b` says about `y`.
fn same_but(a: &Expr, x: Sym, b: &Expr, y: Sym) -> bool {
    let all = |v: &[Expr], w: &[Expr]| v.len() == w.len() && v.iter().zip(w).all(|(a, b)| same_but(a, x, b, y));
    match (&a.kind, &b.kind) {
        (Kind::Var(p), Kind::Var(q)) => if *p == x { *q == y } else { p == q && *q != y },
        (Kind::Field(a, f), Kind::Field(b, g)) => f == g && same_but(a, x, b, y),
        (Kind::Index(a, i, u), Kind::Index(b, k, v)) => u == v && same_but(a, x, b, y) && same_but(i, x, k, y),
        (Kind::FromEnd(a, i), Kind::FromEnd(b, k)) => same_but(a, x, b, y) && same_but(i, x, k, y),
        (Kind::Call(f, v), Kind::Call(g, w)) | (Kind::Method(f, v), Kind::Method(g, w)) => f == g && all(v, w),
        (Kind::Bin(o, a, c), Kind::Bin(p, b, d)) => o == p && same_but(a, x, b, y) && same_but(c, x, d, y),
        (Kind::Int(a), Kind::Int(b)) => a == b,
        (Kind::Float(a), Kind::Float(b)) => a == b,
        (Kind::Text(a), Kind::Text(b)) => a == b,
        _ => false,
    }
}

impl<'a> Parser<'a, '_> {
    /// A block whose value nobody wants, so its last expression is a statement like the others.
    fn discard(&mut self, mut b: Block) -> Block {
        if let Some(e) = b.tail.take() {
            let line = e.line;
            b.stmts.push(Stmt { line, kind: self.discard_expr(*e) });
        }
        b
    }
    /// `{ ... }` or a single statement, without a value.
    fn action(&mut self) -> Res<Block> {
        let b = self.body()?;
        Ok(self.discard(b))
    }
    /// Whether the program has its own function that `args[0].f(...)` calls.
    fn is_own(&self, f: Sym, args: &[Expr]) -> bool {
        if self.given.contains(&(f, true)) {
            return true;
        }
        if self.own.is_empty() {
            return false;
        }
        let name = self.names.get(f);
        // A variable can have the name of a space.
        let space = |v: Sym| self.given.iter().all(|g| g.0 != v) && self.own.contains(&format!("{}.{name}", self.names.get(v)));
        self.own.contains(name) || matches!(args[0].kind, Kind::Var(v) if space(v))
    }
    /// The list that `list.sort(...)`, or several of these in a row, are about.
    fn sorted<'e>(&self, e: &'e mut Kind) -> Option<&'e mut Expr> {
        let list = match e {
            Kind::Method(f, args) if matches!(&*self.names.plain(*f), "sort" | "sortBy" | "reverse") && !self.is_own(*f, args) => &mut args[0],
            Kind::Block(b) if matches!(b.tail.as_deref(), Some(Expr { kind: Kind::Var(n), .. }) if self.merged.contains(n)) => {
                let StmtKind::Let { value, .. } = &mut b.stmts[0].kind else { unreachable!() };
                value
            }
            _ => return None,
        };
        if root(list).is_some() { Some(list) } else { self.sorted(&mut list.kind) }
    }
    /// The list that `list.pop()` or `list.shift()` takes an item out of, and whether it's the first.
    fn taking<'e>(&self, e: &'e Kind) -> Option<(&'e Expr, bool)> {
        let Kind::Method(f, args) = e else { return None };
        let first = match self.names.get(*f) {
            "pop" => false,
            "shift" => true,
            _ => return None,
        };
        (args.len() == 1 && root(&args[0]).is_some() && !self.is_own(*f, args)).then_some((&args[0], first))
    }
    /// Turns each `list.pop()` whose item is used into a block that reads it and takes it out.
    fn take_out(&mut self, b: &mut Block) {
        b.each_mut(&mut |e| {
            if self.taking(&e.kind).is_none() {
                return;
            }
            let line = e.line;
            let name = self.made_up();
            let call = std::mem::replace(e, Expr::new(line, Kind::Int(0)));
            let (mut stmts, value, then) = self.taken(call);
            let first = Stmt { line, kind: StmtKind::Let { binding: None, name, mutable: false, ty: None, value } };
            let tail = Some(Box::new(Expr::new(line, Kind::Var(name))));
            stmts.push(first);
            stmts.extend(then);
            e.kind = Kind::Block(Block { stmts, tail });
        });
    }
    fn discard_expr(&mut self, mut e: Expr) -> StmtKind {
        if let Some(list) = self.sorted(&mut e.kind) {
            // The comparison or key can change an index in the place.
            let (mut stmts, place) = self.pinned_for(list.clone(), true);
            *list = place.clone();
            let line = e.line;
            let kind = StmtKind::Assign(place, None, e);
            if stmts.is_empty() {
                return kind;
            }
            stmts.push(Stmt { line, kind });
            return StmtKind::Expr(Expr::new(line, Kind::Block(Block { stmts, tail: None })));
        }
        e.kind = match e.kind {
            Kind::If(c, a, b) => Kind::If(c, self.discard(a), b.map(|b| self.discard(b))),
            Kind::Block(b) if matches!(b.tail.as_deref(), Some(Expr { kind: Kind::Var(n), .. }) if self.merged.contains(n)) => Kind::Block(b),
            Kind::Block(b) => Kind::Block(self.discard(b)),
            Kind::Match(x, arms) => Kind::Match(x, arms.into_iter().map(|a| Arm { body: self.discard(a.body), ..a }).collect()),
            Kind::Method(f, args) => {
                let kind = Kind::Method(f, args);
                if let Some((place, first)) = self.taking(&kind) {
                    let zero = first.then(|| Expr::new(e.line, Kind::Int(0)));
                    return StmtKind::Mutate(place.clone(), if first { Method::Remove } else { Method::Pop }, zero);
                }
                kind
            }
            k => k,
        };
        StmtKind::Expr(e)
    }
    fn print(&mut self, start: usize) -> Print {
        let mut bytes = Vec::with_capacity((self.pos - start) * 8);
        let mut names = vec![];
        for k in start..self.pos {
            let t = self.toks[k].0;
            let (tag, text): (u8, &[u8]) = match &t {
                Tok::Ident(s) => {
                    names.extend(self.names.find(s));
                    if let (true, Some(space)) = (k > start + 1 && self.toks[k - 1].0 == Tok::P("."), (start..k.saturating_sub(1)).rev().map(|k| self.toks[k].0).find(|t| *t != Tok::P(")"))) {
                        if let Tok::Ident(space) = space {
                            names.extend(self.names.find(&format!("{space}.{s}")));
                        }
                    }
                    (1, s.as_bytes())
                }
                Tok::Int(n) => (2, &n.to_le_bytes()),
                Tok::Float((n, f)) => (3, &((n.to_bits() as u128) << 32 | f.to_bits() as u128).to_le_bytes()),
                Tok::Str(s) => (4, s.as_bytes()),
                Tok::Tick => (7, &[]),
                Tok::Piece(s) => (13, s.as_bytes()),
                Tok::Tock => (14, &[]),
                Tok::Open(s) => {
                    names.extend(self.names.find(s));
                    (9, s.as_bytes())
                }
                Tok::Attr(s) => (10, s.as_bytes()),
                Tok::Words(s) => (11, s.as_bytes()),
                Tok::Close(_) => (12, &[]),
                Tok::P(";") => continue,
                Tok::P(s) => (5, s.as_bytes()),
                Tok::End => (6, &[]),
            };
            // Whether a statement ends in front of these depends on the line break.
            if k > start && matches!(t, Tok::P("(" | "[" | "+" | "-")) && (self.toks[k - 1].0 == Tok::P(";") || self.toks[k - 1].1 != self.toks[k].1) {
                bytes.push(8);
            }
            // `return` and `f()` on the next line are two statements.
            let before = if k > start && self.toks[k - 1].0 == Tok::P(";") { k - 1 } else { k };
            if before > start && self.toks[before - 1].0 == Tok::Ident("return") && t != Tok::P("}") && (before < k || self.toks[k - 1].1 != self.toks[k].1) {
                bytes.push(15);
            }
            bytes.push(tag);
            bytes.extend((text.len() as u32).to_le_bytes());
            bytes.extend(text);
        }
        names.sort();
        names.dedup();
        // The order must not depend on when a name was first seen.
        names.sort_by(|&a, &b| self.names.get(a).cmp(self.names.get(b)));
        Print { tokens: *blake3::hash(&bytes).as_bytes(), names }
    }
    fn peek(&self) -> Tok<'a> {
        self.toks[self.pos].0
    }
    fn after(&self) -> Tok<'a> {
        self.ahead(1)
    }
    fn ahead(&self, n: usize) -> Tok<'a> {
        self.toks.get(self.pos + n).map_or(Tok::End, |t| t.0)
    }
    fn line(&self) -> u32 {
        self.toks[self.pos].1
    }
    /// Whether a line break comes before the next token.
    fn new_line(&self) -> bool {
        self.pos > 0 && self.toks[self.pos - 1].1 != self.line()
    }
    fn fail<T>(&self, msg: &str) -> Res<T> {
        let found = match self.peek() {
            Tok::Ident(s) | Tok::P(s) => {
                if let Some((_, how)) = INSTEAD.iter().find(|i| i.0 == s) {
                    return Err(Error { line: self.line(), msg: format!("there is no `{s}` here: {how}") });
                }
                format!("`{s}`")
            }
            Tok::Int(n) => format!("`{n}`"),
            Tok::Float((n, _)) => format!("`{n}`"),
            Tok::Str(s) => format!("\"{s}\""),
            Tok::Tick => "a text in backticks".into(),
            Tok::Piece(s) => format!("`{s}`"),
            Tok::Tock => "the end of a text in backticks".into(),
            Tok::Open(s) => format!("`<{s}>`"),
            Tok::Attr(s) => format!("`{s}`"),
            Tok::Words(s) => format!("`{}`", s.trim()),
            Tok::Close(_) => "a closing tag".into(),
            Tok::End => "the end of the file".into(),
        };
        Err(Error { line: self.line(), msg: format!("{msg}, found {found}") })
    }
    fn at(&self, p: &str) -> bool {
        matches!(self.peek(), Tok::P(q) if q == p)
    }
    fn eat(&mut self, p: &str) -> bool {
        let hit = self.at(p);
        self.pos += hit as usize;
        hit
    }
    fn at_word(&self, w: &str) -> bool {
        matches!(self.peek(), Tok::Ident(q) if q == w)
    }
    fn word(&mut self, w: &str) -> bool {
        let hit = self.at_word(w);
        self.pos += hit as usize;
        hit
    }
    fn need(&mut self, p: &str) -> Res<()> {
        if self.eat(p) { Ok(()) } else { self.fail(&format!("expected `{p}`")) }
    }
    /// The end of a statement: a line break, `;`, or the end of the block.
    fn end(&mut self) -> Res<()> {
        if self.eat(";") || self.at("}") || self.at(")") || self.new_line() || self.peek() == Tok::End {
            return Ok(());
        }
        self.fail("expected a line break or `;`")
    }
    fn name(&mut self) -> Res<Sym> {
        match self.peek() {
            Tok::Ident(s) if !KEYWORDS.contains(&s) && !INSTEAD.iter().any(|i| i.0 == s) => {
                self.pos += 1;
                Ok(self.names.intern(s))
            }
            _ => self.fail("expected a name"),
        }
    }
    /// The name of something new.
    fn new_name(&mut self) -> Res<Sym> {
        match self.peek() {
            Tok::Ident(s) if KEYWORDS.contains(&s) || INSTEAD.iter().any(|i| i.0 == s) => {
                Err(Error { line: self.line(), msg: format!("`{s}` is a reserved word, so this needs another name, such as `{s}_`") })
            }
            _ => self.name(),
        }
    }
    /// A name after a dot, where every word is fine.
    fn member(&mut self) -> Res<&'a str> {
        let Tok::Ident(s) = self.peek() else { return self.fail("expected a name") };
        self.pos += 1;
        Ok(s)
    }
    /// `place.splice(i, 1)`, which needs no new list. Otherwise it is the same as `splice`.
    fn remove(&mut self, place: Expr, i: Expr) -> Expr {
        let line = place.line;
        let new = |k| Expr::new(line, k);
        let (mut stmts, place) = self.pinned_for(place, acts(&i));
        let length = new(Kind::Field(Box::new(place.clone()), self.names.intern("length")));
        let (from, at) = (self.made_up(), self.made_up());
        let max = self.names.builtin("Math.max");
        let back = new(Kind::Bin(Op::Add, Box::new(new(Kind::Var(from))), Box::new(length.clone())));
        let back = new(Kind::Call(max, vec![back, new(Kind::Int(0))]));
        let first = from_end(new(Kind::Var(from)), back);
        stmts.push(Stmt { line, kind: StmtKind::Let { binding: None, name: from, mutable: false, ty: None, value: i } });
        stmts.push(Stmt { line, kind: StmtKind::Let { binding: None, name: at, mutable: false, ty: None, value: first } });
        let there = new(Kind::Bin(Op::Lt, Box::new(new(Kind::Var(at))), Box::new(length)));
        let out = Stmt { line, kind: StmtKind::Mutate(place, Method::Remove, Some(new(Kind::Var(at)))) };
        stmts.push(Stmt { line, kind: StmtKind::Expr(new(Kind::If(Box::new(there), Block { stmts: vec![out], tail: None }, None))) });
        new(Kind::Block(Block { stmts, tail: None }))
    }
    /// `place.splice(i, count, ...items)`, which is
    /// `place = [...place.slice(0, i), ...items, ...place.slice(i).slice(count)]`.
    fn splice(&mut self, place: Expr, i: Expr, count: Option<Expr>, items: Vec<Expr>) -> Expr {
        let line = place.line;
        let new = |k| Expr::new(line, k);
        let act = items.iter().any(acts) || count.as_ref().is_some_and(acts);
        let (mut stmts, place) = self.pinned_for(place, act || acts(&i));
        let (from, slice, max) = (self.made_up(), self.names.builtin("slice"), self.names.builtin("Math.max"));
        let at = || new(Kind::Var(from));
        stmts.push(Stmt { line, kind: StmtKind::Let { binding: None, name: from, mutable: false, ty: None, value: i } });
        let (mut count, mut items) = (count, items);
        if act {
            // These come before the list is read. They get their types from a list of the same type.
            if let Some(count) = &mut count {
                let name = self.made_up();
                let value = std::mem::replace(count, new(Kind::Var(name)));
                stmts.push(Stmt { line, kind: StmtKind::Let { binding: None, name, mutable: false, ty: None, value } });
            }
            let name = self.made_up();
            let value = new(Kind::EmptyLike(Box::new(place.clone())));
            stmts.push(Stmt { line, kind: StmtKind::Let { binding: None, name, mutable: true, ty: None, value } });
            let list = new(Kind::List(std::mem::take(&mut items)));
            stmts.push(Stmt { line, kind: StmtKind::Assign(new(Kind::Var(name)), None, list) });
            items.push(new(Kind::Spread(Box::new(new(Kind::Var(name))))));
        }
        let mut all = vec![new(Kind::Spread(Box::new(new(Kind::Method(slice, vec![place.clone(), new(Kind::Int(0)), at()])))))];
        all.extend(items);
        if let Some(count) = count {
            let after = new(Kind::Method(slice, vec![place.clone(), at()]));
            let count = new(Kind::Call(max, vec![count, new(Kind::Int(0))]));
            all.push(new(Kind::Spread(Box::new(new(Kind::Method(slice, vec![after, count]))))));
        }
        stmts.push(Stmt { line, kind: StmtKind::Assign(place, None, new(Kind::List(all))) });
        new(Kind::Block(Block { stmts, tail: None }))
    }
    /// A name that no program can write.
    fn made_up(&mut self) -> Sym {
        self.hidden += 1;
        self.names.intern(&format!("#{}", self.hidden))
    }
    /// Items with commas between them, up to and including `end`.
    fn list<T>(&mut self, end: &str, mut item: impl FnMut(&mut Self) -> Res<T>) -> Res<Vec<T>> {
        let mut v = vec![];
        while !self.eat(end) {
            v.push(item(self)?);
            if !self.eat(",") {
                self.need(end)?;
                break;
            }
        }
        Ok(v)
    }
    /// The fields of a type, with commas, semicolons or line breaks between them.
    fn fields(&mut self, role: sites::Role) -> Res<Vec<(Sym, TypeExpr)>> {
        let mut v = vec![];
        while !self.eat("}") {
            let pos = self.pos;
            let s = self.member()?;
            let n = self.names.intern(s);
            self.need(":")?;
            let ty = self.ty()?;
            self.field_definition(role, n, &ty, pos);
            v.push((n, ty));
            if !self.eat(",") {
                self.end()?;
            }
        }
        Ok(v)
    }
    fn deeper(&mut self) -> Res<()> {
        self.depth += 1;
        if self.depth > 200 { self.fail("this is nested too deeply") } else { Ok(()) }
    }
    /// One more expression around those that were just read. The rest of the compiler calls itself
    /// for each one that is inside of another, and must not run out of stack.
    fn higher(&mut self) -> Res<()> {
        self.height += 1;
        if self.height > 1000 {
            return Err(Error { line: self.line(), msg: "this expression is too long. Split it into several variables".into() });
        }
        Ok(())
    }
    /// Reads something that isn't around what was read before, but next to it.
    fn beside<T>(&mut self, read: impl FnOnce(&mut Self) -> Res<T>) -> Res<T> {
        let before = std::mem::take(&mut self.height);
        let v = read(self)?;
        self.height = self.height.max(before);
        Ok(v)
    }
    fn ty(&mut self) -> Res<TypeExpr> {
        self.beside(Self::one_type)
    }
    fn one_type(&mut self) -> Res<TypeExpr> {
        self.deeper()?;
        let list = |t| TypeExpr::List(Box::new(t));
        let mut t = if self.at("(") && matches!((self.after(), self.ahead(2)), (Tok::P(")"), _) | (Tok::Ident("ref"), Tok::Ident(_)) | (Tok::Ident(_), Tok::P(":"))) {
            let t = self.func_type()?;
            self.depth -= 1;
            return Ok(t);
        } else if self.eat("(") {
            let t = self.ty()?;
            self.need(")")?;
            if self.at("=>") || self.at(",") {
                return self.fail("a function's type has a name for each parameter, as in `(x: int) => string`");
            }
            t
        } else if matches!((self.peek(), self.after()), (Tok::Ident("Record"), Tok::P("<"))) {
            self.pos += 2;
            let k = self.ty()?;
            self.need(",")?;
            let v = self.ty()?;
            self.need(">")?;
            TypeExpr::Map(Box::new(k), Box::new(v))
        } else if matches!((self.peek(), self.after()), (Tok::Ident("Array"), Tok::P("<"))) {
            self.pos += 2;
            let t = self.ty()?;
            self.need(">")?;
            list(t)
        } else {
            let n = self.name()?;
            self.used(n, true, false);
            if self.eat("<") { TypeExpr::With(n, self.list(">", Self::ty)?) } else { TypeExpr::Name(n) }
        };
        while self.at("[") && !self.new_line() {
            self.higher()?;
            self.pos += 1;
            self.need("]")?;
            t = list(t);
        }
        if self.at("?") && self.alone {
            return self.fail("there are no optional types. Use an enum, as in `enum Amount { None, Some(int) }`");
        }
        if self.at("|") && self.alone {
            return self.fail("a value has one type. For one of several, use an enum, such as `enum Found { None, At(int) }`. Expected the end of the type");
        }
        self.depth -= 1;
        Ok(t)
    }
    /// What comes after `import`.
    fn import(&mut self, line: u32, index: usize) -> Res<Import> {
        let wrong = |msg: &str| Err(Error { line, msg: msg.into() });
        self.word("type");
        if self.at("*") {
            return wrong("say which names you want, as in `import { hurt, Enemy } from \"./enemies\"`");
        }
        if !self.eat("{") {
            return wrong("an import has braces, as in `import { hurt, Enemy } from \"./enemies\"`");
        }
        let names = self.list("}", |p| {
            if matches!(p.after(), Tok::Ident(n) if n != "as") {
                p.word("type");
            }
            let n = p.name()?;
            p.imported(n, index);
            let local = if p.word("as") {
                let alias = p.name()?;
                p.used(alias, false, false);
                alias
            } else { n };
            Ok((n, local))
        })?;
        if !self.word("from") {
            return self.fail("expected `from` and a file, as in `from \"./enemies\"`");
        }
        let Tok::Str(from) = self.peek() else { return self.fail("expected a file, as in `from \"./enemies\"`") };
        self.pos += 1;
        let from = unescape(from, line)?.to_string();
        if !from.starts_with("./") && !from.starts_with("../") {
            return Err(Error { line, msg: format!("`{from}` has to start with `./` or `../`, because an import is always from a file. There are no packages") });
        }
        if from.ends_with(".ts") || from.ends_with(".js") {
            return Err(Error { line, msg: format!("an import is from a .{} file. Leave out the end, as in `from \"./enemies\"`", crate::NAME) });
        }
        self.end()?;
        Ok(Import { line, names, from })
    }
    /// Makes sure that a definition comes after `export`.
    fn exported(&mut self) -> Res<()> {
        match self.peek() {
            Tok::Ident("default") => self.fail("leave out `default`, and import it by its name. Expected a definition"),
            Tok::P("{" | "*") => self.fail("write `export` in front of each definition, as in `export function hurt() { ... }`. Expected one"),
            Tok::Ident("test" | "never") => self.fail("a test isn't something to import. Expected a function, a type or a constant"),
            _ => Ok(()),
        }
    }
    /// `(x: int, ref w: World) => string`
    fn func_type(&mut self) -> Res<TypeExpr> {
        self.need("(")?;
        let params = self.list(")", |p| {
            let by_ref = p.peek() == Tok::Ident("ref") && matches!(p.after(), Tok::Ident(_)) && p.word("ref");
            p.name()?;
            p.need(":")?;
            Ok((by_ref, p.ty()?))
        })?;
        if params.len() > MADE_UP.len() {
            return self.fail("a function that is given to another one can have at most 8 parameters. Expected fewer");
        }
        self.need("=>")?;
        let ret = if self.word("void") { None } else { Some(Box::new(self.ty()?)) };
        Ok(TypeExpr::Func(params, ret))
    }
    /// `<T, K extends int | string>` after a name, if there is one.
    fn type_params(&mut self) -> Res<Vec<TypeParam>> {
        if !self.eat("<") {
            return Ok(vec![]);
        }
        let line = self.line();
        let all = self.list(">", |p| {
            let name = p.name()?;
            let site = p.local(name, true) as u32;
            let limit = if !p.word("extends") {
                Limit::Any
            } else if p.eat("{") {
                Limit::Fields(p.fields(sites::Role::Constraint(site as usize))?)
            } else {
                p.eat("|");
                let mut all = vec![p.limit_type()?];
                while p.eat("|") {
                    all.push(p.limit_type()?);
                }
                Limit::Types(all)
            };
            if p.at("=") {
                return p.fail("a type parameter has no default. Expected `,` or `>`");
            }
            Ok(TypeParam { name, limit, site })
        })?;
        if all.is_empty() {
            return Err(Error { line, msg: "expected the name of a type parameter, as in `first<T>`".into() });
        }
        if let Some(k) = (1..all.len()).find(|&k| all[..k].iter().any(|t| t.name == all[k].name)) {
            return Err(Error { line, msg: format!("there are two type parameters `{}`", self.names.get(all[k].name)) });
        }
        Ok(all)
    }
    /// One of the types in `T extends int | string`.
    fn limit_type(&mut self) -> Res<TypeExpr> {
        self.alone = false;
        let t = self.ty();
        self.alone = true;
        t
    }
    /// `<int>` between a function's name and its arguments. `None` if the `<` compares two values.
    fn type_args(&mut self) -> Option<Vec<TypeExpr>> {
        if !self.at("<") || !matches!(self.after(), Tok::Ident(_) | Tok::P("(")) || self.new_line() {
            return None;
        }
        let count = self.count();
        let (pos, depth, height) = (self.pos, self.depth, self.height);
        self.pos += 1;
        if let Ok(all) = self.list(">", Self::ty) {
            if self.at("(") && !self.new_line() {
                return Some(all);
            }
        }
        self.rewind(count);
        (self.pos, self.depth, self.height) = (pos, depth, height);
        None
    }
    fn effect(&mut self) -> Res<u8> {
        for (i, e) in EFFECTS.iter().enumerate() {
            if self.word(e) {
                return Ok(i as u8);
            }
        }
        self.fail(&format!("expected an effect ({})", EFFECTS.join(", ")))
    }
    fn uses(&mut self) -> Res<Effects> {
        let mut e = 0;
        if self.word("uses") {
            loop {
                e |= 1 << self.effect()?;
                if !self.eat(",") {
                    break;
                }
            }
        }
        Ok(e)
    }
    /// What comes after a function's name. If `arrow` is set, there is `=>` in front of the body,
    /// which can also be just a value.
    fn func(&mut self, name: Sym, line: u32, arrow: bool) -> Res<Func> {
        self.func_with(name, line, arrow, None)
    }
    fn at_rule(&self) -> bool {
        (self.peek(), self.after()) == (Tok::Ident("never"), Tok::P("("))
    }
    /// The same, with what it returns if it doesn't say.
    fn func_with(&mut self, name: Sym, line: u32, arrow: bool, ret: Option<TypeExpr>) -> Res<Func> {
        let types = self.type_params()?;
        self.need("(")?;
        let mut params = self.list(")", |p| {
            let by_ref = p.peek() == Tok::Ident("ref") && matches!(p.after(), Tok::Ident(_)) && p.word("ref");
            let name = p.new_name()?;
            let id = p.local(name, false);
            if !p.eat(":") {
                let n = p.names.get(name);
                return p.fail(&format!("say which type `{n}` is, as in `{n}: int`"));
            }
            let ty = p.ty()?;
            if let Some(s) = &mut p.sites { s.annotations.insert(id, ty.clone()); }
            let default = if p.eat("=") { Some(p.expr()?) } else { None };
            if by_ref && default.is_some() {
                return Err(Error { line: p.line(), msg: "a `ref` parameter is the caller's variable, so it can't have a default".into() });
            }
            Ok(Param { name, ty, mutable: false, by_ref, default })
        })?;
        if self.at("-") && self.after() == Tok::P(">") {
            return self.fail("the type that a function returns comes after `:`, as in `function f(x: int): int`. Expected `:`");
        }
        let ret = if self.eat(":") {
            if self.word("void") { None } else { Some(self.ty()?) }
        } else {
            ret
        };
        let uses = self.uses()?;
        self.signature(name);
        if arrow {
            self.need("=>")?;
        }
        self.given = params.iter().map(|q| (q.name, matches!(q.ty, TypeExpr::Func(..)))).collect();
        let mut body = if arrow && !self.at("{") {
            let e = self.expr()?;
            if ret.is_none() {
                return Err(Error { line, msg: "say what this returns, as in `(x: int): int => x * 2`".into() });
            }
            value_block(e)
        } else {
            self.block()?
        };
        if ret.is_none() {
            body = self.discard(body);
        }
        self.take_out(&mut body);
        self.given.clear();
        for p in &mut params {
            p.mutable = p.by_ref || body.changes(p.name);
        }
        Ok(Func { name, line, types, params, ret, uses, body, export: false, declared: false, print: NO_PRINT })
    }
    /// `test("name", { Clock: 5 }, () => { ... })`, where the middle part can be left out.
    fn test(&mut self, line: u32) -> Res<Test> {
        if matches!(self.peek(), Tok::Str(_)) {
            return Err(Error { line, msg: r#"write a test as `test("name", () => { expect(true) })`"#.into() });
        }
        self.need("(")?;
        let Tok::Str(name) = self.peek() else { return self.fail("expected the test's name") };
        self.pos += 1;
        self.need(",")?;
        let mut fakes: Vec<(u8, i64)> = vec![];
        let mut uses = 0;
        if self.eat("{") {
            self.list("}", |p| {
                let e = p.effect()?;
                if fakes.iter().any(|f| f.0 == e) || uses & 1 << e != 0 {
                    return p.fail("this effect is already here");
                }
                p.need(":")?;
                match p.peek() {
                    Tok::Int(n) => fakes.push((e, n)),
                    Tok::Ident("fake") => fakes.push((e, 0)),
                    Tok::Ident("real") => uses |= 1 << e,
                    _ => return p.fail("expected `fake`, `real`, or a number for the fake to start with"),
                }
                p.pos += 1;
                Ok(())
            })?;
            self.need(",")?;
        }
        self.need("(")?;
        self.need(")")?;
        self.need("=>")?;
        let mut body = self.action()?;
        self.take_out(&mut body);
        self.eat(",");
        self.need(")")?;
        self.end()?;
        Ok(Test { name: unescape(name, line)?.to_string(), line, uses, fakes, body, print: NO_PRINT })
    }
    /// A condition in parentheses.
    fn condition(&mut self) -> Res<Expr> {
        self.need("(")?;
        let e = self.expr()?;
        if self.at("=") {
            return self.fail("use `==` to compare values. Expected `)` or a comparison");
        }
        self.need(")")?;
        Ok(e)
    }
    /// `{ ... }`, or a single statement.
    fn body(&mut self) -> Res<Block> {
        if self.at("{") {
            return self.block();
        }
        self.deeper()?;
        let mut b = Block { stmts: vec![], tail: None };
        let outside = self.enter();
        self.stmt(&mut b)?;
        self.leave(outside);
        self.depth -= 1;
        Ok(b)
    }
    fn block(&mut self) -> Res<Block> {
        let outside = self.enter();
        self.need("{")?;
        self.deeper()?;
        let mut b = Block { stmts: vec![], tail: None };
        while !self.eat("}") {
            if self.eat(";") {
                continue;
            }
            // An expression is only the block's value if nothing comes after it.
            b = self.discard(b);
            if matches!(b.stmts.last(), Some(Stmt { kind: StmtKind::Return(Some(_)), .. })) && self.at("-") {
                return Err(Error { line: self.line(), msg: "this is a line of its own, and nothing after `return` runs. For a subtraction, write the `-` at the end of the line before".into() });
            }
            self.stmt(&mut b)?;
        }
        self.leave(outside);
        self.depth -= 1;
        Ok(b)
    }
    fn stmt(&mut self, b: &mut Block) -> Res<()> {
        let line = self.line();
        let kind = if self.at_word("let") || self.at_word("const") {
            let mutable = self.word("let");
            self.pos += !mutable as usize;
            if self.at("{") || self.at("[") {
                return self.take_apart(line, mutable, b);
            }
            if self.at_word("mut") && matches!(self.after(), Tok::Ident(_)) {
                return self.fail("what `let` names can already change, so leave out `mut`. Expected a name");
            }
            let name = self.new_name()?;
            let id = self.binding(name, false);
            if !mutable { self.constant(id); }
            let ty = if self.eat(":") { Some(self.ty()?) } else { None };
            if self.at(";") || self.at("}") || self.peek() == Tok::End {
                return self.fail("give the variable a starting value, as in `let n: int = 0`. Expected `=`");
            }
            self.need("=")?;
            let value = self.expr()?;
            self.end()?;
            self.bind(id, false);
            if !self.own.is_empty() {
                self.given.push((name, false));
            }
            let (before, value, then) = self.taken(value);
            b.stmts.extend(before);
            if matches!(&then, Some(Stmt { kind: StmtKind::Mutate(place, ..), .. }) if variables(place).contains(&name)) {
                // `const xs = xs.pop()` takes the item out of the old one, and `const i = rows[i].pop()` out of the old row.
                let item = self.made_up();
                b.stmts.push(Stmt { line, kind: StmtKind::Let { binding: None, name: item, mutable: false, ty: None, value } });
                b.stmts.extend(then);
                let value = Expr::new(line, Kind::Var(item));
                b.stmts.push(Stmt { line, kind: StmtKind::Let { binding: Some(id), name, mutable, ty, value } });
                return Ok(());
            }
            b.stmts.push(Stmt { line, kind: StmtKind::Let { binding: Some(id), name, mutable, ty, value } });
            b.stmts.extend(then);
            return Ok(());
        } else if self.word("if") {
            let c = self.condition()?;
            let then = self.body()?;
            let other = if self.word("else") { Some(self.body()?) } else { None };
            let has_value = other.as_ref().is_some_and(|o| o.tail.is_some()) && then.tail.is_some();
            let e = Expr::new(line, Kind::If(Box::new(c), then, other));
            if has_value {
                b.tail = Some(Box::new(e));
                return Ok(());
            }
            self.discard_expr(e)
        } else if self.word("while") {
            StmtKind::While(self.condition()?, self.action()?, None)
        } else if self.word("for") {
            let outside = self.enter();
            self.for_loop(line, b)?;
            self.leave(outside);
            return Ok(());
        } else if self.word("return") {
            let v = if self.eat(";") || self.at("}") || self.new_line() { None } else { Some(self.expr()?) };
            if v.is_some() {
                self.end()?;
            }
            StmtKind::Return(v)
        } else if self.word("break") {
            self.end()?;
            StmtKind::Break
        } else if self.word("continue") {
            self.end()?;
            StmtKind::Continue
        } else if self.word("expect") {
            let mut e = self.condition()?;
            if self.eat(".") {
                if !self.word("toBe") && !self.word("toEqual") {
                    return self.fail("expected `toBe` or `toEqual`");
                }
                e = Expr::new(line, Kind::Bin(Op::Eq, Box::new(e), Box::new(self.condition()?)));
            }
            self.end()?;
            StmtKind::Expect(e)
        } else if self.word("delete") {
            let e = self.unary()?;
            self.end()?;
            let Kind::Index(m, k, _) = e.kind else { return Err(Error { line, msg: "`delete` needs something like `map[key]`".into() }) };
            in_order(line, StmtKind::Mutate(*m, Method::Delete, Some(*k)), self.names)
        } else if self.at("{") {
            StmtKind::Expr(Expr::new(line, Kind::Block(self.action()?)))
        } else {
            let (kind, value) = self.simple(line)?;
            self.end()?;
            if value {
                let StmtKind::Expr(e) = kind else { unreachable!() };
                b.tail = Some(Box::new(e));
                return Ok(());
            }
            kind
        };
        b.stmts.push(Stmt { line, kind });
        Ok(())
    }
    /// `const { a, b: c } = value`, or `const [a, b] = list`.
    fn take_apart(&mut self, line: u32, mutable: bool, b: &mut Block) -> Res<()> {
        let list = self.eat("[");
        self.pos += !list as usize;
        let parts = self.list(if list { "]" } else { "}" }, |p| {
            let pos = p.pos;
            let field = p.member()?;
            let field = p.names.intern(field);
            let alias = !list && p.eat(":");
            let name = if alias { p.new_name()? } else { field };
            let id = p.binding(name, !list && !alias);
            let site = if list { 0 } else { p.field(pos, field, !alias) };
            Ok((field, name, id, site))
        })?;
        self.need("=")?;
        let value = self.expr()?;
        self.end()?;
        for &(_, _, id, _) in &parts { self.bind(id, false); }
        // `const [a, b] = [b, a]` needs no list. All values are there before the first name is.
        let value = match value.kind {
            Kind::List(items) if list && items.len() == parts.len() && !items.iter().any(|i| matches!(i.kind, Kind::Spread(_))) => {
                let first = b.stmts.len();
                for value in items {
                    let name = self.made_up();
                    b.stmts.push(Stmt { line, kind: StmtKind::Let { binding: None, name, mutable: false, ty: None, value } });
                }
                for (i, (_, own, id, _)) in parts.into_iter().enumerate() {
                    let StmtKind::Let { name, .. } = b.stmts[first + i].kind else { unreachable!() };
                    let value = Expr::new(line, Kind::Var(name));
                    b.stmts.push(Stmt { line, kind: StmtKind::Let { binding: Some(id), name: own, mutable, ty: None, value } });
                }
                return Ok(());
            }
            kind => Expr { kind, ..value },
        };
        let whole = self.made_up();
        let mut name = |name, mutable, value, binding| b.stmts.push(Stmt { line, kind: StmtKind::Let { binding, name, mutable, ty: None, value } });
        name(whole, false, value, None);
        for (i, (field, own, id, site)) in parts.into_iter().enumerate() {
            let from = Box::new(Expr::new(line, Kind::Var(whole)));
            let part = if list { Kind::Index(from, Box::new(Expr::new(line, Kind::Int(i as i64))), false) } else { Kind::Field(from, field) };
            name(own, mutable, Expr { site, ..Expr::new(line, part) }, Some(id));
        }
        Ok(())
    }
    /// An expression, an assignment, or a change such as `list.push(x)`. Says whether it could
    /// be the value of the block.
    fn simple(&mut self, line: u32) -> Res<(StmtKind, bool)> {
        let e = self.expr()?;
        let assign = [("=", None), ("+=", Some(Op::Add)), ("-=", Some(Op::Sub)), ("*=", Some(Op::Mul)), ("/=", Some(Op::Div)), ("%=", Some(Op::Rem)),
            ("&=", Some(Op::BitAnd)), ("|=", Some(Op::BitOr)), ("^=", Some(Op::BitXor)), ("<<=", Some(Op::Left)),
            ("+%=", Some(Op::AddWrap)), ("-%=", Some(Op::SubWrap)), ("*%=", Some(Op::MulWrap))];
        if let Some(&(_, op)) = assign.iter().find(|a| self.at(a.0)) {
            self.pos += 1;
            let v = self.expr()?;
            return Ok((in_order(line, StmtKind::Assign(e, op, v), self.names), false));
        }
        if self.at(">") && self.after() == Tok::P(">=") {
            self.pos += 2;
            let v = self.expr()?;
            return Ok((in_order(line, StmtKind::Assign(e, Some(Op::Right), v), self.names), false));
        }
        for (p, op) in [("++", Op::Add), ("--", Op::Sub)] {
            if self.at(p) && !self.new_line() {
                self.pos += 1;
                return Ok((StmtKind::Assign(e, Some(op), Expr::new(line, Kind::Int(1))), false));
            }
        }
        let Kind::Method(f, args) = &e.kind else { return Ok((StmtKind::Expr(e), true)) };
        let own = self.is_own(*f, args);
        let f = self.names.get(*f).to_string();
        if own || root(&args[0]).is_none() && f != "forEach" || !CHANGES.contains(&&*f) || self.taking(&e.kind).is_some() {
            return Ok((StmtKind::Expr(e), true));
        }
        let Kind::Method(_, args) = e.kind else { unreachable!() };
        let mut args = args.into_iter();
        let place = args.next().unwrap();
        let (one, two) = (args.next(), args.next());
        let rest: Vec<Expr> = args.collect();
        let more = !rest.is_empty();
        Ok((match (&*f, one, two) {
            ("push", Some(x), None) => in_order(line, StmtKind::Mutate(place, Method::Push, Some(x)), self.names),
            ("splice", Some(i), Some(Expr { kind: Kind::Int(1), .. })) if !more => StmtKind::Expr(self.remove(place, i)),
            ("splice", Some(i), count) => StmtKind::Expr(self.splice(place, i, count, rest)),
            ("forEach", Some(f @ Expr { kind: Kind::Var(_) | Kind::Field(..), .. }), None) => {
                let x = self.made_up();
                let call = Expr::new(line, called(&f, vec![Expr::new(line, Kind::Var(x))]).unwrap_or(Kind::Int(0)));
                return Ok((self.for_each(x, place, Block { stmts: vec![Stmt { line, kind: StmtKind::Expr(call) }], tail: None }), false));
            }
            ("forEach", Some(Expr { kind: Kind::Each(names, body), .. }), None) if names.len() == 1 => {
                let body = match body.kind {
                    Kind::Block(b) => b,
                    _ => value_block(*body),
                };
                let mut body = self.discard(body);
                self.rounds_end(&mut body);
                return Ok((self.for_each(names[0], place, body), false));
            }
            _ => return Err(Error { line, msg: format!("`{f}` is used in another way, such as `{}`", match &*f {
                "push" => "list.push(item)",
                "forEach" => "list.forEach(x => { ... })",
                _ => "list.pop()",
            }) }),
        }, false))
    }
    /// The body of a `forEach` becomes that of a loop, so each `return` that belongs to it goes on with the next round. Inside of another
    /// loop, it ends that one first.
    fn rounds_end(&mut self, body: &mut Block) {
        /// `left` says whether a `return` ended the loops, and is known if this is inside of one. Returns whether there was any.
        fn block(p: &mut Parser, b: &mut Block, left: Option<Sym>) -> bool {
            let mut any = false;
            let mut out = Vec::with_capacity(b.stmts.len());
            for mut s in std::mem::take(&mut b.stmts) {
                let line = s.line;
                let new = |k| Expr::new(line, k);
                let ends = |left: Option<Sym>| if left.is_some() { StmtKind::Break } else { StmtKind::Continue };
                match &mut s.kind {
                    StmtKind::Return(e) => {
                        any = true;
                        if let Some(mut e) = e.take() {
                            expr(p, &mut e, left);
                            let kind = p.discard_expr(e);
                            out.push(Stmt { line, kind });
                        }
                        if let Some(n) = left {
                            out.push(Stmt { line, kind: StmtKind::Assign(new(Kind::Var(n)), None, new(Kind::Bool(true))) });
                        }
                        out.push(Stmt { line, kind: ends(left) });
                    }
                    StmtKind::While(..) | StmtKind::For(..) => {
                        // What leaves a round in the condition or the list belongs to the loop around this one.
                        let (StmtKind::While(head, ..) | StmtKind::For(_, head, _)) = &mut s.kind else { unreachable!() };
                        any |= expr(p, head, left);
                        let (StmtKind::While(_, inner, _) | StmtKind::For(_, _, inner)) = &mut s.kind else { unreachable!() };
                        let n = left.unwrap_or_else(|| p.made_up());
                        let some = block(p, inner, Some(n));
                        any |= some;
                        if some && left.is_none() {
                            out.push(Stmt { line, kind: StmtKind::Let { binding: None, name: n, mutable: true, ty: None, value: new(Kind::Bool(false)) } });
                        }
                        out.push(s);
                        if some {
                            let then = Block { stmts: vec![Stmt { line, kind: ends(left) }], tail: None };
                            out.push(Stmt { line, kind: StmtKind::Expr(new(Kind::If(Box::new(new(Kind::Var(n))), then, None))) });
                        }
                    }
                    StmtKind::Let { value: e, .. } | StmtKind::Expect(e) | StmtKind::Expr(e) => {
                        any |= expr(p, e, left);
                        out.push(s);
                    }
                    StmtKind::Assign(a, _, b) => {
                        any |= expr(p, a, left) | expr(p, b, left);
                        out.push(s);
                    }
                    StmtKind::Mutate(a, _, b) => {
                        any |= expr(p, a, left) | b.as_mut().is_some_and(|b| expr(p, b, left));
                        out.push(s);
                    }
                    StmtKind::Break | StmtKind::Continue => out.push(s),
                }
            }
            b.stmts = out;
            any | b.tail.as_mut().is_some_and(|e| expr(p, e, left))
        }
        fn expr(p: &mut Parser, e: &mut Expr, left: Option<Sym>) -> bool {
            let mut any = false;
            match &mut e.kind {
                // In these, a `return` belongs to them.
                Kind::Int(_) | Kind::Float(_) | Kind::Bool(_) | Kind::Text(_) | Kind::Var(_) | Kind::Handler(_) | Kind::Each(..) => {}
                Kind::Call(_, v) | Kind::Method(_, v) | Kind::List(v) => v.iter_mut().for_each(|e| any |= expr(p, e, left)),
                Kind::Component(_, v) => v.iter_mut().for_each(|e| any |= expr(p, &mut e.1, left)),
                Kind::Object(x, v) => {
                    x.iter_mut().for_each(|x| any |= expr(p, x, left));
                    v.iter_mut().for_each(|e| any |= expr(p, &mut e.key, left) | expr(p, &mut e.value, left));
                }
                Kind::Field(e, _) | Kind::Neg(e) | Kind::SortKey(_, e) | Kind::Not(e) | Kind::Spread(e) | Kind::Part(_, e) | Kind::With(e, _) | Kind::EmptyLike(e) => any |= expr(p, e, left),
                Kind::Index(a, b, _) | Kind::FromEnd(a, b) | Kind::Bin(_, a, b) => any |= expr(p, a, left) | expr(p, b, left),
                Kind::If(c, a, b) => {
                    any |= expr(p, c, left) | block(p, a, left);
                    b.iter_mut().for_each(|b| any |= block(p, b, left));
                }
                Kind::Block(b) => any |= block(p, b, left),
                Kind::Match(x, arms) => {
                    any |= expr(p, x, left);
                    arms.iter_mut().for_each(|a| any |= block(p, &mut a.body, left));
                }
            }
            any
        }
        block(self, body, None);
    }
    /// The same as the function `pin`, for a place that the program names once.
    fn pinned(&mut self, place: Expr) -> (Vec<Stmt>, Expr) {
        self.pinned_for(place, false)
    }
    /// With `all`, what comes next could change any index.
    fn pinned_for(&mut self, mut place: Expr, all: bool) -> (Vec<Stmt>, Expr) {
        let mut before = vec![];
        // What one index calls can change those in front of it.
        let all = all || acting_place(&place);
        pin(&mut place, all, &mut before, self.names);
        (before, place)
    }
    /// `const x = list.pop()` reads the item first, and then takes it out. What comes first here goes in front of both.
    fn taken(&mut self, e: Expr) -> (Vec<Stmt>, Expr, Option<Stmt>) {
        let line = e.line;
        let Some((place, first)) = self.taking(&e.kind) else { return (vec![], e, None) };
        let place = place.clone();
        let (before, place) = self.pinned(place);
        let new = |k| Box::new(Expr::new(line, k));
        let length = self.names.intern("length");
        let at = if first {
            new(Kind::Int(0))
        } else {
            new(Kind::Bin(Op::Sub, new(Kind::Field(Box::new(place.clone()), length)), new(Kind::Int(1))))
        };
        let item = Expr::new(line, Kind::Index(Box::new(place.clone()), at, false));
        let zero = first.then(|| Expr::new(line, Kind::Int(0)));
        let m = if first { Method::Remove } else { Method::Pop };
        (before, item, Some(Stmt { line, kind: StmtKind::Mutate(place, m, zero) }))
    }
    /// A loop from its condition on. Without one it goes on forever.
    fn rounds(&mut self, line: u32) -> Res<Stmt> {
        let cond = if self.at(";") { Expr::new(line, Kind::Bool(true)) } else { self.expr()? };
        self.need(";")?;
        let step = if self.at(")") {
            None
        } else {
            let kind = match self.simple(line)?.0 {
                StmtKind::Expr(e) => self.discard_expr(e),
                kind => kind,
            };
            Some(Box::new(Stmt { line, kind }))
        };
        if step.as_ref().is_some_and(|s| s.ends(Ends::Round)) {
            return Err(Error { line, msg: "`return`, `break` and `continue` don't work between the parentheses of `for`. Put this into the loop".into() });
        }
        self.need(")")?;
        let body = self.action()?;
        Ok(Stmt { line, kind: StmtKind::While(cond, body, step) })
    }
    fn for_loop(&mut self, line: u32, out: &mut Block) -> Res<()> {
        const LIST: &str = "a loop over a list is `for (const x of list)`. Expected that";
        if !self.eat("(") {
            return self.fail(LIST);
        }
        if self.eat(";") {
            let round = self.rounds(line)?;
            out.stmts.push(round);
            return Ok(());
        }
        let mutable = self.word("let");
        if !mutable && !self.word("const") {
            return self.fail(if matches!(self.after(), Tok::Ident("in" | "of")) { LIST } else { "expected `const` or `let`" });
        }
        let name = self.new_name()?;
        let id = self.binding(name, false);
        if self.at_word("in") {
            return self.fail("expected `of`. For the keys of a map, use `for (const key of Object.keys(map))`");
        }
        if self.word("of") {
            let list = self.expr()?;
            self.need(")")?;
            self.bind(id, false);
            let body = self.action()?;
            let kind = self.for_each(name, list, body);
            out.stmts.push(Stmt { line, kind });
            return Ok(());
        }
        let ty = if self.eat(":") { Some(self.ty()?) } else { None };
        self.need("=")?;
        let value = self.expr()?;
        self.need(";")?;
        self.bind(id, false);
        let stmts = vec![Stmt { line, kind: StmtKind::Let { binding: Some(id), name, mutable, ty, value } }, self.rounds(line)?];
        out.stmts.push(Stmt { line, kind: StmtKind::Expr(Expr::new(line, Kind::Block(Block { stmts, tail: None }))) });
        Ok(())
    }
    fn for_each(&mut self, name: Sym, list: Expr, mut body: Block) -> StmtKind {
        if body.changes(name) && can_change(&list, name) {
            return through(name, list, std::mem::replace(&mut body, NOTHING), self.names);
        }
        StmtKind::For(name, list, body)
    }

    // ---- Expressions ----

    fn expr(&mut self) -> Res<Expr> {
        self.beside(Self::choice)
    }
    /// `c ? a : b`, or only `c`.
    fn choice(&mut self) -> Res<Expr> {
        self.deeper()?;
        let c = self.binary(0)?;
        if !self.at("?") {
            self.depth -= 1;
            return Ok(c);
        }
        self.higher()?;
        let line = self.line();
        self.pos += 1;
        let a = self.expr()?;
        self.need(":")?;
        let b = self.expr()?;
        self.depth -= 1;
        Ok(Expr::new(line, Kind::If(Box::new(c), value_block(a), Some(value_block(b)))))
    }
    fn binary(&mut self, min: u8) -> Res<Expr> {
        self.beside(|p| p.binary_from(min))
    }
    fn binary_from(&mut self, min: u8) -> Res<Expr> {
        let mut left = self.unary()?;
        loop {
            let (op, prec) = match self.peek() {
                Tok::P(p) => match p {
                    "??" => (None, 1),
                    "||" => (Some(Op::Or), 1),
                    "&&" => (Some(Op::And), 2),
                    "|" => (Some(Op::BitOr), 3),
                    "^" => (Some(Op::BitXor), 4),
                    "&" => (Some(Op::BitAnd), 5),
                    "==" | "===" => (Some(Op::Eq), 6),
                    "!=" | "!==" => (Some(Op::Ne), 6),
                    "<" => (Some(Op::Lt), 7),
                    "<=" => (Some(Op::Le), 7),
                    // `>>=`.
                    ">" if self.after() == Tok::P(">=") => return Ok(left),
                    ">" if self.after() == Tok::P(">") => (Some(Op::Right), 8),
                    ">" => (Some(Op::Gt), 7),
                    ">=" => (Some(Op::Ge), 7),
                    "<<" => (Some(Op::Left), 8),
                    "+" => (Some(Op::Add), 9),
                    "-" => (Some(Op::Sub), 9),
                    "*" => (Some(Op::Mul), 10),
                    "/" => (Some(Op::Div), 10),
                    "%" => (Some(Op::Rem), 10),
                    "+%" => (Some(Op::AddWrap), 9),
                    "-%" => (Some(Op::SubWrap), 9),
                    "*%" => (Some(Op::MulWrap), 10),
                    "**" => (None, 11),
                    _ => return Ok(left),
                },
                Tok::Ident("in") => (None, 7),
                _ => return Ok(left),
            };
            if prec <= min {
                return Ok(left);
            }
            // `-1` on a line of its own isn't a subtraction from the line before.
            let line = self.line();
            if self.new_line() && self.at("-") && matches!(self.after(), Tok::Int(_) | Tok::Float(_)) {
                return Ok(left);
            }
            let t = self.peek();
            self.pos += 1;
            self.higher()?;
            if op == Some(Op::Right) {
                self.pos += 1;
                if self.at(">") || self.at(">=") {
                    return Err(Error { line, msg: "there is no `>>>`, because an int has 64 bits. For a 32-bit number, write `(x & 0xffffffff) >> n`".into() });
                }
            }
            // `a ** b ** c` starts at the right.
            let right = if t == Tok::P("**") {
                self.deeper()?;
                let right = self.binary(prec - 1)?;
                self.depth -= 1;
                right
            } else {
                self.binary(prec)?
            };
            left = Expr::new(line, match (t, op) {
                (_, Some(op)) => Kind::Bin(op, Box::new(left), Box::new(right)),
                (Tok::P("**"), _) => Kind::Call(self.names.builtin("Math.pow"), vec![left, right]),
                (Tok::Ident(_), _) => {
                    let has = self.names.builtin("has");
                    if matches!(left.kind, Kind::Int(_) | Kind::Text(_)) || !acts(&left) && !acts(&right) {
                        Kind::Call(has, vec![right, left])
                    } else {
                        // The key comes first.
                        let name = self.made_up();
                        let has = Expr::new(line, Kind::Call(has, vec![right, Expr::new(line, Kind::Var(name))]));
                        Kind::Block(Block { stmts: vec![Stmt { line, kind: StmtKind::Let { binding: None, name, mutable: false, ty: None, value: left } }], tail: Some(Box::new(has)) })
                    }
                }
                _ => {
                    let Kind::Index(m, k, _) = left.kind else {
                        return Err(Error { line, msg: "`??` needs something like `map[key]` on its left".into() });
                    };
                    Kind::Call(self.names.builtin("get"), vec![*m, *k, right])
                }
            });
        }
    }
    fn unary(&mut self) -> Res<Expr> {
        self.beside(Self::operand)
    }
    /// A value with what is in front of it and behind it, as in `-a.b[0]`.
    fn operand(&mut self) -> Res<Expr> {
        self.deeper()?;
        let line = self.line();
        let e = if self.at("-") && self.after() == Tok::Int(i64::MIN) {
            // The lexer only gives this one if it's behind a minus.
            self.pos += 2;
            Expr::new(line, Kind::Int(i64::MIN))
        } else if self.eat("-") {
            let e = self.unary()?;
            let kind = match e.kind {
                Kind::Int(n) if n > 0 => Kind::Int(-n),
                Kind::Float((n, f)) => Kind::Float((-n, -f)),
                _ => Kind::Neg(Box::new(e)),
            };
            Expr::new(line, kind)
        } else if self.eat("!") {
            Expr::new(line, Kind::Not(Box::new(self.unary()?)))
        } else if self.eat("~") {
            Expr::new(line, Kind::Bin(Op::BitXor, Box::new(self.unary()?), Box::new(Expr::new(line, Kind::Int(-1)))))
        } else {
            let mut e = self.primary()?;
            loop {
                self.higher()?;
                let line = self.line();
                if self.eat(".") {
                    let pos = self.pos;
                    let f = self.member()?;
                    let types = self.type_args();
                    let call = self.at("(") && !self.new_line();
                    let space = match &e.kind {
                        Kind::Var(n) => SPACES.into_iter().chain([MADE]).find(|s| *s == self.names.get(*n)),
                        _ => None,
                    };
                    let name = self.names.intern(&space.map_or(f.into(), |s| format!("{s}.{f}")));
                    let site = if call && space.is_none() {
                        self.method(pos, name, if let Kind::Var(n) = e.kind { Some(n) } else { None });
                        self.count() as u32
                    } else if space.is_none() {
                        self.field(pos, name, false)
                    } else { 0 };
                    let kind = if !call {
                        if space.is_some() { Kind::Var(name) } else { Kind::Field(Box::new(e), name) }
                    } else {
                        self.pos += 1;
                        let mut args = self.list(")", Self::argument)?;
                        if space.is_some() {
                            self.known_call(name, args, line)?
                        } else {
                            // The function `Combat.hit`, which a file that comes later may have.
                            if let Kind::Var(v) = e.kind {
                                let full = format!("{}.{f}", self.names.get(v));
                                self.names.intern(&full);
                            }
                            args.insert(0, e);
                            Kind::Method(name, args)
                        }
                    };
                    e = Expr { site, ..Expr::new(line, kind) };
                    self.comparator(&mut e)?;
                    self.from_end(&mut e);
                    if let Some(types) = types {
                        e = Expr::new(line, Kind::With(Box::new(e), types));
                    }
                } else if self.at("[") && !self.new_line() {
                    self.pos += 1;
                    let i = self.expr()?;
                    self.need("]")?;
                    e = Expr::new(line, Kind::Index(Box::new(e), Box::new(i), false));
                } else {
                    break;
                }
            }
            e
        };
        self.depth -= 1;
        Ok(e)
    }
    /// `Math.min(a, b, c)`, `console.log(a, b)` and the like, which take any number of values.
    fn known_call(&mut self, name: Sym, mut args: Vec<Expr>, line: u32) -> Res<Kind> {
        let new = |k| Expr::new(line, k);
        match self.names.get(name) {
            n if self.own.contains(n) => Ok(Kind::Call(name, args)),
            "Math.min" | "Math.max" if args.len() > 2 => {
                let first = args.remove(0);
                let rest = self.known_call(name, args, line)?;
                Ok(Kind::Call(name, vec![first, new(rest)]))
            }
            "console.log" | "console.error" if args.len() > 1 => {
                let mut all = args.into_iter();
                let mut e = all.next().unwrap();
                for a in all {
                    let space = new(Kind::Text(" ".into()));
                    e = new(Kind::Bin(Op::Add, Box::new(e), Box::new(space)));
                    e = new(Kind::Bin(Op::Add, Box::new(e), Box::new(a)));
                }
                Ok(Kind::Call(name, vec![e]))
            }
            "Object.keys" | "Object.values" if args.len() == 1 => {
                let f = self.names.get(name)[7..].to_string();
                Ok(Kind::Field(Box::new(args.pop().unwrap()), self.names.intern(&f)))
            }
            _ => Ok(Kind::Call(name, args)),
        }
    }
    /// Turns `list.at(i)` into `list[i]` with a mark, because only the running program knows whether `i` counts from the end.
    fn from_end(&mut self, e: &mut Expr) {
        let Kind::Method(name, args) = &mut e.kind else { return };
        if args.len() != 2 || self.names.get(*name) != "at" || self.is_own(*name, args) {
            return;
        }
        let i = args.pop().unwrap();
        let back = !matches!(i.kind, Kind::Int(0..));
        e.kind = Kind::Index(Box::new(args.pop().unwrap()), Box::new(i), back);
    }
    /// `list.sort((a, b) => compare)` as code.
    fn merge(&mut self, line: u32, list: Expr, a: Sym, b: Sym, compare: &Expr) -> Expr {
        struct Own<'n> {
            names: &'n mut Names,
            new: HashMap<Sym, Sym>,
            line: u32,
        }
        impl rewrite::Rewrite for Own<'_> {
            // Both the generated statements and their expressions belong to
            // the sort call. The user's comparison keeps its original lines.
            fn statement_line(&mut self, line: &mut u32) {
                *line = self.line;
            }
            fn whole(&mut self, e: &mut Expr) {
                e.line = self.line;
            }
            fn name(&mut self, n: &mut Sym) {
                if self.names.get(*n).starts_with("sort") {
                    let names = &mut *self.names;
                    *n = *self.new.entry(*n).or_insert_with(|| names.made_up());
                }
            }
        }
        let mut code = parse_own(&MERGE.replace("Math.min", &Names::written("Math.min")), self.names, &Operations::new()).expect("MERGE is fine").funcs.remove(0).body;
        let [these, comparison, from] = ["sortThese", "sortCompare", "sortFrom"].map(|n| self.names.intern(n));
        code.tail = Some(Box::new(Expr::new(line, Kind::Var(from))));
        // The two items have the names from the comparison, and all else a new one, so that the comparison can use any name.
        let new = [("sortA", a), ("sortB", b)].map(|(n, own)| (self.names.intern(n), own));
        let mut own = Own { names: self.names, new: new.into_iter().collect(), line };
        rewrite::Rewrite::block(&mut own, &mut code);
        let [these, comparison, from] = [these, comparison, from].map(|n| own.new[&n]);
        self.merged.push(from);
        code.each_mut(&mut |e| {
            match e.kind {
                Kind::Var(n) if n == these => *e = list.clone(),
                Kind::Var(n) if n == comparison => *e = compare.clone(),
                _ => {}
            }
        });
        Expr::new(line, Kind::Block(code))
    }
    /// Turns `list.sort((a, b) => a.x - b.x)` into sorting by `x`.
    fn comparator(&mut self, e: &mut Expr) -> Res<()> {
        let Kind::Method(f, args) = &mut e.kind else { return Ok(()) };
        if self.names.get(*f) != "sort" || args.len() != 2 || self.is_own(*f, args) {
            return Ok(());
        }
        let bad = Err(Error { line: e.line, msg: "`sort` needs something like `(a, b) => a.x - b.x`. There is also `sortBy(a => a.x)`".into() });
        let (a, b) = (self.made_up(), self.made_up());
        let vars = [a, b].map(|n| Expr::new(args[1].line, Kind::Var(n)));
        if let Some(call) = called(&args[1], vars.into()) {
            args[1].kind = Kind::Each(vec![a, b], Box::new(Expr::new(args[1].line, call)));
        }
        let Kind::Each(names, body) = &args[1].kind else { return bad };
        let [a, b] = names[..] else { return bad };
        let line = e.line;
        // It becomes a part of a loop, which this would end.
        if body.ends(Ends::Round) {
            return Err(Error { line, msg: "`return`, `break` and `continue` don't work inside of a loop in what `sort` compares with. Give that a function of its own".into() });
        }
        let new = |k| Box::new(Expr::new(line, k));
        // `a.x - b.x || b.y - a.y`, from what counts most to what counts least.
        let mut parts = vec![&**body];
        while let Kind::Bin(Op::Or, x, y) = &parts[0].kind {
            parts.splice(0..1, [&**x, &**y]);
        }
        // Only precompute plain fields. Calls and lookups must wait for
        // an actual pair, even with just one key.
        fn field(e: &Expr) -> bool {
            match &e.kind {
                Kind::Var(_) => true,
                Kind::Field(x, _) => field(x),
                _ => false,
            }
        }
        let mut keys = vec![];
        let mut lazy = false;
        for part in &parts {
            let (x, y, text) = match &part.kind {
                Kind::Bin(Op::Sub, x, y) => (&**x, &**y, false),
                Kind::Method(f, v) if v.len() == 2 && self.names.get(*f) == "localeCompare" && !self.is_own(*f, v) => (&v[0], &v[1], true),
                _ => {
                    *e = self.merge(line, args[0].clone(), a, b, body);
                    return Ok(());
                }
            };
            let desc = !same_but(x, a, y, b);
            if desc && (text || !same_but(x, b, y, a)) {
                *e = self.merge(line, args[0].clone(), a, b, body);
                return Ok(());
            }
            lazy |= !field(x);
            keys.push((x, y, desc, if text { SortKey::Text } else { SortKey::Number }));
        }
        let key = |x: &Expr, how| Expr::new(x.line, Kind::SortKey(how, Box::new(x.clone())));
        if lazy {
            let order = self.made_up();
            let mut stmts = vec![Stmt { line, kind: StmtKind::Let {
                binding: None, name: order, mutable: true, ty: None, value: *new(Kind::Int(0)),
            } }];
            for (x, y, desc, how) in keys {
                let [l, r] = [self.made_up(), self.made_up()];
                let mut compare = vec![];
                for (name, value) in [(l, x), (r, y)] {
                    let kind = StmtKind::Let { binding: None, name, mutable: false, ty: None, value: key(value, how) };
                    compare.push(Stmt { line: value.line, kind });
                }
                let choose = |op, a, b, yes, no| {
                    let test = new(Kind::Bin(op, new(Kind::Var(a)), new(Kind::Var(b))));
                    *new(Kind::If(test, value_block(yes), Some(value_block(no))))
                };
                let int = |n| *new(Kind::Int(n));
                let sign = choose(Op::Lt, l, r, int(-1), choose(Op::Gt, l, r, int(1), int(0)));
                // Match sortBy: NaNs sort last in either direction. Two NaNs
                // are tied, so the next key still gets a turn.
                let (a, b) = if desc { (r, l) } else { (l, r) };
                let sign = choose(Op::Ne, a, a, choose(Op::Ne, b, b, int(0), int(1)), choose(Op::Ne, b, b, int(-1), sign));
                compare.push(Stmt { line, kind: StmtKind::Assign(*new(Kind::Var(order)), None, sign) });
                let tied = new(Kind::Bin(Op::Eq, new(Kind::Var(order)), new(Kind::Int(0))));
                let next = Kind::If(tied, Block { stmts: compare, tail: None }, None);
                stmts.push(Stmt { line, kind: StmtKind::Expr(*new(next)) });
            }
            let result = new(Kind::Block(Block { stmts, tail: Some(new(Kind::Var(order))) }));
            *e = self.merge(line, args[0].clone(), a, b, &result);
            return Ok(());
        }
        // Sorting keeps the order of equal items, so what counts most comes last.
        let by = self.names.builtin("sortBy");
        let mut list = args[0].clone();
        for (x, _, desc, how) in keys.into_iter().rev() {
            let (name, how) = if desc { (b, SortKey::Descending) } else { (a, how) };
            let key = Kind::Each(vec![name], Box::new(key(x, how)));
            list = *new(Kind::Method(by, vec![list, *new(key)]));
        }
        *e = list;
        Ok(())
    }
    /// `pattern => value`, with a comma or a line break after it.
    fn arm(&mut self) -> Res<Arm> {
        let outside = self.enter();
        let line = self.line();
        let first = self.count();
        let mut patterns = vec![self.pattern(first)?];
        while self.eat("|") {
            patterns.push(self.pattern(first)?);
        }
        self.need("=>")?;
        let body = if self.at("{") && !self.object_next() {
            self.block()?
        } else if matches!(self.peek(), Tok::Ident("return" | "break" | "continue" | "if" | "for" | "while")) {
            self.body()?
        } else {
            let line = self.line();
            // An arm can also do something, such as `x += 1`.
            let (kind, value) = self.simple(line)?;
            match kind {
                StmtKind::Expr(e) if value => value_block(e),
                kind => Block { stmts: vec![Stmt { line, kind }], tail: None },
            }
        };
        if !self.eat(",") {
            self.end()?;
        }
        self.leave(outside);
        Ok(Arm { line, first: first as u32, patterns, body })
    }
    /// Whether the `{` after an arrow starts an object, which then doesn't need parentheses.
    fn object_next(&self) -> bool {
        let third = Some(self.ahead(2));
        matches!((self.after(), third), (Tok::P("..."), _) | (Tok::Ident(_) | Tok::Str(_), Some(Tok::P(":")))) || matches!((self.after(), third), (Tok::Ident(_), Some(Tok::P(","))))
    }
    fn pattern(&mut self, first: usize) -> Res<Pattern> {
        let minus = self.eat("-");
        let p = match self.peek() {
            Tok::Int(n) => Pattern::Int(if minus { n.wrapping_neg() } else { n }),
            _ if minus => return self.fail("expected a whole number"),
            Tok::Str(s) => Pattern::Text(unescape(s, self.line())?),
            Tok::Ident("true") => Pattern::Bool(true),
            Tok::Ident("false") => Pattern::Bool(false),
            Tok::Ident("_") => Pattern::Any(None),
            _ => {
                let (mut n, mut of) = (self.name()?, None);
                if self.at(".") {
                    self.used(n, true, false);
                    self.pos += 1;
                    of = Some(std::mem::replace(&mut n, self.name()?));
                } else if self.names.get(n).starts_with(|c: char| c.is_ascii_lowercase()) && !self.at("(") {
                    self.local(n, false);
                    return Ok(Pattern::Any(Some(n)));
                }
                self.case_pattern(first, n);
                let one = |p: &mut Self| {
                    if p.word("_") { return Ok(None); }
                    let n = p.new_name()?;
                    p.local(n, false);
                    Ok(Some(n))
                };
                return Ok(Pattern::Case(n, if self.eat("(") { Some(self.list(")", one)?) } else { None }, of));
            }
        };
        self.pos += 1;
        Ok(p)
    }
    /// Whether what follows is `x =>` or `(x, y) =>`.
    fn arrow_next(&self) -> bool {
        let t = |k| self.ahead(k);
        if t(0) == Tok::P("(") && (t(1) == Tok::P(")") || matches!((t(1), t(2)), (Tok::Ident(_), Tok::P(":")))) {
            return true;
        }
        if let Tok::Ident(_) = t(0) {
            return t(1) == Tok::P("=>");
        }
        let mut k = 1;
        while let (Tok::Ident(_), true) = (t(k), t(0) == Tok::P("(")) {
            match (t(k + 1), t(k + 2)) {
                (Tok::P(","), _) => k += 2,
                (Tok::P(")"), Tok::P("=>")) => return true,
                _ => return false,
            }
        }
        false
    }
    fn arrow(&mut self) -> Res<Kind> {
        let outside = self.enter();
        let names = if self.eat("(") {
            self.list(")", |p| {
                let n = p.new_name()?;
                p.local(n, false);
                if p.at(":") {
                    return p.fail("leave out the types here, as in `(a, b) => a + b`. They come from the function that gets this one. Expected `,` or `)`");
                }
                Ok(n)
            })?
        } else {
            let n = self.new_name()?;
            self.local(n, false);
            vec![n]
        };
        self.need("=>")?;
        let line = self.line();
        let body = if self.at("{") && !self.object_next() {
            let b = self.block()?;
            Expr::new(line, Kind::Block(returned(b, self.names)))
        } else {
            // `x => total += x`
            match self.simple(line)?.0 {
                StmtKind::Expr(e) => e,
                kind => Expr::new(line, Kind::Block(Block { stmts: vec![Stmt { line, kind }], tail: None })),
            }
        };
        self.leave(outside);
        Ok(Kind::Each(names, Box::new(body)))
    }
    fn object(&mut self) -> Res<Kind> {
        let mut rest = None;
        let mut entries = vec![];
        while !self.eat("}") {
            let line = self.line();
            if self.eat("...") {
                if rest.is_some() || !entries.is_empty() {
                    return Err(Error { line, msg: "`...` has to come first, and only once".into() });
                }
                rest = Some(Box::new(self.expr()?));
            } else {
                let (name, mut key) = if self.eat("[") {
                    let k = self.expr()?;
                    self.need("]")?;
                    (None, k)
                } else if let Tok::Str(s) = self.peek() {
                    self.pos += 1;
                    (None, Expr::new(line, Kind::Text(unescape(s, line)?)))
                } else if let Tok::Int(n) = self.peek() {
                    self.pos += 1;
                    (None, Expr::new(line, Kind::Int(n)))
                } else {
                    let s = self.member()?;
                    (Some(self.names.intern(s)), Expr::new(line, Kind::Text(s.into())))
                };
                if let Some(n) = name {
                    let short = !self.at(":");
                    // Record the key before the value in both {x} and {x: x}.
                    key.site = self.field(self.pos - 1, n, short);
                    if short { self.used(n, false, true); }
                }
                let value = match name {
                    Some(n) if !self.at(":") => Expr::new(line, Kind::Var(n)),
                    _ => {
                        self.need(":")?;
                        self.expr()?
                    }
                };
                entries.push(Entry { name, key, value });
            }
            if !self.eat(",") {
                self.need("}")?;
                break;
            }
        }
        Ok(Kind::Object(rest, entries))
    }
    /// A text in backticks, as a sum of texts.
    fn template(&mut self) -> Res<Expr> {
        let line = self.line();
        let new = |k| Expr::new(line, k);
        self.pos += 1;
        // It is a text, even if a number comes first.
        let mut all = if let Tok::Piece(_) = self.peek() { None } else { Some(new(Kind::Text("".into()))) };
        loop {
            let (tok, line) = (self.peek(), self.line());
            self.pos += 1;
            self.higher()?;
            let part = match tok {
                // As in JavaScript, a file with the line breaks of Windows has the same texts.
                Tok::Piece(s) => Expr::new(line, Kind::Text(unescape(&s.replace("\r\n", "\n"), line)?)),
                Tok::Tock => return Ok(all.unwrap()),
                _ => {
                    let e = self.expr()?;
                    self.need("}")?;
                    e
                }
            };
            all = Some(match all {
                Some(a) => new(Kind::Bin(Op::Add, Box::new(a), Box::new(part))),
                None => part,
            });
        }
    }
    /// A value for a function, which can be `() => ...`. Elsewhere, that is something that a page does later.
    fn argument(&mut self) -> Res<Expr> {
        if !(self.at("(") && self.after() == Tok::P(")")) {
            return self.expr();
        }
        self.deeper()?;
        let e = Expr::new(self.line(), self.arrow()?);
        self.depth -= 1;
        Ok(e)
    }
    fn primary(&mut self) -> Res<Expr> {
        let line = self.line();
        if let Tok::Open(_) = self.peek() {
            return self.element();
        }
        if let (Tok::Ident("ref"), Tok::Ident(n)) = (self.peek(), self.after()) {
            if !self.new_line() {
                return Err(Error { line, msg: format!("leave out `ref` here. Only the function itself says it, and a call is just `f({n})`") });
            }
        }
        // In a call, `argument` comes first.
        if self.at("(") && self.after() == Tok::P(")") {
            return self.handler();
        }
        let kind = if matches!(self.peek(), Tok::P("(") | Tok::Ident(_)) && self.arrow_next() {
            self.arrow()?
        } else if self.eat("(") {
            let e = self.expr()?;
            self.need(")")?;
            return Ok(e);
        } else if self.eat("[") {
            Kind::List(self.list("]", |p| {
                let line = p.line();
                Ok(if p.eat("...") { Expr::new(line, Kind::Spread(Box::new(p.expr()?))) } else { p.expr()? })
            })?)
        } else if self.eat("{") {
            self.object()?
        } else if self.word("match") {
            let x = self.condition()?;
            self.need("{")?;
            let mut arms = vec![];
            while !self.eat("}") {
                arms.push(self.arm()?);
            }
            Kind::Match(Box::new(x), arms)
        } else if self.word("true") {
            Kind::Bool(true)
        } else if self.word("false") {
            Kind::Bool(false)
        } else if let Tok::Int(n) = self.peek() {
            if n == i64::MIN {
                return Err(Error { line, msg: format!("`{}` is not a 64-bit integer", n.unsigned_abs()) });
            }
            self.pos += 1;
            Kind::Int(n)
        } else if let Tok::Float(n) = self.peek() {
            self.pos += 1;
            Kind::Float(n)
        } else if let Tok::Str(s) = self.peek() {
            self.pos += 1;
            Kind::Text(unescape(s, line)?)
        } else if self.peek() == Tok::Tick {
            return self.template();
        } else {
            if self.at_word("type") && matches!(self.after(), Tok::Ident(n) if n != "in") && self.toks[self.pos + 1].1 == line {
                return Err(Error { line, msg: "a type goes next to functions, and not inside of one".into() });
            }
            let n = self.name()?;
            self.used(n, false, false);
            let types = self.type_args();
            if self.at("(") && !self.new_line() {
                self.pos += 1;
                let call = Kind::Call(n, self.list(")", Self::argument)?);
                match types {
                    Some(types) => Kind::With(Box::new(Expr::new(line, call)), types),
                    None => call,
                }
            } else {
                Kind::Var(n)
            }
        };
        Ok(Expr::new(line, kind))
    }
}

/// Puts `to` wherever the block names the variable `name`. Where the block has another variable of that name, that one stays.
fn replace(b: &mut Block, name: Sym, to: &Kind) {
    Replace { seen: vec![(name, Some(to.clone()))], taken: vec![], names: None }.block(b);
}
/// Goes through a block with the variables that can be seen in each place.
struct Replace<'n> {
    /// What stands for each variable, the innermost last. `None` if it stands for itself.
    seen: Vec<(Sym, Option<Kind>)>,
    /// The variables that what goes in needs. Others of the same name get a new one, so that they don't come between.
    taken: Vec<Sym>,
    names: Option<&'n mut Names>,
}
impl Replace<'_> {
    fn bind(&mut self, n: &mut Sym) {
        let new = self.names.as_mut().filter(|_| self.taken.contains(n)).map(|names| names.apart(*n));
        self.seen.push((*n, new.map(Kind::Var)));
        *n = new.unwrap_or(*n);
    }
    fn block(&mut self, b: &mut Block) {
        let outside = self.seen.len();
        b.stmts.iter_mut().for_each(|s| self.stmt(s));
        b.tail.iter_mut().for_each(|e| self.expr(e));
        self.seen.truncate(outside);
    }
    fn stmt(&mut self, s: &mut Stmt) {
        let outside = self.seen.len();
        match &mut s.kind {
            StmtKind::Let { name, value, .. } => {
                self.expr(value);
                self.bind(name);
            }
            StmtKind::Expect(e) | StmtKind::Expr(e) | StmtKind::Return(Some(e)) => self.expr(e),
            StmtKind::Assign(a, _, b) => {
                self.expr(a);
                self.expr(b);
            }
            StmtKind::Mutate(a, _, b) => {
                self.expr(a);
                b.iter_mut().for_each(|b| self.expr(b));
            }
            StmtKind::While(c, b, step) => {
                self.expr(c);
                self.block(b);
                step.iter_mut().for_each(|s| self.stmt(s));
            }
            StmtKind::For(n, list, b) => {
                self.expr(list);
                self.bind(n);
                self.block(b);
                self.seen.truncate(outside);
            }
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
        }
    }
    fn expr(&mut self, e: &mut Expr) {
        let outside = self.seen.len();
        match &mut e.kind {
            Kind::Int(_) | Kind::Float(_) | Kind::Bool(_) | Kind::Text(_) => {}
            Kind::Var(n) => {
                if let Some((_, Some(to))) = self.seen.iter().rev().find(|x| x.0 == *n) {
                    e.kind = to.clone();
                }
            }
            Kind::Call(_, v) | Kind::Method(_, v) | Kind::List(v) => v.iter_mut().for_each(|e| self.expr(e)),
            Kind::Component(_, v) => v.iter_mut().for_each(|a| self.expr(&mut a.1)),
            // Its body only sees what it captures.
            Kind::Handler(h) => h.captures.iter_mut().for_each(|c| self.expr(&mut c.1)),
            Kind::Object(x, v) => {
                x.iter_mut().for_each(|x| self.expr(x));
                for x in v {
                    self.expr(&mut x.key);
                    self.expr(&mut x.value);
                }
            }
            Kind::Each(names, body) => {
                names.iter_mut().for_each(|n| self.bind(n));
                self.expr(body);
            }
            Kind::Field(e, _) | Kind::Neg(e) | Kind::SortKey(_, e) | Kind::Not(e) | Kind::Spread(e) | Kind::Part(_, e) | Kind::With(e, _) | Kind::EmptyLike(e) => self.expr(e),
            Kind::Index(a, b, _) | Kind::FromEnd(a, b) | Kind::Bin(_, a, b) => {
                self.expr(a);
                self.expr(b);
            }
            Kind::If(c, a, b) => {
                self.expr(c);
                self.block(a);
                b.iter_mut().for_each(|b| self.block(b));
            }
            Kind::Block(b) => self.block(b),
            Kind::Match(x, arms) => {
                self.expr(x);
                for a in arms {
                    for p in &mut a.patterns {
                        match p {
                            Pattern::Any(Some(n)) => self.bind(n),
                            Pattern::Case(_, Some(names), _) => names.iter_mut().flatten().for_each(|n| self.bind(n)),
                            _ => {}
                        }
                    }
                    self.block(&mut a.body);
                    self.seen.truncate(outside);
                }
            }
        }
        self.seen.truncate(outside);
    }
}
