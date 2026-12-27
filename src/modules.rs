//! Files that `import` from each other, as in TypeScript. Without an `import` anywhere, all files of
//! a program see each other's names, and nothing in here runs.
//!
//! What follows after this only knows names that everyone sees. So this gives a name that several
//! files have a different one in each, and one that a file uses without importing it a name that
//! nothing has.
use crate::check::{BUILTINS, SPECIALS};
use crate::syntax::rewrite::Rewrite;
use crate::syntax::{Error, Expr, File, Kind, Names, Print, Sym, TypeExpr, HIDDEN, RULE, SPACES};
use crate::NAME;
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

/// The same path without `.` and `..` in the middle.
pub fn normal(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir if matches!(out.components().next_back(), Some(Component::Normal(_))) => drop(out.pop()),
            c => out.push(c),
        }
    }
    // `../app/main` from inside of `app` is `main`, so that no file has two names.
    if out.starts_with("..") {
        if let Ok(here) = std::env::current_dir() {
            let up = out.components().take_while(|c| *c == Component::ParentDir).count();
            let (rest, here): (Vec<_>, Vec<_>) = (out.components().skip(up).collect(), here.components().collect());
            let above = &here[here.len().saturating_sub(up)..];
            let same = above.iter().zip(&rest).take_while(|(a, b)| a == b).count();
            // `../app` on its own can still become `../app.koob`.
            if same > 0 && same < rest.len() {
                return std::iter::repeat_n(Component::ParentDir, up - same).chain(rest[same..].iter().copied()).collect();
            }
        }
    }
    out
}
/// The file that `from "./enemies"` in `file` means.
pub fn target(file: &Path, from: &str) -> PathBuf {
    let p = normal(&file.parent().unwrap_or(Path::new("")).join(from));
    if p.extension().is_some_and(|e| e == NAME) {
        return p;
    }
    let mut name = p.into_os_string();
    name.push(format!(".{NAME}"));
    name.into()
}
/// How to get from the folder of one file to another file.
pub fn relative(file: &Path, to: &Path) -> String {
    let (a, b) = (normal(file.parent().unwrap_or(Path::new(""))), normal(to));
    let (a, b): (Vec<_>, Vec<_>) = (a.components().collect(), b.components().collect());
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let up = a.len() - same;
    let start = if up == 0 { "./".to_string() } else { "../".repeat(up) };
    start + &b[same..].iter().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}
fn without_end(p: String) -> String {
    p.strip_suffix(&format!(".{NAME}")).map(String::from).unwrap_or(p)
}

/// `Vec` for the function `Vec.add`, which goes wherever `Vec` goes.
fn holder(n: Sym, names: &Names) -> Option<&str> {
    names.get(n).split_once('.').map(|n| n.0)
}

/// What a file has at its top level.
#[derive(Default)]
struct Top {
    /// Each name, with its line.
    own: HashMap<Sym, u32>,
    /// `Vec.add`, for each `Vec`.
    parts: HashMap<Sym, Vec<Sym>>,
    exports: HashSet<Sym>,
    /// Each enum with its cases.
    enums: HashMap<Sym, HashSet<Sym>>,
}

/// Where the names of a program with modules are, to say so in messages.
#[derive(Default)]
pub struct Homes(HashMap<String, Vec<(usize, bool)>>);

pub struct Linked {
    /// The files that changed.
    pub files: Vec<Option<File>>,
    pub homes: Homes,
}

/// `files` starts with the library. Of the others, `paths` has where they are, and nothing for those
/// that the compiler added, which see everything.
pub fn link(files: &[&File], paths: &[Option<PathBuf>], names: &mut Names) -> Result<Linked, Vec<(usize, Error)>> {
    let mut errors = vec![];
    let at: HashMap<&PathBuf, usize> = paths.iter().enumerate().filter_map(|(i, p)| Some((p.as_ref()?, i))).collect();
    let tops: Vec<Top> = files.iter().map(|f| top(f, names)).collect();
    // The library's names, which each file can have a definition of its own for.
    let mut library: HashSet<Sym> = tops[0].own.keys().copied().collect();
    library.extend(BUILTINS.iter().map(|b| b.0).chain(SPECIALS.iter().map(|s| s.0)).filter_map(|n| names.find(n)));
    let mut homes: HashMap<Sym, Vec<usize>> = HashMap::new();
    for (i, t) in tops.iter().enumerate().filter(|t| paths[t.0].is_some()) {
        t.own.keys().for_each(|&n| homes.entry(n).or_default().push(i));
    }
    let mut imported = HashSet::new();
    let mut from: Vec<Vec<Option<usize>>> = vec![];
    for (i, f) in files.iter().enumerate() {
        from.push(f.imports.iter().map(|m| {
            let path = paths[i].as_ref()?;
            let found = at.get(&target(path, &m.from)).copied();
            match found {
                Some(j) if j == i => errors.push((i, Error { line: m.line, msg: "this file can't import from itself".into() })),
                Some(j) => drop(imported.insert(j)),
                None => errors.push((i, Error { line: m.line, msg: format!("there is no file `{}`", relative(path, &target(path, &m.from))) })),
            }
            found
        }).collect());
    }
    // One of the files with a name can keep it. If nothing imports from a file, then that is where
    // the program starts, and `main` or `update` has to be called just that.
    let mut keeps: HashMap<Sym, usize> = HashMap::new();
    for (&n, all) in &homes {
        let starts: Vec<usize> = all.iter().copied().filter(|i| !imported.contains(i)).collect();
        match (&all[..], &starts[..]) {
            _ if library.contains(&n) => {}
            (&[i], _) | (_, &[i]) => drop(keeps.insert(n, i)),
            _ => {}
        }
    }
    let called = |n: Sym, i: usize, names: &mut Names| if keeps.get(&n) == Some(&i) { n } else { names.tagged(n, i) };
    let mut out = vec![];
    for (i, f) in files.iter().enumerate() {
        if paths[i].is_none() {
            out.push(None);
            continue;
        }
        let top = &tops[i];
        let mut change = Change { map: HashMap::new(), enums: top.enums.clone(), parts: HashSet::new(), names: &Names::default() };
        // What each name of an import was, to find two for the same.
        let mut before: HashMap<Sym, Sym> = HashMap::new();
        let mut own: Vec<Sym> = top.own.keys().copied().collect();
        own.sort();
        for n in own {
            let new = called(n, i, names);
            take(&mut change, (n, new), top.parts.get(&n), names);
        }
        for (m, j) in f.imports.iter().zip(&from[i]) {
            let Some(j) = *j else { continue };
            let other = &tops[j];
            for &(n, local) in &m.names {
                let mut fail = |msg: String| errors.push((i, Error { line: m.line, msg }));
                let (what, as_what) = (names.get(n).to_string(), names.get(local).to_string());
                if !other.own.contains_key(&n) {
                    let mut all: Vec<&str> = other.exports.iter().map(|&n| names.get(n)).collect();
                    all.sort();
                    let has = if all.is_empty() { "exports nothing".into() } else { format!("exports {}", all.iter().take(12).map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ")) };
                    fail(format!("`{}` has no `{what}`. It {has}", m.from));
                } else if !other.exports.contains(&n) {
                    fail(format!("`{what}` is in `{}`, but only that file sees it. Write `export` in front of it there", m.from));
                } else if top.own.contains_key(&local) {
                    fail(format!("this file has its own `{as_what}`. Import the other one with another name, as in `{what} as other`"));
                } else if let Some(old) = before.insert(local, n) {
                    fail(format!("`{as_what}` is imported twice{}", if old == n { "" } else { ". Give one of them another name, as in `a as b`" }));
                } else {
                    let new = called(n, j, names);
                    if change.map.values().any(|&x| x == new) {
                        fail(format!("`{what}` has two names here"));
                    }
                    if let Some(cases) = other.enums.get(&n) {
                        change.enums.insert(local, cases.clone());
                    }
                    take(&mut change, (local, new), other.parts.get(&n), names);
                }
            }
        }
        // What only others have.
        let known: HashSet<Sym> = change.map.keys().copied().collect();
        let sees = change.map.iter().map(|(&local, &new)| (new, local)).collect();
        for p in prints(f) {
            for &n in &p.names {
                if !known.contains(&n) && !library.contains(&n) && homes.contains_key(&n) {
                    change.map.entry(n).or_insert_with(|| names.tagged(n, HIDDEN));
                }
            }
        }
        change.map.retain(|a, b| a != b);
        let mut f = File::clone(f);
        f.sees = Some(sees);
        if prints(&f).any(|p| p.names.iter().any(|n| change.map.contains_key(n))) {
            change.names = names;
            change.file(&mut f);
        }
        out.push(Some(f));
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let homes = homes.into_iter().map(|(n, all)| (names.get(n).to_string(), all.into_iter().map(|i| (i, tops[i].exports.contains(&n))).collect()));
    Ok(Linked { files: out, homes: Homes(homes.collect()) })
}

fn top(f: &File, names: &mut Names) -> Top {
    let mut t = Top::default();
    let mut add = |n: Sym, line: u32| {
        if names.get(n).starts_with(RULE) {
            return;
        }
        match holder(n, names).map(String::from) {
            // A function of `Math` is everyone's.
            Some(h) if SPACES.contains(&&*h) => {}
            Some(h) => {
                let h = names.intern(&h);
                t.own.entry(h).or_insert(line);
                t.parts.entry(h).or_default().push(n);
            }
            None => drop(t.own.insert(n, line)),
        }
    };
    f.funcs.iter().for_each(|f| add(f.name, f.line));
    f.structs.iter().for_each(|s| add(s.name, s.line));
    f.enums.iter().for_each(|e| add(e.name, e.line));
    f.consts.iter().for_each(|c| add(c.name, c.line));
    t.enums = f.enums.iter().map(|e| (e.name, e.cases.iter().map(|c| c.0).collect())).collect();
    for &n in &f.exports {
        let h = holder(n, names).map(String::from);
        t.exports.insert(h.map_or(n, |h| names.intern(&h)));
    }
    t
}
fn prints(f: &File) -> impl Iterator<Item = &Print> {
    let types = f.structs.iter().map(|s| &s.print).chain(f.enums.iter().map(|e| &e.print));
    f.funcs.iter().map(|f| &f.print).chain(f.tests.iter().map(|t| &t.print)).chain(types).chain(f.consts.iter().map(|c| &c.print))
}
/// Gives a name a new one, with all that is behind its dot.
fn take(change: &mut Change, (local, new): (Sym, Sym), parts: Option<&Vec<Sym>>, names: &mut Names) {
    change.map.insert(local, new);
    for &full in parts.into_iter().flatten() {
        let part = names.get(full).split_once('.').unwrap().1.to_string();
        let old = format!("{}.{part}", names.get(local));
        let new = format!("{}.{part}", names.get(new));
        let (old, new) = (names.intern(&old), names.intern(&new));
        change.map.insert(old, new);
        change.parts.insert(old);
    }
}

/// Gives the names in a file their new ones. A variable that is called like something at the top
/// level changes too, everywhere in the file, so it still hides that.
struct Change<'a> {
    map: HashMap<Sym, Sym>,
    enums: HashMap<Sym, HashSet<Sym>>,
    /// The functions with a dot that this file can use.
    parts: HashSet<Sym>,
    names: &'a Names,
}

impl Change<'_> {
    fn file(&mut self, f: &mut File) {
        for f in &mut f.funcs {
            let old = f.name;
            self.func(f);
            self.print(&mut f.print, old, f.name);
        }
        for t in &mut f.tests {
            self.block(&mut t.body);
            self.print(&mut t.print, 0, 0);
        }
        for s in &mut f.structs {
            let old = s.name;
            self.name(&mut s.name);
            self.limits(&mut s.types);
            s.fields.iter_mut().for_each(|f| self.ty(&mut f.1));
            self.print(&mut s.print, old, s.name);
        }
        for e in &mut f.enums {
            let old = e.name;
            self.name(&mut e.name);
            self.limits(&mut e.types);
            e.cases.iter_mut().flat_map(|c| &mut c.1).for_each(|t| self.ty(t));
            self.print(&mut e.print, old, e.name);
        }
        for c in &mut f.consts {
            let old = c.name;
            self.name(&mut c.name);
            c.ty.iter_mut().for_each(|t| self.ty(t));
            self.expr(&mut c.value);
            self.print(&mut c.print, old, c.name);
        }
    }
    /// Two files can have the same definition word for word, and still mean something else by it.
    fn print(&mut self, p: &mut Print, old: Sym, new: Sym) {
        // Which of the names is which function only shows in the import.
        let mut other: Vec<(&str, String)> = p.names.iter().filter_map(|n| Some((self.names.get(*n), self.names.plain(*self.map.get(n)?)))).filter(|(a, b)| a != b).collect();
        if !other.is_empty() {
            other.sort();
            other.dedup();
            let mut h = blake3::Hasher::new();
            h.update(&p.tokens);
            for (a, b) in other {
                h.update(a.as_bytes()).update(&[0]).update(b.as_bytes()).update(&[0]);
            }
            p.tokens = *h.finalize().as_bytes();
        }
        p.names.iter_mut().for_each(|n| self.name(n));
        if old != new {
            p.tokens = *blake3::hash(&[&p.tokens[..], self.names.get(new).as_bytes()].concat()).as_bytes();
        }
    }
}
impl Rewrite for Change<'_> {
    fn name(&mut self, n: &mut Sym) {
        if let Some(new) = self.map.get(n) {
            *n = *new;
        }
    }
    fn ty(&mut self, t: &mut TypeExpr) {
        match t {
            TypeExpr::Name(n) => self.name(n),
            TypeExpr::With(n, v) => {
                self.name(n);
                v.iter_mut().for_each(|t| self.ty(t));
            }
            TypeExpr::List(t) => self.ty(t),
            TypeExpr::Array(t, size) => {
                self.ty(t);
                if let crate::syntax::Size::Name(n) = size { self.name(n); }
            }
            TypeExpr::Map(k, v) => {
                self.ty(k);
                self.ty(v);
            }
            TypeExpr::Func(v, ret) => {
                v.iter_mut().for_each(|t| self.ty(&mut t.1));
                ret.iter_mut().for_each(|t| self.ty(t));
            }
            TypeExpr::Known(_) => {}
        }
    }
    fn is_part(&self, x: &Expr, f: Sym) -> bool {
        let Kind::Var(n) = x.kind else { return false };
        let full = || self.names.find(&format!("{}.{}", self.names.get(n), self.names.get(f)));
        // A variable can have the name of an enum, and then calls functions like any other.
        self.enums.get(&n).is_some_and(|cases| cases.contains(&f)) || full().is_some_and(|f| self.parts.contains(&f))
    }
}

impl Homes {
    /// Says where a name comes from that a message is about, and shows all names as they are written.
    pub fn explain(&self, file: usize, msg: &str, paths: &[Option<PathBuf>]) -> String {
        let mut parts = msg.split(Names::TAG);
        let mut out = parts.next().unwrap().to_string();
        let mut hint = String::new();
        for p in parts {
            let digits = p.len() - p.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            if hint.is_empty() && p[..digits].parse() == Ok(HIDDEN) {
                let start = out.rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_').map_or(0, |i| i + 1);
                if !out[..start].ends_with('.') {
                    hint = self.hint(&out[start..], file, paths).unwrap_or_default();
                }
            }
            out += &p[digits..];
        }
        out + &hint
    }
    fn hint(&self, name: &str, file: usize, paths: &[Option<PathBuf>]) -> Option<String> {
        let all = self.0.get(name)?;
        let &(i, exported) = all.iter().find(|h| h.1).or(all.first())?;
        let from = without_end(relative(paths.get(file)?.as_ref()?, paths[i].as_ref()?));
        Some(if exported {
            format!(". Write `import {{ {name} }} from \"{from}\"` at the top of this file")
        } else {
            format!(". `{from}` has one. Write `export` in front of it there, and `import {{ {name} }} from \"{from}\"` here")
        })
    }
}
