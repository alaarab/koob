//! `drive`: plays a game without a window. A short script says what the player does, what has
//! to be true, and what to show or to save as a picture. It becomes two more source files of
//! the program, so its expressions can use everything that the game defines, and a mistake
//! or a failure in one is reported at its line of the script.
use crate::bots::{self, Game, STEPS};
use crate::check::Program;
use crate::jit::{self, Outcome};
use crate::picture::{Canvas, Draw};
use crate::replay::{Schema, Trace};
use crate::project::{entry, reachable, Project};
use crate::syntax::{Names, MADE, RULE};
use crate::{hash, page, web, NAME};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::c_char;
use std::fmt::Write;
use std::path::Path;
use std::sync::Mutex;

pub const HELP: &str = "\
A script has one command on each line, and can start a line with the time in seconds:

  0    hold W Right          until `release`. Keys: A to Z, 0 to 9, Space, Left, Right, Up, Down
  1.5  release W
  2    press Space           for a tenth of a second
  2    touch 400 300         a finger or the mouse goes down, and stays until `lift`
  2.5  move 420 310
  3    lift                  `second touch`, `second move` and `second lift` are for another finger
  3    show world.score, world.ship
  3    expect world.score > 2
       always world.score >= 0         from here on, after each step
       every 1 show world.score        from here on
       until world.score > 9           plays until this is true, for at most a minute
  +0.5 picture after.png     half a second later
       set world.score = 100           changes the game
  0    input { x: 1 }        all of the input at once, for games with a type of their own for it
       random 7              random input from here on, always the same for the same number
       chance 7              the same for what the game itself does with chance. This comes first

`world` is the game's state. A line without a time happens right after the one before it.
A game takes 60 steps in each second.";

#[repr(C)]
pub struct Played {
    pub game: i64,
    pub step: i64,
    all_steps: i64,
    nanoseconds: i64,
    slowest: i64,
}
extern "C" {
    static mut jit_played: Played;
    static mut jit_picture: Option<extern "C" fn(*const c_char, i64, *const Draw, i64)>;
}

struct Error(usize, String);

/// One generated entry, with the first script line for each implicit call.
/// Expressions in the script already have their own line numbers.
#[derive(Default)]
pub(crate) struct ScriptEntry {
    name: String,
    preceding: u32,
    pub start: u32,
    pub step: Option<u32>,
    pub draw: Option<u32>,
}

#[derive(Default)]
struct Writer {
    entry: ScriptEntry,
    /// Keep each script's line functions private to its entry point.
    prefix: String,
    /// The functions, on the same lines as in the script, and what calls them.
    lines: Vec<String>,
    main: String,
    /// What happens after each step.
    after: String,
    /// Code to record the state after each change, only for impact.
    sample: String,
    keys: BTreeSet<String>,
    /// The latest press of each temporary key. Its release time is known only at run time after `until`.
    pressed: BTreeMap<String, usize>,
    random: bool,
    game: i64,
    /// The line of the first command.
    first: usize,
    /// The code for a step, the code that ends a tap after it, and the input's type.
    update: String,
    held: String,
    input: String,
    draws: bool,
    /// Whether the code so far has an `input`. If it is of the game's own type, then only once the script says one.
    has_input: bool,
    /// The time so far, if no `until` made it unknown.
    now: Option<i64>,
}

impl Writer {
    fn down(&self, key: &str) -> String {
        if self.keys.contains(key) {
            "true".into()
        } else if let Some(line) = self.pressed.get(key) {
            format!("step < up{line}")
        } else {
            "false".into()
        }
    }
    /// Held keys and presses that haven't expired yet, including both ways to steer.
    fn key_state(&self) -> String {
        let mut out = String::new();
        for (arrow, letter) in [("Left", "A"), ("Right", "D"), ("Up", "W"), ("Down", "S")] {
            write!(out, "input.{} = {} || {}; ", arrow.to_lowercase(), self.down(arrow), self.down(letter)).unwrap();
        }
        write!(out, "input.fire = {}; ", self.down("Space")).unwrap();
        for (field, from, to) in [("letters", b'A', b'Z'), ("digits", b'0', b'9')] {
            let mut bits = 0;
            let mut extra = String::new();
            for k in from..=to {
                let key = (k as char).to_string();
                let bit = 1 << (k - from);
                if self.keys.contains(&key) {
                    bits |= bit;
                } else if let Some(line) = self.pressed.get(&key) {
                    write!(extra, " | (step < up{line} ? {bit} : 0)").unwrap();
                }
            }
            write!(out, "input.{field} = {bits}{extra}; ").unwrap();
        }
        out
    }
    fn write_keys(&mut self) {
        let state = self.key_state();
        self.main += &state;
    }
    fn keys(&self, names: &str) -> Result<Vec<String>, String> {
        let mut out = vec![];
        for n in names.split([' ', ',']).filter(|n| !n.is_empty()) {
            let upper = n.to_ascii_uppercase();
            let known = ["Space", "Left", "Right", "Up", "Down"].iter().find(|k| k.eq_ignore_ascii_case(n));
            out.push(match known {
                Some(k) => k.to_string(),
                None if upper.len() == 1 && upper.chars().all(|c| c.is_ascii_alphanumeric()) => upper,
                None => return Err(format!("there is no key `{n}`. Keys are A to Z, 0 to 9, Space, Left, Right, Up and Down")),
            });
        }
        if out.is_empty() { Err("which key?".into()) } else { Ok(out) }
    }
    fn play_to(&mut self, step: &str) -> Result<(), String> {
        if !self.has_input {
            return Err(format!("begin with what the player does, as in `0 input ...`, which takes the game's {}", self.input));
        }
        self.entry.step.get_or_insert((self.lines.len() - 1) as u32);
        let random = if self.random { format!("input = {MADE}.random(input, step, {}); ", self.game) } else { String::new() };
        let after = &self.after;
        let mut release = String::new();
        if !self.pressed.is_empty() {
            let times: BTreeSet<_> = self.pressed.values().collect();
            let when = times.iter().map(|line| format!("step == up{line}")).collect::<Vec<_>>().join(" || ");
            release = format!("if ({when}) {{ {} }}; ", self.key_state());
        }
        writeln!(self.main, "while (step < {step}) {{ {random}before = world; {}; step++; Play.step(); {}{}{release}broken = {MADE}.rules(before, world); if (broken > 0) return broken; {after}}}", self.update, self.sample, self.held).unwrap();
        Ok(())
    }
    fn function(&mut self, line: usize, kind: &str, params: &str, returns: &str, body: &str) {
        self.lines[line] = format!("function {MADE}.{}{}{line}({params}){returns} {{ {body} }}", self.prefix, kind.to_lowercase());
    }

    fn command(&mut self, line: usize, text: &str, world: &str) -> Result<(), String> {
        let (word, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let rest = rest.trim();
        let needs = |what: &str| if rest.is_empty() { Err(format!("`{word}` needs {what}")) } else { Ok(()) };
        let own = format!("world: {world}");
        let prefix = self.prefix.clone();
        // What a script shows can be called `at` too.
        let at = Names::written("at");
        if matches!(word, "draw" | "picture") {
            self.entry.draw.get_or_insert(line as u32);
        }
        match word {
            "hold" | "press" => {
                let names = self.keys(rest)?;
                if names.iter().any(|k| k == "Space") {
                    writeln!(self.main, "if (!({})) input.fired = true", self.down("Space")).unwrap();
                }
                if word == "press" {
                    writeln!(self.main, "const up{line} = step + 6").unwrap();
                    for k in names {
                        if !self.keys.contains(&k) {
                            self.pressed.insert(k, line);
                        }
                    }
                } else {
                    for k in names {
                        self.pressed.remove(&k);
                        self.keys.insert(k);
                    }
                }
                self.write_keys();
            }
            "release" => {
                for k in self.keys(rest)? {
                    if !self.keys.remove(&k) && self.pressed.remove(&k).is_none() {
                        return Err(format!("{k} isn't down"));
                    }
                }
                self.write_keys();
            }
            "touch" | "move" | "lift" => self.finger("input", word, rest)?,
            "second" => {
                let (word, rest) = rest.split_once(' ').unwrap_or((rest, ""));
                if !matches!(word, "touch" | "move" | "lift") {
                    return Err("this is `second touch X Y`, `second move X Y` or `second lift`".into());
                }
                self.finger("input.second", word, rest.trim())?
            }
            "show" => {
                needs("something to show, such as `world`")?;
                self.function(line, "Show", &format!("{own}, {at}: string"), " uses Console", &format!("console.log({at}, {rest})"));
                writeln!(self.main, "{MADE}.{prefix}show{line}(world, {MADE}.time(step))").unwrap();
            }
            "every" => {
                let (time, what) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                let steps = seconds(time).map(|s| (s * STEPS).round()).filter(|&s| s >= 1.0).ok_or("this is `every SECONDS show ...`")?;
                let what = what.trim().strip_prefix("show ").ok_or("this is `every SECONDS show ...`")?;
                self.function(line, "Show", &format!("{own}, {at}: string"), " uses Console", &format!("console.log({at}, {what})"));
                self.after += &format!("if (step % {steps} == 0) {{ {MADE}.{prefix}show{line}(world, {MADE}.time(step)) }}; ");
            }
            "expect" | "always" => {
                needs("something that has to be true")?;
                self.function(line, "Check", &own, "", &format!("expect({rest})"));
                writeln!(self.main, "{MADE}.{prefix}check{line}(world)").unwrap();
                if word == "always" {
                    self.after += &format!("{MADE}.{prefix}check{line}(world); ");
                }
            }
            "until" => {
                needs("something that becomes true")?;
                self.function(line, "Until", &own, ": boolean", &format!("return {rest}"));
                writeln!(self.main, "const last{line} = step + 3600").unwrap();
                writeln!(self.main, "while (!{MADE}.{prefix}until{line}(world)) {{").unwrap();
                writeln!(self.main, "if (step == last{line}) {MADE}.{prefix}never{line}(world)").unwrap();
                self.lines[line] += &format!(" function {MADE}.{prefix}never{line}({own}) {{ expect({rest}) }}");
                writeln!(self.main, "const next{line} = step + 1").unwrap();
                self.play_to(&format!("next{line}"))?;
                self.main += "}\n";
                self.now = None;
            }
            "set" => {
                needs("a change, such as `world.score = 10`")?;
                self.function(line, "Set", &own, &format!(": {world}"), &format!("{rest}; return world"));
                writeln!(self.main, "world = {MADE}.{prefix}set{line}(world); {}", self.sample).unwrap();
            }
            "input" => {
                needs("what the player does, as a value of the type that the game takes")?;
                self.pressed.clear();
                if !self.has_input {
                    self.main += "let ";
                    self.has_input = true;
                }
                self.function(line, "Input", &own, &format!(": {}", self.input.clone()), &format!("return {rest}"));
                writeln!(self.main, "input = {MADE}.{prefix}input{line}(world)").unwrap();
            }
            "draw" | "picture" if !self.draws => return Err("this game has no `function draw(world: ...) uses Canvas`".into()),
            "draw" => writeln!(self.main, "draw(world)").unwrap(),
            "picture" => {
                needs("the name of a file, such as `now.png`")?;
                if !rest.ends_with(".png") {
                    return Err("a picture's name has to end in .png".into());
                }
                if self.sample.is_empty() {
                    writeln!(self.main, "Play.record(); draw(world); Play.picture({:?})", rest).unwrap();
                } else {
                    // Compare the simulation without replacing the user's pictures on each save.
                    writeln!(self.main, "draw(world)").unwrap();
                }
            }
            "random" => {
                self.game = rest.parse().map_err(|_| "this is `random NUMBER`, and each number gives other input")?;
                self.pressed.clear();
                self.random = true;
            }
            "chance" => {
                // `translate` has already used it.
                rest.parse::<i64>().map_err(|_| "this is `chance NUMBER`, and with each number the game does something else")?;
                if line != self.first {
                    return Err("`chance` has to be the first command".into());
                }
            }
            _ => return Err(format!("there is no command `{word}`. `{NAME} drive` lists them")),
        }
        Ok(())
    }
    fn finger(&mut self, to: &str, word: &str, rest: &str) -> Result<(), String> {
        if word == "lift" {
            writeln!(self.main, "{to}.touching = false").unwrap();
            return Ok(());
        }
        let at: Vec<f64> = rest.split([' ', ',']).filter(|s| !s.is_empty()).filter_map(|s| s.parse().ok()).collect();
        let [x, y] = at[..] else { return Err(format!("this is `{word} X Y`")) };
        writeln!(self.main, "{to}.x = {x:?}; {to}.y = {y:?}").unwrap();
        if word == "touch" {
            writeln!(self.main, "{to}.touching = true; {to}.tapped = true").unwrap();
        }
        Ok(())
    }
}

fn seconds(s: &str) -> Option<f64> {
    s.strip_suffix('s').unwrap_or(s).parse().ok().filter(|&s: &f64| (0.0..1e7).contains(&s))
}

/// Writes the script as code: functions that keep its line numbers, and the game's loop.
fn translate(script: &str, game: &Game, track: bool, prefix: &str) -> Result<(String, String, ScriptEntry), Error> {
    // Only code that the compiler writes has such names.
    if let Some(i) = script.lines().position(|l| l.contains(Names::TAG)) {
        return Err(Error(i + 1, "unexpected character".into()));
    }
    let mut w = Writer { prefix: prefix.into(), update: game.update(), held: game.held().into(), input: game.input.clone(), draws: game.draws, ..Writer::default() };
    if track {
        w.sample = format!("{MADE}.sample(0, [world]); ");
        if game.result {
            w.sample += &format!("{MADE}.sample(1, [result(world)]); ");
        }
        if game.draws {
            w.sample += "Play.record(); draw(world); Play.picture(\"\"); ";
        }
    }
    w.now = Some(0);
    if game.keys {
        w.main += &format!("let input = {}()\n", Names::written("noInput"));
        w.has_input = true;
    }
    let world = &game.world;
    w.lines.push(String::new());
    // Random input from the start also changes what the game itself does with chance.
    // `always` may stand in front of `chance`, because it does nothing yet.
    let commands = script.lines().enumerate().map(|(i, l)| {
        let l = l.trim();
        let (word, rest) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
        (i + 1, if seconds(word) == Some(0.0) { rest.trim() } else { l })
    }).filter(|(_, l)| !l.is_empty() && !l.starts_with('#'));
    let number = |l: &str, word: &str| l.strip_prefix(word).filter(|n| n.starts_with(char::is_whitespace)).and_then(|n| n.trim().parse::<i64>().ok());
    let first = commands.clone().next().and_then(|(_, l)| number(l, "random"));
    let chance = commands.clone().find(|(_, l)| l.split_whitespace().next() != Some("always"));
    w.first = chance.map_or(0, |c| c.0);
    let seed = first.or(chance.and_then(|(_, l)| number(l, "chance"))).unwrap_or(0);
    for (i, text) in script.lines().enumerate() {
        let line = i + 1;
        w.lines.push(String::new());
        let text = text.trim();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        if w.entry.start == 0 {
            w.entry.start = line as u32;
        }
        let (word, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let (later, time) = word.strip_prefix('+').map_or((false, word), |t| (true, t));
        let mut text = text;
        if let Some(t) = seconds(time) {
            let step = (t * STEPS).round() as i64;
            if later {
                if step > 0 {
                    writeln!(w.main, "const to{line} = step + {step}").unwrap();
                    w.play_to(&format!("to{line}")).map_err(|e| Error(line, e))?;
                }
                w.now = w.now.map(|n| n + step);
            } else {
                match w.now {
                    Some(n) if n > step => return Err(Error(line, format!("it is already {} s", n as f64 / STEPS))),
                    None => return Err(Error(line, "nobody knows what time it is after `until`. Write how much later this is, as in `+0.5`".into())),
                    _ => {}
                }
                if w.now != Some(step) {
                    w.play_to(&step.to_string()).map_err(|e| Error(line, e))?;
                }
                w.now = Some(step);
            }
            text = rest.trim();
            if text.is_empty() {
                continue;
            }
        }
        w.command(line, text, world).map_err(|e| Error(line, e))?;
    }
    let main = format!(
        "function {MADE}.{prefix}main(): int uses Console, Canvas, Clock, Random {{
Play.game({seed})
let world = start()
{}let before = world
let broken = {MADE}.begins(world)
if (broken > 0) return broken
let step = 0
{}return 0\n}}\n",
        w.sample, w.main
    );
    if w.entry.start == 0 {
        return Err(Error(1, "empty recording. Use `0` to test just the start".into()));
    }
    if script.lines().next() == Some("# recording") && !script.lines().any(|line| line == "# end recording") {
        return Err(Error(1, "the recording was cut off before `# end recording`".into()));
    }
    w.entry.name = format!("{MADE}.{prefix}main");
    Ok((w.lines[1..].join("\n") + "\n", main, w.entry))
}

static CANVAS: Mutex<Option<Canvas>> = Mutex::new(None);
extern "C" fn save_picture(path: *const c_char, len: i64, draws: *const Draw, n: i64) {
    let path = unsafe { std::slice::from_raw_parts(path as *const u8, len as usize) };
    let path = String::from_utf8_lossy(path).into_owned();
    let draws = if n == 0 { &[] } else { unsafe { std::slice::from_raw_parts(draws, n as usize) } };
    match CANVAS.lock().unwrap().as_mut().unwrap().save(draws, Path::new(&path)) {
        Ok(()) => println!("saved {path}"),
        Err(e) => {
            println!("{e}");
            std::process::exit(1);
        }
    }
}

/// Type-check all script expressions and loops together. Map can stop here.
pub(crate) fn checked_scripts(
    p: &mut Project, game: &Game, scripts: &[(&str, &str)], track: bool,
    then: impl FnOnce(&Program, u32, &[ScriptEntry]),
) -> Result<(), String> {
    let mut main = if game.keys { game.helpers() } else { String::new() };
    main += &game.checks();
    writeln!(main, "function {MADE}.time(step: int): string {{ return `${{(step / {STEPS}).{}(2)}} s ` }}", Names::written("toFixed")).unwrap();
    let shared_lines = main.lines().count() as u32;
    let mut preceding = 0;
    let mut files = Vec::new();
    let mut entries = Vec::new();
    for (i, &(name, text)) in scripts.iter().enumerate() {
        let prefix = if i == 0 { String::new() } else { format!("r{i}_") };
        let (functions, body, mut entry) = translate(text, game, track, &prefix).map_err(|Error(line, e)| format!("{name}:{line}: {e}"))?;
        files.push((name, functions));
        entry.preceding = preceding;
        entries.push(entry);
        preceding += body.lines().count() as u32;
        main += &body;
    }
    let lines: Vec<_> = files.iter().map(|(name, text)| (*name, text.as_str())).collect();
    p.with(&lines, &[("the script", &main)], |p| p.checked(|prog| then(prog, shared_lines, &entries)))
}

/// Compile the game and its helpers once. Each script has its own source file
/// for diagnostics and a separate entry so the heap, seed and timer start fresh.
fn play(
    p: &mut Project, game: &Game, scripts: &[(&str, &str)], timeout_ms: i64, track: bool,
    mut each: impl FnMut(usize, Outcome, Option<Result<Trace, String>>) -> bool,
) -> Result<bool, String> {
    let first = p.file_names().len() - page::FILES.len();
    let driver = first + scripts.len();
    let mut complete = true;
    let dir = if p.dir.is_dir() { p.dir.clone() } else { p.dir.parent().unwrap().to_path_buf() };
    checked_scripts(p, game, scripts, track, |prog, shared_lines, entries| {
        let (width, height) = web::size(prog);
        unsafe { jit_picture = Some(save_picture) };
        let roots: Vec<_> = entries.iter().map(|e| entry(prog, &e.name).unwrap()).collect();
        let h = hash::hash(prog);
        let code = jit::compile(prog, &reachable(&h.func_calls, roots.iter()), &[], true, None);
        let schema = track.then(|| Schema::new(prog));
        for (i, root) in roots.into_iter().enumerate() {
            // A picture may have changed on disk during the previous recording.
            *CANVAS.lock().unwrap() = Some(Canvas::new(width, height, &dir));
            let run = || code.run(code.func(root), &[(0, 0), (1, 0)], timeout_ms, crate::cli::MEMORY);
            let (mut result, trace) = match &schema {
                Some(schema) => {
                    let (r, t) = Trace::run(schema.clone(), run);
                    (r, Some(t))
                }
                None => (run(), None),
            };
            // A single replay has one script file followed by one driver.
            // Report traps in generated code at the same place in either mode.
            if let Outcome::Failed(_, Some((file, line))) = &mut result {
                if *file == driver && *line > shared_lines + entries[i].preceding {
                    *line -= entries[i].preceding;
                }
                if *file == first + i {
                    *file = first;
                } else if *file >= driver {
                    *file -= scripts.len() - 1;
                }
            }
            if !each(i, result, trace) {
                complete = false;
                break;
            }
        }
        code.free();
    })?;
    Ok(complete)
}

pub(crate) fn game(p: &Project) -> Result<Game, String> {
    let mut out = Err(String::new());
    p.checked(|prog: &Program| out = Game::of(prog))?;
    out
}

pub fn played() -> Played {
    unsafe { (&raw const jit_played).read() }
}

/// What went wrong while a script played, and where.
type Wrong = (Option<(usize, u32)>, String);

fn outcome(game: &Game, names: &[String], name: &str, r: Outcome) -> Result<(), Wrong> {
    let after = format!(", after {:.2} s of the game", played().step as f64 / STEPS);
    match r {
        Outcome::Done(0, _) => Ok(()),
        Outcome::Done(n, _) => {
            let r = &game.rules[n as usize - 1];
            Err((Some((r.file, r.line)), format!("never \"{}\", but this was true{after}", r.title)))
        }
        // The script comes after the program's own files.
        Outcome::Failed(why, Some((f, line))) if f == names.len() - page::FILES.len() => Err((None, format!("{name}:{line}: {why}{after}"))),
        Outcome::Failed(why, at) => Err((at.filter(|a| a.0 < names.len()), why + &after)),
    }
}

fn run(p: &mut Project, game: &Game, name: &str, text: &str, timeout_ms: i64) -> Result<(), Wrong> {
    let names = p.file_names();
    let mut result = Ok(());
    play(p, game, &[(name, text)], timeout_ms, false, |_, r, _| {
        result = outcome(game, &names, name, r);
        true
    }).map_err(|e| (None, e))?;
    result
}

/// Whether a script that nobody has seen yet runs, and something goes wrong in it.
pub fn shows(p: &mut Project, game: &Game, text: &str) -> bool {
    let mut failed = false;
    play(p, game, &[("the replay", text)], crate::cli::TIMEOUT_MS, false, |_, r, _| {
        failed = !matches!(r, Outcome::Done(0, _));
        true
    }).is_ok() && failed
}

/// Read each trace before the next game reuses its buffer. A bad script
/// shouldn't prevent its neighbours from running or change their diagnostics.
pub(crate) fn samples(
    p: &mut Project, game: &Game, scripts: &[(&str, &str)],
    each: &mut impl FnMut(Option<Trace>, Result<(), String>) -> bool,
) -> bool {
    let names = p.file_names();
    batch(p, game, scripts, true, &mut |trace, result| {
        let trace = match trace.transpose() {
            Ok(trace) => trace,
            Err(e) => return each(None, Err(e)),
        };
        let result = result.map_err(|(at, e)| match at {
            Some((file, line)) => format!("{}:{line}: {e}", names[file]),
            None => e,
        });
        // A later assertion can fail long after the states first diverged.
        each(trace, result)
    })
}

/// Split only on a compilation error, before any of the scripts has run.
/// A failed expectation is a result just like a pass.
fn batch(
    p: &mut Project, game: &Game, scripts: &[(&str, &str)], track: bool,
    each: &mut impl FnMut(Option<Result<Trace, String>>, Result<(), Wrong>) -> bool,
) -> bool {
    let names = p.file_names();
    let ran = play(p, game, scripts, crate::cli::TIMEOUT_MS, track, |i, r, trace| {
        let name = scripts[i].0;
        let trace = trace.map(|t| t.map_err(|e| format!("{name}: {e}")));
        each(trace, outcome(game, &names, name, r))
    });
    match ran {
        Ok(complete) => complete,
        Err(e) if scripts.len() == 1 => each(None, Err((None, e))),
        Err(_) => {
            let (left, right) = scripts.split_at(scripts.len() / 2);
            batch(p, game, left, track, each) && batch(p, game, right, track, each)
        }
    }
}

pub(crate) fn replays(p: &mut Project, game: &Game, scripts: &[(&str, &str)], each: &mut impl FnMut(Result<(), Wrong>)) {
    batch(p, game, scripts, false, &mut |_, result| {
        each(result);
        true
    });
}

pub fn script(p: &mut Project, name: &str, text: &str) -> Result<bool, String> {
    let game = game(p)?;
    let r = run(p, &game, name, text, 0);
    match &r {
        Ok(()) => {
            let Played { all_steps, nanoseconds, slowest, .. } = played();
            println!("ok, played {:.1} s in {:.1} ms. The slowest step took {:.3} ms", all_steps as f64 / STEPS, nanoseconds as f64 / 1e6, slowest as f64 / 1e6);
        }
        Err((Some((f, line)), e)) => println!("{}:{line}: {e}", p.file_names()[*f]),
        Err((None, e)) => println!("{e}"),
    }
    Ok(r.is_ok())
}

/// Lets bots play many games, to find one that fails or breaks a rule.
pub fn random(p: &mut Project, games: i64, seconds: f64, always: Option<&str>) -> Result<bool, String> {
    let mut game = game(p)?;
    let mut code = String::new();
    if let Some(a) = always {
        if a.contains(Names::TAG) {
            return Err("unexpected character in this condition".into());
        }
        code = format!("function {RULE}always(world: {}): boolean {{ return !({a}) }}\n", game.world);
        game.always(a, p.file_names().len() - page::FILES.len());
    }
    let start = std::time::Instant::now();
    let s = bots::search(p, &game, &[("--always", &code)], games, seconds, i64::MAX / 4)?;
    println!("{} game{}, {:.0} s of play, in {:.0} ms", s.games, if s.games == 1 { "" } else { "s" }, s.seconds, start.elapsed().as_secs_f64() * 1e3);
    let Some(f) = s.found else { return Ok(true) };
    let names = p.file_names();
    let at = f.at.filter(|a| a.0 < names.len() - page::FILES.len()).map_or(String::new(), |(f, line)| format!("{}:{line}: ", names[f]));
    let always = always.map_or(String::new(), |a| format!("always {a}\n"));
    println!("FAIL {}\n  {at}{}", f.title, f.text);
    if let Some(script) = f.script {
        println!("To see it again, play this script:\n{always}{script}");
    }
    Ok(false)
}
