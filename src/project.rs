//! The source files of a program, and the results of its tests that are still good.
use crate::hash::Hash;
use crate::syntax::{self, rewrite, Changing, File, Names, Operations, Shared};
use crate::{check, modules, page, NAME};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The part of the library that is written in the language itself.
const PRELUDE: &str = include_str!("prelude.txt");

pub struct Source {
    /// `None` if the file was saved so recently that a second save could have the same time.
    stamp: Option<(SystemTime, u64, Moved)>,
    content: blake3::Hash,
    parsed: Result<File, syntax::Error>,
    text: String,
    shared: Shared,
    /// What it was read with of `Shared::own` in other files.
    others: Operations,
    /// Whether the compiler added this itself.
    added: bool,
}

impl Source {
    fn new(stamp: Option<(SystemTime, u64, Moved)>, text: String, others: Operations, names: &mut Names) -> Source {
        let (shared, parsed) = syntax::parse(&text, names, &others);
        Source { stamp, content: blake3::hash(text.as_bytes()), parsed, text, shared, others, added: false }
    }
}

/// Something wrong at a line of a file.
pub struct Problem {
    /// A position in `file_names`.
    pub file: usize,
    pub line: u32,
    pub text: String,
}

pub struct Project {
    pub dir: PathBuf,
    pub names: Names,
    prelude: File,
    files: Vec<(PathBuf, Source)>,
    /// Whether the last `refresh` failed, so that nobody knows what it saw.
    missed: bool,
    /// Those that only an import led to, and not the folder.
    imported: HashSet<PathBuf>,
    /// What an editor holds and may not have saved, which goes before the files on disk.
    pub open: HashMap<PathBuf, String>,
    pub passed: HashSet<Hash>,
    pub references: bool,
}

/// Runs `f` with enough stack for code that is as deep as the parser allows, also in a compiler that
/// isn't optimized. The thread that this is called from can have a small one.
pub fn roomy<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| {
        let run = std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, f);
        run.expect("a thread to compile in").join().unwrap_or_else(|e| std::panic::resume_unwind(e))
    })
}
fn cache_file(path: &Path) -> PathBuf {
    let dir = if path.is_dir() { path } else { path.parent().unwrap() };
    dir.join(format!(".{NAME}-cache"))
}

pub fn find(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    if dir.is_file() {
        out.push(dir.into());
        return Ok(());
    }
    find_with(dir, out, &mut |_, _| Ok(()))
}

/// Use the same source discovery for the editor. The visitor also sees
/// links and replay files, which are not ordinary source files.
pub(crate) fn find_with(dir: &Path, out: &mut Vec<PathBuf>,
    visit: &mut impl FnMut(&Path, std::fs::FileType) -> std::io::Result<()>) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let p = e.path();
        let kind = e.file_type()?;
        if kind.is_dir() {
            find_with(&p, out, visit)?;
        } else {
            visit(&p, kind)?;
            if p.extension().is_some_and(|x| x == NAME) {
                out.push(p);
            }
        }
    }
    Ok(())
}

/// When something last happened to a file, also if that gave it an old time, as copying does.
pub type Moved = (i64, i64);
#[cfg(unix)]
pub fn moved(m: &std::fs::Metadata) -> Moved {
    use std::os::unix::fs::MetadataExt;
    (m.ctime(), m.ctime_nsec())
}
#[cfg(not(unix))]
pub fn moved(_: &std::fs::Metadata) -> Moved {
    (0, 0)
}
/// Whether a file's time is old enough for the next save to get another one. Some file systems only
/// count in steps of two seconds. A time in the future says nothing.
pub fn settled(time: SystemTime) -> bool {
    time.elapsed().is_ok_and(|d| d > Duration::from_millis(2500))
}

#[cfg(all(test, live))]
thread_local! {
    static CHECKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(live)]
#[test]
fn one_check_per_play_save() {
    use crate::hash::HASHES;
    let mut project = Project::open("no-replays/turn", false);
    project.add("turn", r#"
        function start(): int { return 0 }
        function update(w: int, i: Input, dt: number): int { return w + 1 }
        function draw(w: int) uses Canvas { clear(w) }
        test("turn", () => { expect(false) })
    "#);
    CHECKS.set(0);
    HASHES.set(0);
    let (ok, summary, page) = crate::live::prepare(&mut project, std::time::Instant::now());
    assert!(!ok && summary.contains("FAIL turn") && matches!(page, Some(Ok(_))), "{summary}");
    assert_eq!((CHECKS.get(), HASHES.get()), (1, 1));
}

#[cfg(live)]
#[test]
fn one_check_per_test_run() {
    use crate::hash::HASHES;
    let mut project = Project::open("no-replays/turn", false);
    project.add("turn", r#"test("turn", () => { expect(1 == 1) })"#);
    for expected in ["1 passed, 0 cached", "0 passed, 1 cached"] {
        CHECKS.set(0);
        let (ok, summary) = project.results(std::time::Instant::now(), false, false, 0);
        assert!(ok && summary.contains(expected), "{summary}");
        assert_eq!(CHECKS.get(), 1);
    }

    // A cached replay can name a function the game itself never calls.
    let root = std::env::temp_dir().join(format!("{NAME}-replay-cache-{}", std::process::id()));
    let plays = root.join("replays");
    std::fs::create_dir_all(&plays).unwrap();
    let source = root.join(format!("main.{NAME}"));
    let code = "function start(): int { return 0 }\nfunction step(w: int, i: int): int { return i }\nfunction check(): int { return 1 }";
    std::fs::write(&source, code).unwrap();
    let a = plays.join("a.play");
    std::fs::write(&a, "expect check() == 1\n").unwrap();
    std::fs::write(plays.join("b.play"), "expect world == 0\n").unwrap();
    let mut project = Project::open(root.to_str().unwrap(), false);
    let mut test = |expected: &str| {
        project.refresh().unwrap();
        CHECKS.set(0);
        HASHES.set(0);
        let (ok, summary) = project.results(std::time::Instant::now(), true, false, 0);
        assert!(summary.contains(expected), "{summary}");
        assert_eq!(ok, expected.starts_with("0 failed"));
        (CHECKS.get(), HASHES.get())
    };
    assert_eq!(test("0 failed, 2 passed, 0 cached"), (2, 2));
    let cached = test("0 failed, 0 passed, 2 cached");
    std::fs::write(&a, "expect check() == 2\n").unwrap();
    test("1 failed, 0 passed, 1 cached");
    std::fs::write(source, code.replace("return 1", "return 2")).unwrap();
    assert_eq!(test("0 failed, 2 passed, 0 cached"), (2, 2));
    std::fs::remove_dir_all(root).unwrap();
    assert_eq!(cached, (1, 1));
}

impl Project {
    pub fn open(dir: &str, cached: bool) -> Project {
        let mut names = Names::default();
        for n in check::BUILTINS.iter().map(|b| b.0).chain(check::SPECIALS.map(|s| s.0)).chain(["length"]) {
            names.intern(n);
        }
        let mut own = rewrite::builtins(&mut names);
        let prelude = syntax::parse_own(PRELUDE, &mut names, &Operations::new()).unwrap_or_else(|e| panic!("prelude: {e:?}"));
        // These are only for the library. A program can have something else called `Text`.
        for f in &prelude.funcs {
            let n = names.get(f.name).to_string();
            if n.starts_with("Text.") || n.starts_with("Input.") {
                own.insert(f.name, names.builtin(&n));
            }
        }
        let prelude = rewrite::renamed(&prelude, &own, &HashMap::new(), &names);
        let dir = PathBuf::from(dir);
        let mut passed = HashSet::new();
        if cached {
            let bytes = std::fs::read(cache_file(&dir)).unwrap_or_default();
            passed.extend(bytes.chunks_exact(32).map(|c| Hash::try_from(c).unwrap()));
        }
        Project { dir, names, prelude, files: vec![], missed: false, imported: HashSet::new(), open: HashMap::new(), passed, references: false }
    }

    #[cfg(live)]
    pub(crate) fn library_line(&self, name: &str) -> Option<u32> {
        self.prelude.funcs.iter().find(|f| self.names.get(f.name) == name).map(|f| f.line)
    }

    /// Reads the files that changed since the last call, and those that they import. Returns whether
    /// any did.
    pub fn refresh(&mut self) -> std::io::Result<bool> {
        self.refresh_with(|_| {})
    }

    /// A watcher needs even the names that are missing or cannot be read yet.
    pub(crate) fn refresh_with(&mut self, visit: impl FnMut(&Path)) -> std::io::Result<bool> {
        let mut paths = vec![];
        find(&self.dir, &mut paths)?;
        // An editor can open a named buffer before creating it on disk.
        paths.extend(self.open.keys().filter(|p| p.starts_with(&self.dir)).cloned());
        paths.sort();
        paths.dedup();
        // A directory read can miss a name during an atomic replacement.
        // Check a missing source by name before treating it as deleted.
        for (p, source) in &self.files {
            if !source.added && !self.imported.contains(p) {
                if let Err(at) = paths.binary_search(p) {
                    if p.is_file() { paths.insert(at, p.clone()); }
                }
            }
        }
        self.read_files(paths, visit)
    }

    pub(crate) fn refresh_files(&mut self, paths: Vec<PathBuf>) -> std::io::Result<bool> {
        self.read_files(paths, |_| {})
    }

    fn read_files(&mut self, paths: Vec<PathBuf>, mut visit: impl FnMut(&Path)) -> std::io::Result<bool> {
        for path in &paths {
            visit(path);
        }
        let mut seen: HashSet<PathBuf> = paths.iter().map(|p| modules::normal(p)).collect();
        let mut old: HashMap<_, _> = self.files.drain(..).collect();
        let mut changed = false;
        let imported = std::mem::take(&mut self.imported);
        let mut paths = VecDeque::from(paths);
        while let Some(p) = paths.pop_front() {
            let before = old.remove(&p);
            let (s, new) = match self.read(&p, before) {
                Ok(read) => read,
                Err(e) => {
                    // What changed until here still has to be seen next time.
                    self.files.extend(old);
                    // And what came in by an import is still no file of the project itself.
                    self.imported.extend(imported);
                    self.missed = true;
                    return Err(e);
                }
            };
            changed |= new;
            for i in &s.shared.imports {
                let to = modules::target(&p, &i.from);
                if seen.contains(&to) {
                    continue;
                }
                visit(&to);
                if self.open.contains_key(&to) || to.is_file() {
                    seen.insert(to.clone());
                    self.imported.insert(to.clone());
                    paths.push_back(to);
                }
            }
            self.files.push((p, s));
        }
        self.share();
        Ok(std::mem::take(&mut self.missed) || changed || !old.is_empty())
    }
    /// The functions of lists that the program has its own of, and whether it has imports.
    pub(crate) fn operations(&self) -> (Operations, bool) {
        let own = self.files.iter().filter(|f| !f.1.added).map(|f| &f.1.shared);
        (syntax::operations(own.clone().flat_map(|s| &s.functions)), own.clone().any(|s| !s.imports.is_empty()))
    }
    /// Reads those files again that other files have something for that changes how they are read.
    fn share(&mut self) {
        let (all, modules) = self.operations();
        let shared: HashMap<_, _> = self.files.iter().filter(|_| modules).map(|(p, s)| (modules::normal(p), &s.shared)).collect();
        let others: Vec<Operations> = self.files.iter().map(|(p, s)| {
            if !modules {
                return all.difference(&s.shared.functions).cloned().collect();
            }
            s.shared.imports.iter().filter_map(|i| Some(i.operations(&shared.get(&modules::target(p, &i.from))?.functions))).flatten().collect()
        }).collect();
        for ((_, s), others) in self.files.iter_mut().zip(others) {
            if others != s.others {
                *s = Source::new(s.stamp, std::mem::take(&mut s.text), others, &mut self.names);
            }
        }
    }
    /// A file as it is now, and whether it is different from before.
    fn read(&mut self, p: &Path, old: Option<Source>) -> std::io::Result<(Source, bool)> {
        if let Some(text) = self.open.get(p) {
            let content = blake3::hash(text.as_bytes());
            return Ok(match old {
                Some(s) if s.content == content => (Source { stamp: None, ..s }, false),
                _ => (Source::new(None, text.clone(), Operations::new(), &mut self.names), true),
            });
        }
        let m = std::fs::metadata(p)?;
        let stamp = (m.modified()?, m.len(), moved(&m));
        if let Some(s) = old.as_ref().filter(|s| s.stamp == Some(stamp)) {
            debug_assert!(!s.added);
            return Ok((old.unwrap(), false));
        }
        let mut text = std::fs::read_to_string(p)?;
        // A save empties the file before it writes, and this can read it in between.
        for _ in 0..30 {
            if !text.is_empty() || old.is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
            text = std::fs::read_to_string(p)?;
        }
        let stamp = settled(stamp.0).then_some(stamp);
        let content = blake3::hash(text.as_bytes());
        Ok(match old {
            Some(s) if s.content == content => (Source { stamp, ..s }, false),
            _ => (Source::new(stamp, text, Operations::new(), &mut self.names), true),
        })
    }

    /// Adds a source file that isn't on disk, until the next `refresh`.
    pub fn add(&mut self, name: &str, text: &str) {
        let (mut all, modules) = self.operations();
        if modules {
            // A file's own `pop` is then its own alone, but `Stack.pop` can be seen from here.
            all.retain(|n| n.contains('.'));
        }
        self.add_with(name, text, all);
    }
    fn add_with(&mut self, name: &str, text: &str, own: Operations) {
        let parsed = syntax::parse_own(text, &mut self.names, &own);
        let content = blake3::hash(text.as_bytes());
        self.files.push((name.into(), Source { stamp: None, content, parsed, text: String::new(), shared: Shared::default(), others: own, added: true }));
    }

    /// Does something with more source files, which are gone again after that. Those in `made` have
    /// only code that the compiler wrote.
    pub fn with<T>(&mut self, more: &[(&str, &str)], made: &[(&str, &str)], f: impl FnOnce(&mut Project) -> T) -> T {
        let own = self.files.len();
        more.iter().for_each(|(name, text)| self.add(name, text));
        made.iter().for_each(|(name, text)| self.add_with(name, text, Operations::new()));
        let out = f(self);
        self.files.truncate(own);
        out
    }

    pub fn save_cache(&self) {
        let bytes: Vec<u8> = self.passed.iter().flatten().copied().collect();
        let file = cache_file(&self.dir);
        let tmp = file.with_extension(std::process::id().to_string());
        let saved = std::fs::write(&tmp, bytes).and_then(|_| std::fs::rename(&tmp, file));
        if let Err(e) = saved {
            eprintln!("could not save the test cache: {e}");
        }
    }

    /// The files that it imports from somewhere else than its folder.
    pub fn outside(&self) -> Vec<PathBuf> {
        self.outside_read().into_iter().map(|f| f.0).collect()
    }
    /// The same, with the hash of what was read.
    pub fn outside_read(&self) -> Vec<(PathBuf, [u8; 32])> {
        self.files.iter().filter(|(p, s)| !s.added && self.imported.contains(p)).map(|f| (f.0.clone(), *f.1.content.as_bytes())).collect()
    }
    /// The exact inputs to the last check, even if a save followed it.
    #[cfg(live)]
    pub(crate) fn source_hashes(&self) -> impl Iterator<Item = (PathBuf, blake3::Hash)> + '_ {
        self.files.iter().map(|(path, s)| (path.clone(), s.content))
    }
    /// User-written definitions, before linking and specialization.
    pub(crate) fn parsed_files(&self) -> impl Iterator<Item = (usize, &File)> {
        self.files.iter().enumerate().filter_map(|(i, (_, s))| Some((i + 1, s.parsed.as_ref().ok()?)))
    }

    /// Parse a candidate for the first definition request. The regular refresh
    /// that follows verifies the snapshot and adds the rest of the program.
    #[cfg(live)]
    pub(crate) fn prime(&mut self, path: &Path) -> Option<()> {
        let (source, _) = self.read(path, None).ok()?;
        if source.parsed.as_ref().ok()?.imports.is_empty() {
            self.files.push((path.into(), source));
            Some(())
        } else {
            None
        }
    }

    /// Whether files can be checked apart without changing how they parse
    /// or which library functions they see.
    #[cfg(live)]
    pub(crate) fn independent_syntax(&self) -> bool {
        let (ops, modules) = self.operations();
        let files: Vec<_> = std::iter::once(&self.prelude).chain(self.parsed_files().map(|(_, f)| f)).collect();
        ops.is_empty() && !modules && !rewrite::replaces(&files)
    }

    #[cfg(live)]
    pub(crate) fn spelling_suggestions(&mut self, active: Option<&[bool]>) {
        self.names.suggestions.clear();
        if let Some(active) = active {
            for (i, (_, source)) in self.files.iter().enumerate() {
                if !active[i + 1] {
                    if let Ok(file) = &source.parsed {
                        self.names.suggestions.extend(file.funcs.iter().map(|f| f.name));
                    }
                }
            }
        }
    }

    #[cfg(live)]
    pub(crate) fn source_text(&self, file: usize) -> &str {
        file.checked_sub(1).and_then(|i| self.files.get(i)).map_or("", |(_, s)| &s.text)
    }

    /// Keep editor queries on precisely the snapshots read by the parser.
    #[cfg(live)]
    pub(crate) fn documents(&self) -> impl Iterator<Item = (usize, &Path, &File, &syntax::sites::Sites, &str)> {
        self.files.iter().enumerate().filter_map(|(i, (path, s))| {
            Some((i + 1, path.as_path(), s.parsed.as_ref().ok()?, s.shared.sites.as_deref()?, s.text.as_str()))
        })
    }

    /// The name of a file as errors show it. The first one is the prelude.
    pub fn file_names(&self) -> Vec<String> {
        let own = self.files.iter().map(|f| f.0.display().to_string());
        std::iter::once("prelude".to_string()).chain(own).chain(page::FILES.map(String::from)).collect()
    }

    /// The same files as `file_names`, by where they are in the project. That is the same on every computer.
    pub fn inside(&self) -> Vec<String> {
        let dir = if self.dir.is_dir() { &self.dir } else { self.dir.parent().unwrap_or(&self.dir) };
        let own = self.files.iter().map(|f| crate::modules::relative(&dir.join("x"), &f.0));
        std::iter::once(String::new()).chain(own).chain(page::FILES.map(String::from)).collect()
    }

    pub fn check(&self, then: impl FnOnce(&check::Program)) -> bool {
        match self.checked(then) {
            Ok(()) => return true,
            Err(errors) => println!("{errors}"),
        }
        false
    }

    /// Passes the program on if it has no mistakes. If it does, returns a list of them.
    pub fn checked(&self, then: impl FnOnce(&check::Program)) -> Result<(), String> {
        #[cfg(all(test, live))]
        CHECKS.set(CHECKS.get() + 1);
        self.problems(then).map_err(|errors| {
            if self.files.is_empty() {
                return format!("there are no .{NAME} files in {}", self.dir.display());
            }
            let names = self.file_names();
            let mut out = String::new();
            for e in errors.iter().take(20) {
                out += &format!("{}:{}: {}\n", names[e.file], e.line, e.text);
            }
            out + &format!("{} error{}", errors.len(), if errors.len() == 1 { "" } else { "s" })
        })
    }
    /// Like `checked`, with each mistake by itself.
    pub fn problems(&self, then: impl FnOnce(&check::Program)) -> Result<(), Vec<Problem>> {
        self.problems_in(None, then)
    }
    /// Preserve file numbers and source locations when the editor can reuse
    /// checked results for independent groups of files.
    pub(crate) fn problems_in(&self, active: Option<&[bool]>, then: impl FnOnce(&check::Program)) -> Result<(), Vec<Problem>> {
        let empty = File::default();
        let mut errors = vec![];
        let mut files = vec![&self.prelude];
        for (i, (_, s)) in self.files.iter().enumerate() {
            match &s.parsed {
                Ok(f) => files.push(if active.is_some_and(|a| !a[i + 1]) { &empty } else { f }),
                Err(e) => errors.push((i + 1, e.line, e.msg.clone())),
            }
        }
        if self.files.is_empty() {
            return Err(vec![]);
        }
        let mut names = std::borrow::Cow::Borrowed(&self.names);
        let mut linked = modules::Linked { files: vec![], homes: modules::Homes::default() };
        let mut paths = vec![];
        if errors.is_empty() && files.iter().any(|f| !f.imports.is_empty()) {
            paths = std::iter::once(None).chain(self.files.iter().map(|(p, s)| (!s.added).then(|| modules::normal(p)))).collect();
            match modules::link(&files, &paths, names.to_mut()) {
                Ok(l) => linked = l,
                Err(es) => errors.extend(es.into_iter().map(|(i, e)| (i, e.line, e.msg))),
            }
            for (f, new) in files.iter_mut().zip(&linked.files) {
                *f = new.as_ref().unwrap_or(f);
            }
        }
        let library;
        if errors.is_empty() {
            if rewrite::replaces(&files) {
                let to = rewrite::replaced(&files, names.to_mut());
                library = rewrite::renamed(files[0], &to, &HashMap::new(), &names);
                files[0] = &library;
            }
            let given = files.iter().any(|f| f.funcs.iter().any(syntax::Func::takes_functions));
            let own = if given { rewrite::own_names(&files, names.to_mut()) } else { vec![] };
            for (f, new) in files.iter_mut().zip(&own) {
                *f = new.as_ref().unwrap_or(f);
            }
            let changing = Changing::new(&files);
            let new = if changing.any() { changing.loops(&files, names.to_mut()) } else { vec![] };
            for (f, new) in files.iter_mut().zip(&new) {
                *f = new.as_ref().unwrap_or(f);
            }
            let names = &*names;
            let done = if page::used(&files) { page::check(&files, names, self.references, then) } else { check::check(&files, names, None, self.references).map(|p| then(&p)) };
            match done {
                Ok(()) => return Ok(()),
                Err(es) => errors.extend(es.into_iter().map(|(i, e)| (i, e.line, if paths.is_empty() { Names::without_tags(&e.msg) } else { linked.homes.explain(i, &e.msg, &paths) }))),
            }
        }
        Err(errors.into_iter().map(|(file, line, text)| Problem { file, line, text }).collect())
    }
}

pub fn reachable<'a>(calls: &[Vec<usize>], roots: impl Iterator<Item = &'a usize>) -> Vec<usize> {
    let mut seen = vec![false; calls.len()];
    let mut work: Vec<usize> = roots.copied().collect();
    while let Some(f) = work.pop() {
        if !std::mem::replace(&mut seen[f], true) {
            work.extend(&calls[f]);
        }
    }
    (0..calls.len()).filter(|&i| seen[i]).collect()
}

/// The function called `name`, and all that it can reach.
pub fn entry(prog: &check::Program, name: &str) -> Option<usize> {
    match prog.by_name.get(&prog.names.find(name)?) {
        Some(&check::Global::Func(i)) => Some(i),
        _ => None,
    }
}
