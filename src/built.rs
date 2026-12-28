//! Code that was built into this program. `build` writes it as C, with a description of its
//! types and functions that this reads.
use crate::layout::{Slot, Ty};
use crate::script::{Call, Enum, Function, Struct};
use std::collections::HashMap;

/// Goes up when what `build` writes changes.
pub(crate) const FORMAT: i64 = 4;

/// The end of the C that `build` writes.
#[repr(C)]
pub(crate) struct Raw {
    format: i64,
    about: *const u8,
    len: i64,
    calls: *const Call,
    descs: *const *const u8,
}

/// Code that is part of this program. `built!` finds it.
#[derive(Clone, Copy)]
pub struct Built(pub(crate) &'static Raw);
// Nothing ever changes it.
unsafe impl Send for Built {}
unsafe impl Sync for Built {}

impl Built {
    /// `built!` calls this with what `build` made.
    ///
    /// # Safety
    /// It has to be what `build` made with this version of the compiler, and stay there for as long as the program runs.
    #[doc(hidden)]
    pub unsafe fn at(raw: *const u8) -> Built {
        let raw = unsafe { &*(raw as *const Raw) };
        assert_eq!(raw.format, FORMAT, "the build script used another version of the compiler than the program around the code");
        Built(raw)
    }
    pub(crate) fn call(self, i: usize) -> Call {
        unsafe { *self.0.calls.add(i) }
    }
    pub(crate) fn desc(self, list: u32) -> i64 {
        unsafe { *self.0.descs.add(list as usize) as usize as i64 }
    }
    pub(crate) fn about(self) -> About {
        let bytes = unsafe { std::slice::from_raw_parts(self.0.about, self.0.len as usize) };
        About::read(&mut Reader(bytes), self)
    }
}

/// The code that `build::folder` made in the build script, by the name that it got there:
///
/// ```rust
/// // Pass the result of `koob::built!("rules")` to load.
/// use koob::{Built, Engine, Script};
///
/// fn load(code: Built) -> Result<Script, String> {
///     Script::built(code, Engine::default())
/// }
/// ```
#[macro_export]
macro_rules! built {
    ($name:literal) => {
        // The build script made it, and it is a part of the program.
        unsafe { $crate::Built::at(include!(concat!(env!("OUT_DIR"), "/", $name, ".built.rs"))) }
    };
}

/// What a slot is called: the field that it is, such as `at.x`, or nothing outside of a struct. If it says which case
/// an enum is, it also has the names of those.
#[doc(hidden)]
#[derive(Clone, Default, Debug)]
pub struct Name {
    pub path: String,
    pub cases: Vec<String>,
    /// Rust asked for the number of the case alone.
    pub number: bool,
}
/// The names of what is in the field `name`.
pub(crate) fn within(name: &str, inner: Vec<Name>) -> Vec<Name> {
    inner.into_iter().map(|n| Name { path: if n.path.is_empty() { name.into() } else { format!("{name}.{}", n.path) }, ..n }).collect()
}
/// The names of an enum's slots. The first one says which case it is. `held` is what the cases hold, with the first slot of each.
pub(crate) fn of_enum(cases: Vec<String>, slots: usize, held: impl IntoIterator<Item = (usize, Vec<Name>)>) -> Vec<Name> {
    let mut all: Vec<Option<Vec<String>>> = vec![None; slots];
    for (at, names) in held {
        for (one, n) in all[at..].iter_mut().zip(names) {
            match one {
                None => *one = Some(n.cases),
                Some(old) if *old == n.cases => {}
                // Only an `UncheckedCase` can stand for this.
                Some(old) => *old = vec!["another one for each case around it".into()],
            }
        }
    }
    if let Some(first) = all.first_mut() {
        *first = Some(cases);
    }
    all.into_iter().map(|c| Name { cases: c.unwrap_or_default(), ..Name::default() }).collect()
}

/// A function that the program around the code has to give it.
pub(crate) struct Wanted {
    pub name: String,
    pub line: u32,
    pub params: Vec<Slot>,
    pub ret: Vec<Slot>,
    pub names: [Vec<Name>; 2],
}

/// What the program around the code needs to know about it.
pub(crate) struct About {
    pub single: bool,
    pub files: Vec<String>,
    /// The file and line for each number of a place in the code. File 0 isn't one of `files`.
    pub locs: Vec<(usize, u32)>,
    pub structs: Vec<Struct>,
    pub enums: Vec<Enum>,
    pub lists: Vec<Ty>,
    pub maps: Vec<([Ty; 2], [u32; 2])>,
    pub functions: HashMap<String, Function>,
    pub wanted: Vec<Wanted>,
}

/// Numbers are written as LEB128, and texts and lists as their length and what they hold.
pub(crate) struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn int(&mut self) -> usize {
        let (mut n, mut shift) = (0u64, 0);
        loop {
            let b = self.0[0];
            self.0 = &self.0[1..];
            n |= ((b & 127) as u64) << shift;
            shift += 7;
            if b < 128 {
                return n as usize;
            }
        }
    }
    fn text(&mut self) -> String {
        let n = self.int();
        let (s, rest) = self.0.split_at(n);
        self.0 = rest;
        String::from_utf8(s.into()).unwrap()
    }
    fn list<T>(&mut self, mut f: impl FnMut(&mut Self) -> T) -> Vec<T> {
        (0..self.int()).map(|_| f(self)).collect()
    }
    fn slot(&mut self) -> Slot {
        match self.int() {
            0 => Slot::Int,
            1 => Slot::Byte,
            2 => Slot::Float,
            3 => Slot::Text,
            n => Slot::List(n as u32 - 4),
        }
    }
    fn ty(&mut self) -> Ty {
        let n = self.int();
        let i = (n / 16) as u32;
        match n % 16 {
            0 => Ty::Int,
            1 => Ty::Float,
            2 => Ty::Bool,
            3 => Ty::Text,
            4 => Ty::Unit,
            5 => Ty::Never,
            6 => Ty::Empty,
            7 => Ty::List(i),
            8 => Ty::Map(i),
            9 => Ty::Struct(i),
            _ => Ty::Enum(i),
        }
    }
}

#[derive(Default)]
pub(crate) struct Writer(pub Vec<u8>);

impl Writer {
    pub fn int(&mut self, n: usize) {
        let mut n = n as u64;
        while n >= 128 {
            self.0.push(n as u8 | 128);
            n >>= 7;
        }
        self.0.push(n as u8);
    }
    pub fn text(&mut self, s: &str) {
        self.int(s.len());
        self.0.extend(s.as_bytes());
    }
    pub fn list<T>(&mut self, items: impl IntoIterator<Item = T, IntoIter: ExactSizeIterator>, mut f: impl FnMut(&mut Self, T)) {
        let items = items.into_iter();
        self.int(items.len());
        items.for_each(|x| f(self, x));
    }
    pub fn slot(&mut self, s: Slot) {
        self.int(match s {
            Slot::Int => 0,
            Slot::Byte => 1,
            Slot::Float => 2,
            Slot::Text => 3,
            Slot::List(l) => l as usize + 4,
        });
    }
    pub fn ty(&mut self, t: Ty) {
        self.int(match t {
            Ty::Int => 0,
            Ty::Float => 1,
            Ty::Bool => 2,
            Ty::Text => 3,
            Ty::Unit => 4,
            Ty::Never => 5,
            Ty::Empty => 6,
            Ty::List(i) => i as usize * 16 + 7,
            Ty::Map(i) => i as usize * 16 + 8,
            Ty::Struct(i) => i as usize * 16 + 9,
            Ty::Enum(i) => i as usize * 16 + 10,
        });
    }
}

impl About {
    /// `build::describe` writes this, in the same order.
    fn read(r: &mut Reader, built: Built) -> About {
        let name = |r: &mut Reader| Name { path: r.text(), cases: r.list(|r| r.text()), number: false };
        let mut about = About {
            single: r.int() != 0,
            files: r.list(|r| r.text()),
            locs: r.list(|r| (r.int(), r.int() as u32)),
            structs: r.list(|r| Struct { home: Default::default(), identity: String::new(), name: r.text(), fields: r.list(|r| (r.text(), r.ty(), r.int())), slots: r.list(|r| r.slot()) }),
            enums: r.list(|r| Enum { home: Default::default(), identity: String::new(), name: r.text(), cases: r.list(|r| (r.text(), r.list(|r| (r.ty(), r.int(), false)))), slots: r.list(|r| r.slot()) }),
            lists: r.list(|r| r.ty()),
            maps: r.list(|r| ([r.ty(), r.ty()], [r.int() as u32, r.int() as u32])),
            functions: r.list(|r| {
                let call = built.call(r.int());
                (r.text(), Function { call, params: r.list(|r| (r.ty(), r.int() != 0)), gives: r.list(|r| r.ty()) })
            }).into_iter().collect(),
            wanted: r.list(|r| Wanted { name: r.text(), line: r.int() as u32, params: r.list(|r| r.slot()), ret: r.list(|r| r.slot()), names: [r.list(name), r.list(name)] }),
        };
        if !r.0.is_empty() {
            for e in &mut about.enums {
                for (_, fields) in &mut e.cases {
                    for f in fields {
                        f.2 = r.int() != 0;
                    }
                }
            }
        }
        let structs = about.structs.iter_mut().map(|s| (&mut s.home[0], &mut s.identity));
        let enums = about.enums.iter_mut().map(|e| (&mut e.home[0], &mut e.identity));
        for (home, identity) in structs.chain(enums) {
            *home = r.text();
            *identity = r.text();
        }
        about
    }
}
