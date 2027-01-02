//! The command line.
use crate::jit::{self, Outcome};
use crate::project::{entry, reachable, Problem, Project};
use crate::syntax::Test;
use crate::{bots, cgen, check, drive, editor, hash, live, objects, page, web, NAME};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const USAGE: &str = concat!(
    "usage: ", env!("CARGO_PKG_NAME"), " COMMAND PATH\n",
    "  new                               make, test and run a puzzle in ./game\n",
    "  new FOLDER --game                 do the same in a new or empty folder\n",
    "  new FOLDER                        start a program with the short guide\n",
    "  test [--profile] PATH [--no-cache] [--list]\n",
    "                                    run the tests that an edit could affect\n",
    "  check PATH                        report mistakes without running the program or tests\n",
    "  watch PATH                        run tests again on every save\n",
    "  run [--profile] PATH [ARGUMENTS]  run main() right away\n",
    "  --profile                         show CPU time by function and line\n",
    "  build PATH -o FILE                make an optimized executable (needs clang)\n",
    "  play PATH                         play a game that changes on every save (needs clang and lld)\n",
    "  drive PATH SCRIPT                 play a game without a window, as a script says. SCRIPT is\n",
    "                                    a file, or - for what comes in. Without it: what it can do\n",
    "  drive PATH --random GAMES [--seconds N] [--always EXPRESSION]\n",
    "                                    play many games with random input, to find one that\n",
    "                                    fails or breaks a rule\n",
    "  map PATH [NAME [--tests]]         show the program or a definition and what reaches it\n",
    "  map PATH --join LEFT RIGHT        find new names, tags and ids both branches chose\n",
    "  impact PATH                       compare saved replays to the first run on every save\n",
    "  impact PATH --against BASE        compare two versions once\n",
    "  web PATH -o DIR                   make a page that plays the game (needs clang and lld)\n",
    "  guide [WORD]                      the full guide or sections with WORD in the heading\n",
    "  guide --short                     examples and common mistakes from the project notes\n",
    "  editor                            show mistakes and failed tests while you type (a language server)\n",
    "PATH is a source file, or a folder of them. A program that greets each line of its input:\n\n",
    "  function greet(name: string): string { return `Hello, ${name}!` }\n",
    "  function main() uses Console {\n",
    "    for (const line of readInput().lines()) console.log(greet(line))\n",
    "  }\n",
    "  test(\"greet\", () => { expect(greet(\"Ann\")).toBe(\"Hello, Ann!\") })",
);

const FIRST: &str = "\
function greet(name: string): string { return `Hello, ${name}!` }

function main() uses Console {
  for (const line of readInput().lines()) console.log(greet(line))
}

test(\"greet\", () => {
  expect(greet(\"Ann\")).toBe(\"Hello, Ann!\")
})
";
const AGENTS: &str = include_str!("../docs/cheatsheet.md");

fn create(args: &[String]) -> Result<(), String> {
    let (folder, game) = match args {
        [] => ("game", true),
        [flag] if flag == "--game" => ("game", true),
        [dir] => (dir.as_str(), false),
        [dir, flag] if flag == "--game" => (dir.as_str(), true),
        [flag, dir] if flag == "--game" => (dir.as_str(), true),
        _ => return Err(USAGE.into()),
    };
    if folder.is_empty() || folder.starts_with('-') {
        return Err(USAGE.into());
    }
    let dir = Path::new(folder);
    let why = |e: std::io::Error| format!("{}: {e}", dir.display());
    std::fs::create_dir_all(dir).map_err(why)?;
    let code = format!("main.{NAME}");
    let mut notes = AGENTS.to_string();
    let source = if game {
        // Running tests also runs other source files and saved replays in the folder.
        if std::fs::read_dir(dir).map_err(why)?.next().is_some() {
            return Err(format!("{folder} must be empty to start a game"));
        }
        notes += &format!("\n- `{NAME} run . 14` presses lights 1 and 4. `{NAME} play .` runs the game in a browser.\n");
        include_str!("starter.txt")
    } else {
        FIRST
    };
    let files = [(&*code, source), ("AGENTS.md", notes.as_str()), (".gitignore", concat!(".", env!("CARGO_PKG_NAME"), "-cache\n"))];
    // Nothing is written over.
    if let Some(f) = files.iter().find(|f| dir.join(f.0).exists()) {
        return Err(format!("{} already exists", dir.join(f.0).display()));
    }
    files.iter().try_for_each(|f| std::fs::write(dir.join(f.0), f.1)).map_err(why)?;
    println!("made {}, and AGENTS.md with the short guide", dir.join(code).display());
    if game {
        let start = Instant::now();
        jit::init(&[]);
        let mut project = Project::open(folder, false);
        project.refresh().map_err(why)?;
        if !project.test(start, true, false) || run(&mut project) != 0 {
            return Err(format!("could not start the game in {folder}"));
        }
        // Let a terminal player finish the puzzle. A command in a pipe must
        // neither wait for a move nor consume input meant for the next command.
        if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
            println!("Which light finishes the row? Type 1 to 7 and press Enter, or just Enter to skip.");
            let mut reply = String::new();
            std::io::stdin().read_line(&mut reply).map_err(why)?;
            let key = reply.trim();
            if matches!(key.as_bytes(), [b'1'..=b'7']) {
                // Use the generated program's rules and display for the last move too.
                let status = std::process::Command::new(std::env::current_exe().map_err(why)?)
                    .args(["run", folder, &format!("14{key}")]).status().map_err(why)?;
                if !status.success() {
                    return Err(format!("could not play the last move in {folder}"));
                }
            }
        }
        println!("In {folder}, try your own moves with `{NAME} run . 14` or play in the browser with `{NAME} play .`.");
    }
    Ok(())
}

pub const TIMEOUT_MS: i64 = 2000;
/// How much memory a test may use. For a program, the runtime finds out what the computer has.
const TEST_MEMORY: i64 = 1 << 30;
pub const MEMORY: i64 = 0;

impl Project {
    /// Runs each test that has no cached pass, prints the results, and returns whether all is well.
    fn test(&mut self, start: Instant, cached: bool, list: bool) -> bool {
        let (ok, text) = self.results(start, cached, list, bots::WORK);
        println!("{text}");
        ok
    }
    /// Runs the tests, and returns whether all is well and what there is to say.
    /// `work` is how much the bots may do that try to break the program's rules.
    pub fn results(&mut self, start: Instant, cached: bool, list: bool, work: i64) -> (bool, String) {
        self.results_with(start, cached, list, work, |_, _| {})
    }

    /// Play also needs the checked game and its call graph. Prepare the page
    /// while both are borrowed, then run recordings before reading assets.
    pub(crate) fn results_with(
        &mut self, start: Instant, cached: bool, list: bool, work: i64,
        page: impl FnOnce(&check::Program, &hash::Hashes),
    ) -> (bool, String) {
        let names = self.file_names();
        let mut out = String::new();
        let paths = self.replay_paths();
        let mut games = Ok(None);
        let prepare = |p: &check::Program, h: &hash::Hashes| {
            games = bots::Games::prepare(p, h, paths);
            page(p, h);
        };
        let ran = self.run_tests(start, cached, |t| t.uses != 0, TIMEOUT_MS, prepare, |t, failure| match failure {
            None if list => out += &format!("pass {}\n", t.name),
            None => {}
            Some(p) => out += &format!("FAIL {}\n  {}:{}: {}\n", t.name, names[p.file], p.line, p.text),
        });
        let ran = match ran {
            Ok(r) => r,
            Err(errors) => return (false, errors),
        };
        let tried = self.try_rules(games, work, cached, true);
        for (at, title, text) in &tried.failed {
            let at = at.map_or(String::new(), |(f, line)| format!("{}:{line}: ", names[f]));
            out += &format!("FAIL {title}\n  {at}{text}\n");
        }
        if tried.games > 0 {
            out += &format!("bots played {} game{}, {:.0} s in all\n", tried.games, if tried.games == 1 { "" } else { "s" }, tried.seconds);
        }
        let ms = |d: Duration| d.as_secs_f64() * 1e3;
        let [front, hashed, compiled, end] = ran.times;
        out += &format!(
            "{} failed, {} passed, {} cached. {:.1} ms (parse and check {:.1}, hash {:.1}, compile {} functions {:.1}, run {:.1})",
            ran.failed + tried.failed.len(),
            ran.passed + tried.passed,
            ran.cached + tried.cached,
            ms(start.elapsed()),
            ms(front),
            ms(hashed - front),
            ran.functions,
            ms(compiled - hashed),
            ms(end - compiled),
        );
        (ran.failed + tried.failed.len() == 0, out)
    }
    /// Runs each test without a cached pass, and tells `each` how it went. A test that
    /// reaches the real world has no cached pass, and runs only if `real` allows it.
    pub fn run_tests(
        &mut self,
        start: Instant,
        cached: bool,
        real: impl Fn(&Test) -> bool,
        timeout: i64,
        prepare: impl FnOnce(&check::Program, &hash::Hashes),
        mut each: impl FnMut(&Test, Option<Problem>),
    ) -> Result<Ran, String> {
        let mut result = None;
        self.checked(|p| {
            result = Some(self.checked_tests(p, start, real, timeout, prepare, |i, failure| each(p.tests[i].1, failure)));
        })?;
        let (ran, new) = result.unwrap();
        if !new.is_empty() {
            self.passed.extend(new);
            if cached {
                self.save_cache();
            }
        }
        Ok(ran)
    }

    /// The editor also needs the checked program for navigation. Use the very same
    /// check for tests, and identify failures by test index even if names coincide.
    pub(crate) fn checked_tests(
        &self,
        p: &check::Program,
        start: Instant,
        real: impl Fn(&Test) -> bool,
        timeout: i64,
        prepare: impl FnOnce(&check::Program, &hash::Hashes),
        mut each: impl FnMut(usize, Option<Problem>),
    ) -> (Ran, Vec<hash::Hash>) {
        let mut new = vec![];
        let mut ran = Ran::default();
        let names = &self.file_names();
        let front = start.elapsed();
        let h = hash::hash(p);
        prepare(p, &h);
        let pending: Vec<usize> = (0..p.tests.len())
            .filter(|&i| if p.tests[i].1.uses != 0 { real(p.tests[i].1) } else { !self.passed.contains(&h.tests[i]) })
            .collect();
        let funcs = reachable(&h.func_calls, pending.iter().flat_map(|&i| &h.test_calls[i]));
        let hashed = start.elapsed();
        let code = jit::profile::tests(p, &funcs, &pending);
        let compiled = start.elapsed();
        for (k, &i) in pending.iter().enumerate() {
            let (file, t) = p.tests[i];
            let (code, _) = code.as_ref().unwrap();
            match code.run_with_files(code.test(k), &t.fakes, timeout, TEST_MEMORY, names) {
                Outcome::Done(_, leaked) => {
                    // This can only be a mistake in the compiler.
                    assert_eq!(leaked, 0, "{} left {leaked} values in memory", t.name);
                    if t.uses == 0 {
                        new.push(h.tests[i]);
                    }
                    each(i, None);
                }
                Outcome::Failed(why, at) => {
                    ran.failed += 1;
                    let (file, line) = at.unwrap_or((file, t.line));
                    each(i, Some(Problem { file, line, text: why.to_string() }));
                }
            }
        }
        if let Some((c, timer)) = code {
            drop(timer);
            c.free();
        }
        ran.passed = pending.len() - ran.failed;
        ran.cached = p.tests.len() - pending.len();
        ran.functions = funcs.len() + pending.len();
        ran.times = [front, hashed, compiled, start.elapsed()];
        (ran, new)
    }
}

#[derive(Default)]
pub struct Ran {
    pub failed: usize,
    pub passed: usize,
    pub cached: usize,
    functions: usize,
    /// When each step was done: checking, hashing, compiling and running.
    times: [Duration; 4],
}

fn main_function(prog: &check::Program) -> Option<usize> {
    let i = entry(prog, "main").filter(|&i| {
        let s = &prog.signatures[i];
        s.params.is_empty() && matches!(s.ret, check::Ty::Unit | check::Ty::Int)
    });
    // Files that import can each have one.
    let several = prog.funcs.iter().filter(|(_, f)| f.name != 0 && prog.names.plain(f.name) == "main").count() > 1;
    if i.is_none() && several {
        println!("several files have a `function main()`. Say which one, as in `{NAME} run folder/file.{NAME}`");
    } else if i.is_none() {
        println!("this program has no `function main()`. It takes no parameters, and returns nothing or an int");
    }
    i
}

/// Returns the program's exit code.
fn run(p: &mut Project) -> i32 {
    let mut code = 1;
    let names = p.file_names();
    p.check(|prog| {
        let Some(i) = main_function(prog) else { return };
        let h = hash::hash(prog);
        let (jit, _timer) = jit::profile::compile(prog, &reachable(&h.func_calls, [i].iter()), &[], true);
        code = match jit.run_with_files(jit.func(i), &[], 0, MEMORY, &names) {
            Outcome::Done(n, leaked) => {
                assert_eq!(leaked, 0, "main left {leaked} values in memory");
                if prog.signatures[i].ret == check::Ty::Int { n as i32 } else { 0 }
            }
            Outcome::Failed(why, Some((f, line))) => {
                eprintln!("{}:{line}: {why}", names[f]);
                1
            }
            Outcome::Failed(why, None) => {
                eprintln!("{why}");
                1
            }
        };
    });
    code
}

const SHARED: [&str; 8] = ["-std=gnu11", "-w", "-fbracket-depth=100000", "-ffp-contract=off", "-fno-math-errno", "-fno-strict-aliasing", "-x", "c"];
/// CLANG can name another one than the system's.
fn clang_name() -> String {
    std::env::var("CLANG").unwrap_or("clang".into())
}
fn clang(args: &[&str], source: &Path) -> bool {
    start_clang(std::process::Command::new(clang_name()).args(SHARED).arg(source).args(args))
}
fn start_clang(c: &mut std::process::Command) -> bool {
    match objects::clang(c) {
        Ok(end) => end != objects::Clang::Failed,
        Err(e) => {
            println!("could not start {}, which this command needs: {e}", clang_name());
            false
        }
    }
}

/// Writes the C to a temporary file for as long as `f` runs.
fn with_source(code: &str, f: impl FnOnce(&Path) -> bool) -> bool {
    let path = std::env::temp_dir().join(format!("{NAME}-{}.c", std::process::id()));
    if let Err(e) = std::fs::write(&path, code) {
        println!("{}: {e}", path.display());
        return false;
    }
    let ok = f(&path);
    let _ = std::fs::remove_file(&path);
    ok
}

fn build(p: &mut Project, out: &str) -> bool {
    let mut ok = false;
    let names = p.file_names();
    p.check(|prog| {
        let Some(i) = main_function(prog) else { return };
        let h = hash::hash(prog);
        let funcs = reachable(&h.func_calls, [i].iter());
        let pieces = cgen::native(prog, &funcs, i, &names);
        let mut flags = vec!["-O3"];
        if cfg!(target_arch = "x86_64") {
            flags.push("-march=x86-64-v2");
        }
        let mut link = vec!["-o", out];
        if !cfg!(windows) {
            link.extend(["-pthread", "-lm"]);
        }
        if let [code] = &pieces[..] {
            ok = with_source(code, |c| clang(&[&flags[..], &link].concat(), c));
            return;
        }
        if !cfg!(windows) {
            flags.push("-pthread");
        }
        let program = clang_name();
        let flags = [&SHARED[..], &flags, &["-c"]].concat();
        ok = objects::temporary(|own| {
            objects::build(own, &program, &flags, &pieces, |files| start_clang(std::process::Command::new(&program).args(files).args(&link)))
        }).unwrap_or_else(|e| { println!("{e}"); false });
    });
    ok
}

#[path = "groups.rs"]
mod groups;
#[path = "direct.rs"]
mod direct;
use direct::Edit;
use std::rc::Rc;

pub(crate) struct Page {
    groups: cgen::Groups,
    game: Option<direct::GameCode>,
    edit: Edit,
    code: String,
    numbers: Vec<u64>,
    /// Whether it is made of HTML.
    pub app: bool,
    parts: web::Parts,
}

/// Only the last successful build in this play session. Compiler arguments
/// and environment are fixed for the session. Check for replaced tools too.
#[derive(Default)]
pub(crate) struct Wasm {
    pub(crate) groups: groups::Groups,
    base: Option<(blake3::Hash, direct::Symbols, Rc<direct::GameCode>)>,
    pending: Option<(Rc<direct::GameCode>, std::sync::mpsc::Receiver<Optimized>)>,
    optimized: bool,
    // A linker that refused a direct game may be replaced during play.
    rejected: Option<blake3::Hash>,
    linker: Option<(blake3::Hash, Option<PathBuf>)>,
    key: Option<blake3::Hash>,
    bytes: Vec<u8>,
    /// Where the page keeps the numbers, including their fingerprint.
    offset: usize,
}

// The running page may have changed any number of times by the time
// these objects finish. Keep the exact inputs to this link with it.
struct Optimized {
    symbols: direct::Symbols,
    bytes: Vec<u8>,
    offset: usize,
}

impl Wasm {
    fn prepare_link(&mut self, settings: Vec<u8>) {
        let Some((tool, symbols, game)) = &self.base else { return };
        let texts = symbols.texts.clone();
        let (tool, game) = (*tool, game.clone());
        let (send, receive) = std::sync::mpsc::channel();
        self.pending = Some((game, receive));
        let linker = self.linker.clone();
        self.groups.on_link(move |mut bytes| {
            let mut cache = Wasm { linker, ..Wasm::default() };
            if wasm_key(&mut cache, "", 0, &[]).map(|t| t.identity) != Some(tool) { return groups::trace("tools changed"); }
            let Some(mut symbols) = direct::Symbols::read(&mut bytes) else { return groups::trace("invalid symbols") };
            let Some(offset) = settings_offset(&bytes, &settings) else { return groups::trace("missing settings") };
            if wasmparser::validate(&bytes).is_err() { return groups::trace("invalid optimized game"); }
            symbols.texts = texts;
            let ready = Optimized { symbols, bytes, offset };
            if send.send(ready).is_ok() { groups::trace("ready"); }
        });
    }

    fn take_optimized(&mut self, next: &direct::GameCode, numbers: &[u64]) {
        let Some((old, receive)) = &self.pending else { return };
        // A test-only save must keep the running instance, including
        // its replay history. Leave the link for the next game edit.
        if self.base.as_ref().is_some_and(|(_, _, current)| current.as_ref() == next)
            && self.bytes[self.offset..].starts_with(&Page::settings(numbers)) {
            return;
        }
        let ready = match receive.try_recv() {
            Ok(ready) => ready,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => { self.pending = None; return; }
        };
        let old = old.clone();
        self.pending = None;
        let Some((_, symbols, game)) = &mut self.base else { return };
        *symbols = ready.symbols;
        *game = old;
        self.bytes = ready.bytes;
        self.offset = ready.offset;
        self.key = None;
        self.optimized = true;
    }
}

fn wasm_linker(linker: &Path) -> std::process::Command {
    let mut cmd = std::process::Command::new(linker);
    cmd.args(["--threads=1", "--no-entry", "-z", "stack-size=1048576"]);
    if std::env::var_os("KEEP_NAMES").is_none() { cmd.arg("--strip-all"); }
    cmd
}

fn tool_id(hash: &mut blake3::Hasher, tool: &Path) -> Option<PathBuf> {
    let file = tool.canonicalize().ok()?;
    let m = file.metadata().ok()?;
    let id = (&file, m.len(), m.modified().ok()?, crate::project::moved(&m));
    hash.update(format!("{id:?}").as_bytes());
    Some(file)
}

struct WasmKey {
    key: blake3::Hash,
    linker: PathBuf,
    identity: blake3::Hash,
    objects: blake3::Hash,
}

fn wasm_key(cache: &mut Wasm, code: &str, count: usize, flags: &[&str]) -> Option<WasmKey> {
    let mut hash = blake3::Hasher::new();
    let path = std::env::var_os("PATH")?;
    let find = |name: &str| {
        let file = Path::new(name);
        let name = if cfg!(windows) && file.extension().is_none() { file.with_extension("exe") } else { file.to_owned() };
        if name.components().count() > 1 {
            return name.is_file().then_some(name);
        }
        std::env::split_paths(&path).map(|dir| dir.join(&name)).find(|f| f.is_file())
    };
    let driver = find(&clang_name())?;
    let real = tool_id(&mut hash, &driver)?;
    hash.update(format!("{driver:?}{path:?}").as_bytes());
    // A wrapper or clang's own search paths can override a nearby linker.
    // Ask once per driver, but fingerprint the linker itself on every save.
    let id = hash.finalize();
    if cache.linker.as_ref().map(|p| p.0) != Some(id) {
        let answer = std::process::Command::new(&driver).args(["--target=wasm32", "-print-prog-name=wasm-ld"])
            .output().ok().filter(|o| o.status.success())
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .and_then(|s| find(s.trim()));
        cache.linker = Some((id, answer));
    }
    let name = if cfg!(windows) { "wasm-ld.exe" } else { "wasm-ld" };
    let linker = cache.linker.as_ref()?.1.clone().filter(|p| p.is_file())
        .or_else(|| [driver, real].into_iter().map(|p| p.with_file_name(name)).find(|p| p.is_file()))
        .or_else(|| find(name))?;
    // Invoke wasm-ld by this name even when it points to the multi-tool lld.
    tool_id(&mut hash, &linker)?;
    let identity = hash.finalize();
    hash.update(format!("{SHARED:?}{flags:?}").as_bytes());
    let objects = hash.finalize();
    hash.update(code.as_bytes());
    hash.update(&(count as u64).to_le_bytes());
    Some(WasmKey { key: hash.finalize(), linker, identity, objects })
}

// Accept only the complete initializer, and only if it occurs exactly once.
fn settings_offset(bytes: &[u8], array: &[u8]) -> Option<usize> {
    if array.is_empty() { return Some(0); }
    let mut matches = bytes.windows(array.len()).enumerate().filter(|(_, b)| *b == array);
    let (at, _) = matches.next()?;
    matches.next().is_none().then_some(at)
}

#[test]
fn ambiguous_settings_are_never_replaced() {
    assert_eq!(settings_offset(b"xyz", b"yz"), Some(1));
    assert_eq!(settings_offset(b"xyz", b"xyzz"), None);
    assert_eq!(settings_offset(b"xxx", b"xx"), None);
}

impl Page {
    // A fingerprint in the first four slots distinguishes these numbers
    // from any other data. WebAssembly stores each slot little endian.
    fn settings(numbers: &[u64]) -> Vec<u8> {
        if numbers.is_empty() { return vec![]; }
        let mut array = vec![0; blake3::OUT_LEN];
        array.extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
        let tag = blake3::hash(&array[blake3::OUT_LEN..]);
        array[..blake3::OUT_LEN].copy_from_slice(tag.as_bytes());
        array
    }

    pub(crate) fn new(prog: &check::Program, h: &hash::Hashes, names: &[String], inside: &[String], live: bool, cache: &mut Wasm) -> Result<Self, String> {
        Self::lower(prog, h, names, inside, live, cache, true)
    }

    fn lower(prog: &check::Program, h: &hash::Hashes, names: &[String], inside: &[String], live: bool, cache: &mut Wasm, allow_direct: bool) -> Result<Self, String> {
        let html = page::functions(prog);
        let app = html.is_some();
        let (roots, target) = match html {
            Some(p) => (vec![p.start, p.view, p.next], cgen::Target::Page(p)),
            None => {
                let g = web::functions(prog)?;
                ([g.start, g.update, g.draw].into_iter().chain(g.sound).collect(), cgen::Target::Web(g))
            }
        };
        let funcs = reachable(&h.func_calls, roots.iter());
        let mut numbers = vec![];
        let mut groups = cgen::Groups::default();
        let separate = allow_direct && live && !app && std::env::var_os("CLANG").is_none() && std::env::var_os("KEEP_NAMES").is_none();
        let tool = if separate { wasm_key(cache, "", 0, &[]).map(|t| t.identity) } else { None };
        // Without a linker there is no base to patch. Keep ordinary inlining.
        let separate = tool.is_some() && cache.rejected != tool;
        // A new small rule has no slot in this game. Let the normal
        // optimizer put it into its callers, which we compare on every save.
        let previous = cache.base.as_ref().filter(|(id, _, game)| Some(*id) == tool && game.same_entries(&roots, prog.single));
        let kernel = cgen::lower(prog, &funcs, &target, live.then_some(&mut numbers), |i, body| {
            // A recursive rule will need a slot anyway. Inlining one level
            // only on its first save would change the next identical build.
            separate && previous.is_none_or(|(_, symbols, _)| symbols.has_rule(i) || crate::opt::recursive(body, i))
        });
        let mut game = None;
        let mut edit = Edit::Clang(if app { "html" } else if !separate { "compiler options" } else { "no integer rules" });
        if let cgen::Target::Web(g) = &target {
            if separate && kernel.bodies.iter().any(|b| b.rule()) {
                groups.direct = true;
                groups.settings = !numbers.is_empty();
                let next = direct::GameCode::new(prog, inside, g, &kernel, numbers.len());
                cache.take_optimized(&next, &numbers);
                let result = cache.base.as_ref().ok_or("no base").and_then(|(previous, symbols, old)| {
                    if Some(*previous) != tool { return Err("tools"); }
                    symbols.patch(old, &next, &kernel, &cache.bytes)
                });
                edit = result.unwrap_or_else(Edit::Clang);
                game = Some(next);
            }
        }
        let (code, locs) = if !matches!(edit, Edit::Clang(_)) {
            (String::new(), kernel.locs)
        } else {
            cgen::pieces(prog, target, kernel, inside, live.then_some(&mut groups))
        };
        Ok(Self { groups, game, edit, code, numbers, app, parts: web::parts(prog, &locs, names, app) })
    }

    pub(crate) fn build(self, p: &Project, level: &str, live: bool, cache: &mut Wasm) -> Result<(String, web::Parts), String> {
        let direct = self.groups.direct;
        let rejected = cache.rejected;
        let result = self.link(&p.dir, level, live, cache);
        if !direct || result.is_ok() { return result; }

        // Retry from the program so even the attributes and extra exports
        // are gone. Only the ordinary build should report compiler errors.
        groups::trace("direct link failed, retrying ordinary page");
        let mut plain = None;
        p.checked(|prog| {
            plain = Some(Page::lower(prog, &hash::hash(prog), &p.file_names(), &p.inside(), live, cache, false));
        })?;
        let result = plain.unwrap()?.link(&p.dir, level, live, cache);
        // A failure of both builds says nothing about support for direct edits.
        if result.is_err() { cache.rejected = rejected; }
        result
    }

    fn link(mut self, dir: &Path, level: &str, live: bool, cache: &mut Wasm) -> Result<(String, web::Parts), String> {
        let flags = [level, "--target=wasm32", "-mbulk-memory", "-nostdlib"];
        let mut link = vec!["-Wl,--no-entry", "-Wl,-z,stack-size=1048576", if std::env::var_os("KEEP_NAMES").is_some() { "-g0" } else { "-Wl,--strip-all" }];
        if self.groups.direct { link.extend(["-mmutable-globals", "-Wl,--export=__stack_pointer"]); }
        link.push("-o");
        let tools = if live && matches!(self.edit, Edit::Clang(_)) { wasm_key(cache, &self.code, self.numbers.len(), &[&flags[..], &link].concat()) } else { None };
        let mut key = tools.as_ref().map(|t| t.key);
        let array = Self::settings(&self.numbers);
        let compile = matches!(self.edit, Edit::Clang(_)) && (key.is_none() || key != cache.key);
        if live && std::env::var_os("KOOB_LIVE_ROUTE").is_some() {
            if cache.optimized && !compile { eprintln!("base: optimized"); }
            match self.edit {
                Edit::Direct(_) => eprintln!("route: direct"),
                Edit::Clang(reason) if compile => eprintln!("route: clang {reason}"),
                _ if cache.bytes[cache.offset..cache.offset + array.len()] != array => eprintln!("route: numbers"),
                _ => eprintln!("route: same"),
            }
        }
        if let Edit::Direct(mut bytes) = self.edit {
            // Settings are in the data section, after the changing code.
            if !array.is_empty() {
                cache.offset = bytes.len() - (cache.bytes.len() - cache.offset);
                bytes[cache.offset..cache.offset + array.len()].copy_from_slice(&array);
            }
            cache.bytes = bytes;
            cache.key = None;
            cache.base.as_mut().unwrap().2 = Rc::new(self.game.unwrap());
        } else if compile {
            let end = self.code.len();
            if !array.is_empty() {
                let init = array.chunks_exact(8).map(|b| format!("{{.i={}ULL}},", u64::from_le_bytes(b.try_into().unwrap()))).collect::<String>();
                // Even in the piece that defines the array, clang must load the values.
                self.code.push_str(&format!("__attribute__((used)) const volatile Slot settings[] = {{{init}}};\n"));
            }
            let bytes = objects::temporary(|own| {
                let wasm = own.join("game.wasm");
                let ok = if !live && level == "-O3" && !self.app {
                    let program = clang_name();
                    let compile = [&SHARED[..], &flags, &["-c"]].concat();
                    objects::build(own, &program, &compile, std::slice::from_ref(&self.code), |files| {
                        start_clang(std::process::Command::new(&program).args(files).args(flags).args(&link).arg(&wasm))
                    })
                } else {
                    let linked = tools.as_ref().is_some_and(|tool| {
                        if std::env::var_os("CLANG").is_some() { return false; }
                        let (code, settings) = self.code.split_at(end);
                        cache.groups.build(tool.objects, self.groups.direct, self.groups.sources(code, settings), &tool.linker, &wasm)
                    });
                    let c = own.join("game.c");
                    if linked { true } else if std::fs::write(&c, &self.code).is_err() { false } else {
                        let mut cmd = std::process::Command::new(clang_name());
                        cmd.args(SHARED).arg(c).args(flags).args(&link).arg(&wasm);
                        if self.groups.direct {
                            let status = cmd.stderr(std::process::Stdio::null()).status().ok();
                            // A killed compiler never answered. Remember only the tools we tried.
                            if status.and_then(|s| s.code()) == Some(1) {
                                cache.rejected = tools.as_ref().map(|t| t.identity);
                            }
                            status.is_some_and(|s| s.success())
                        } else { start_clang(&mut cmd) }
                    }
                };
                if ok { std::fs::read(wasm).ok() } else { None }
            }).map_err(|e| e.to_string())?;
            match bytes {
                Some(mut bytes) => {
                    let mut base = self.game.and_then(|game| {
                        let mut symbols = direct::Symbols::read(&mut bytes)?;
                        symbols.texts = self.groups.texts.into();
                        Some((tools.as_ref()?.identity, symbols, Rc::new(game)))
                    });
                    let offset = settings_offset(&bytes, &array).unwrap_or_else(|| {
                        // The linked program already has the right numbers. If the
                        // linker laid them out differently, build again next time.
                        base = None;
                        key = None;
                        0
                    });
                    *cache = Wasm { base, key, bytes, offset, linker: cache.linker.take(), rejected: cache.rejected, groups: std::mem::take(&mut cache.groups), ..Wasm::default() };
                    cache.prepare_link(array);
                }
                _ => return Err(format!("clang could not build the page{}", if cfg!(target_os = "macos") { ". Apple's can't, so install llvm and lld with Homebrew, and put them first in PATH or their clang in CLANG" } else { "" })),
            }
        } else if !array.is_empty() {
            cache.bytes[cache.offset..cache.offset + array.len()].copy_from_slice(&array);
        }
        self.parts.wasm = web::base64(&cache.bytes);
        self.parts.pictures = web::pictures(dir);
        let page = if self.app { web::app(&self.parts, dir, live) } else { web::page(&self.parts, live) };
        Ok((page, self.parts))
    }
}

pub fn make_page(p: &mut Project, level: &str, live: bool) -> Result<(String, web::Parts), String> {
    let mut made = Err(String::new());
    p.checked(|prog| made = Page::new(prog, &hash::hash(prog), &p.file_names(), &p.inside(), live, &mut Wasm::default()))?;
    made?.build(p, level, live, &mut Wasm::default())
}

fn build_web(p: &mut Project, out: &str) -> bool {
    let saved = make_page(p, "-O3", false).and_then(|(page, _)| {
        std::fs::create_dir_all(out)
            .and_then(|_| std::fs::write(Path::new(out).join("index.html"), page))
            .map_err(|e| format!("{out}: {e}"))
    });
    if let Err(e) = &saved {
        println!("{e}");
    }
    saved.is_ok()
}

/// Calls `then` at the start, and after each save of the code or of what `also` looks at.
pub fn on_save<T: PartialEq>(p: &mut Project, also: impl Fn(&Path) -> T, mut then: impl FnMut(&mut Project, Instant)) -> std::io::Result<()> {
    use notify::{Config, EventKindMask, RecommendedWatcher, Watcher};
    let (tx, rx) = std::sync::mpsc::channel();
    // A refresh opens the files itself. Only a close after a write can mean another save.
    let config = Config::default().with_event_kinds(EventKindMask::CORE | EventKindMask::ACCESS_CLOSE);
    let mut w = RecommendedWatcher::new(tx, config).map_err(std::io::Error::other)?;
    // A single source file has a replays folder next to it.
    let dir = if p.dir.is_file() { p.dir.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new(".")) } else { &p.dir };
    // Events make saves fast. A periodic look also catches missing watches and moved links.
    let _ = w.watch(dir, notify::RecursiveMode::Recursive);
    let mut seen = None;
    let mut error = None;
    let mut outside = std::collections::HashSet::new();
    let mut replays = Default::default();
    loop {
        let start = Instant::now();
        let now = (p.replay_stamps(&mut replays), also(&p.dir));
        let read = p.refresh();
        for f in p.outside() {
            let dir = f.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf();
            if outside.insert(dir.clone()) {
                let _ = w.watch(&dir, notify::RecursiveMode::NonRecursive);
            }
        }
        let pause = start.elapsed().saturating_mul(100).clamp(Duration::from_millis(500), Duration::from_secs(2));
        match read {
            Ok(code) => {
                if error.take().is_some() || code || seen.as_ref() != Some(&now) {
                    seen = Some(now);
                    then(p, start);
                }
            }
            Err(e) => {
                let file = p.missed.as_ref().map(|path| (path.clone(), path.metadata().and_then(|m| crate::project::stamp(&m)).ok()));
                let key = (file, e.to_string());
                if error.as_ref() != Some(&key) {
                    println!("{e}");
                    error = Some(key);
                }
            }
        }
        match rx.recv_timeout(pause) {
            Ok(_) => {
                // Wait for the parts of one save, but not forever on a busy folder.
                let first = Instant::now();
                while first.elapsed() < Duration::from_millis(20) && rx.recv_timeout(Duration::from_millis(1)).is_ok() {}
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
        }
    }
}

pub fn main() {
    let start = Instant::now();
    let fail = |msg: &str| -> ! {
        eprintln!("{msg}");
        std::process::exit(2)
    };
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    // The command and the program, which `--profile` can be between.
    let named = 2 + args.get(1).is_some_and(|a| a == "--profile") as usize;
    let args = args.into_iter().enumerate().map(|(i, a)| a.into_string().unwrap_or_else(|a| {
        let at = std::str::from_utf8(a.as_encoded_bytes()).map_or_else(|e| e.valid_up_to(), |s| s.len()) + 1;
        let which = if i < named { format!("`{}`", a.to_string_lossy()) } else { format!("argument {}", i + 1 - named) };
        fail(&format!("{which} isn't text: byte {at} isn't UTF-8"))
    }));
    let args: Vec<String> = args.collect();
    if args == ["editor"] {
        return editor::serve();
    }
    const GUIDE: &str = include_str!("../GUIDE.md");
    if args.first().is_some_and(|cmd| cmd == "guide") {
        let word = match &args[1..] {
            [] => return print!("{GUIDE}"),
            [flag] if flag == "--short" => return print!("{AGENTS}"),
            [word] => word.to_ascii_lowercase(),
            _ => fail(USAGE),
        };
        let mut show = false;
        let mut found = false;
        for line in GUIDE.split_inclusive('\n') {
            if let Some(heading) = line.strip_prefix("## ") {
                show = heading.to_ascii_lowercase().contains(&word);
                found |= show;
            }
            if show { print!("{line}"); }
        }
        if !found { fail(&format!("no heading contains '{word}'. Try `{NAME} guide`")); }
        return;
    }
    if args.first().is_some_and(|cmd| cmd == "new") {
        return create(&args[1..]).unwrap_or_else(|e| fail(&e));
    }
    let [cmd, tail @ ..] = &args[..] else { fail(USAGE) };
    let profile = matches!(cmd.as_str(), "run" | "test") && tail.first().is_some_and(|a| a == "--profile");
    let [path, rest @ ..] = &tail[profile as usize..] else { fail(USAGE) };
    if profile && !cfg!(all(any(target_os = "linux", target_os = "macos"), any(target_arch = "x86_64", target_arch = "aarch64"))) {
        fail("--profile is not available on this system");
    }
    if !Path::new(path).exists() {
        fail(&format!("there is no file or folder {path}"));
    }
    if cmd == "map" {
        return crate::map::run(path, rest).unwrap_or_else(|e| fail(&e));
    }
    jit::init(rest);
    let flag = |f: &str| rest.iter().any(|a| a == f);
    let cached = !profile && !flag("--no-cache");
    let mut p = Project::open(path, cached);
    let refresh = |p: &mut Project| {
        if let Err(e) = p.refresh() {
            fail(&format!("{path}: {e}"));
        }
        if profile { jit::profile::enable(p.file_names()); }
    };
    let code = match (cmd.as_str(), rest) {
        ("check", []) => {
            refresh(&mut p);
            !p.check(|_| ()) as i32
        }
        ("watch", []) => match on_save(&mut p, |_| (), |p, start| { p.test(start, true, false); }) {
            Ok(()) => 0,
            Err(e) => fail(&format!("{path}: {e}")),
        },
        ("test", _) if rest.iter().all(|a| a == "--no-cache" || a == "--list") => {
            refresh(&mut p);
            !p.test(start, cached, flag("--list")) as i32
        }
        ("run", _) => {
            refresh(&mut p);
            run(&mut p)
        }
        ("build", [o, out]) if o == "-o" => {
            refresh(&mut p);
            !build(&mut p, out) as i32
        }
        ("web", [o, out]) if o == "-o" => {
            refresh(&mut p);
            !build_web(&mut p, out) as i32
        }
        ("play", []) => match live::play(&mut p) {
            Ok(()) => 0,
            Err(e) => fail(&e),
        },
        ("impact", [flag, base]) if flag == "--against" => {
            let mut old = Project::open(base, false);
            old.refresh().unwrap_or_else(|e| fail(&format!("{base}: {e}")));
            refresh(&mut p);
            let mut baseline = None;
            if crate::impact::report(&mut old, &mut baseline) == 0 {
                crate::impact::report(&mut p, &mut baseline)
            } else {
                2
            }
        }
        ("impact", []) => {
            let mut baseline = None;
            match on_save(&mut p, |_| (), |p, _| { crate::impact::report(p, &mut baseline); }) {
                Ok(()) => 0,
                Err(e) => fail(&format!("{path}: {e}")),
            }
        }
        ("drive", []) => {
            println!("{}", drive::HELP);
            0
        }
        ("drive", _) => {
            refresh(&mut p);
            let value = |f: &str| rest.iter().position(|a| a == f).map(|i| rest.get(i + 1).map_or("", |s| s));
            let number = |f: &str, other: f64| match value(f) {
                None => other,
                Some(v) => v.parse().ok().filter(|&n| n > 0.0).unwrap_or_else(|| fail(&format!("{f} needs a number"))),
            };
            let done = if value("--random").is_some() {
                drive::random(&mut p, number("--random", 1.0) as i64, number("--seconds", 60.0), value("--always"))
            } else {
                let text = if rest[0] == "-" { std::io::read_to_string(std::io::stdin()) } else { std::fs::read_to_string(&rest[0]) };
                drive::script(&mut p, &rest[0], &text.unwrap_or_else(|e| fail(&format!("{}: {e}", rest[0]))))
            };
            match done {
                Ok(ok) => !ok as i32,
                Err(e) => {
                    println!("{e}");
                    1
                }
            }
        }
        _ => fail(USAGE),
    };
    std::process::exit(code);
}
