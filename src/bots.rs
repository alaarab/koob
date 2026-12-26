//! Rules that a game can never break. `never("a score below 0", (w: World) => w.score < 0)` is
//! checked after each step while bots play many games. When one breaks a rule, this looks for
//! the shortest and simplest input that still does, and writes it as a script for `drive`.
//! The script is saved in `replays`, and played again with the tests from then on.
use crate::check::{Global, Program, Ty};
use crate::drive;
use crate::hash::{self, Hash};
use crate::project::{entry, Project};
use crate::script::{Script, Value};
use crate::syntax::{Names, RULE};
use crate::{web, NAME};
use std::fmt::Write;
use std::path::PathBuf;

pub const STEPS: f64 = 60.0;
/// Where the scripts are, next to the code, and what their names end in.
const FOLDER: &str = "replays";
const END: &str = "play";

/// How much `test` lets the bots do, in calls and rounds of loops, so that it's the same on
/// every machine. It is about half a second. While someone types, it is a tenth of that.
pub const WORK: i64 = 100_000_000;
/// How much finding a simpler input may take, on top of that.
const SIMPLER: i64 = 300_000_000;
/// A step that takes longer than this never ends.
const LONGEST: i64 = 50_000_000;
const GAMES: i64 = 1000;

pub struct Rule {
    pub title: String,
    pub file: usize,
    pub line: u32,
    /// The name of its function.
    func: String,
    /// Whether it also looks at the state before the step.
    pub before: bool,
}

/// How the program's game works. Its state and its input can be of any type.
pub struct Game {
    pub world: String,
    pub input: String,
    /// Whether that is the library's `Input`, with keys and fingers.
    pub keys: bool,
    /// `update` or `step`, and whether it takes the time that a step lasts.
    step: &'static str,
    /// Whether it changes the state itself: `ref world: World`.
    changes: bool,
    seconds: bool,
    /// The file and the line of that function.
    at: (usize, u32),
    pub size: (f32, f32),
    pub draws: bool,
    /// Whether there is a `bot`, and whether it takes a number for chance.
    bot: Option<bool>,
    /// Parts of the input that are numbers or truth values, and which of these it is.
    parts: Vec<(String, Ty)>,
    /// The first fields of the input.
    fields: Vec<String>,
    pub rules: Vec<Rule>,
    own_no_input: bool,
    /// Covers all that the rules and the bots can reach.
    hash: Hash,
}

impl Game {
    pub fn of(p: &Program) -> Result<Game, String> {
        let start = entry(p, "start").ok_or("a game needs a function `start`, which returns its first state")?;
        let world = p.signatures[start].ret;
        let show = p.show(world);
        if !p.signatures[start].params.is_empty() || p.funcs[start].1.uses != 0 || world == Ty::Unit {
            return Err("`start` takes no parameters, has no side effects, and returns the game's first state".into());
        }
        let types = |f: usize| p.signatures[f].params.iter().map(|q| q.1).collect::<Vec<_>>();
        let step = ["update", "step"].into_iter().find_map(|n| Some((n, entry(p, n)?)));
        let (step, func) = step.ok_or(format!("a game needs a function `update` or `step`, which takes a {show} and an input, and returns the next {show}"))?;
        let (input, seconds) = match types(func)[..] {
            [w, input] if w == world => (input, false),
            [w, input, Ty::Float] if w == world => (input, true),
            _ => return Err(format!("`{step}` has to take a {show}, an input, and maybe the seconds that a step lasts")),
        };
        let changes = p.signatures[func].refs == [0];
        if p.signatures[func].gives() != Some(world) || p.signatures[func].refs.contains(&1) || p.funcs[func].1.uses != 0 {
            return Err(format!("`{step}` has to return a {show}, and can't have side effects"));
        }
        let keys = match p.names.find("Input").and_then(|n| p.by_name.get(&n)) {
            Some(&Global::Struct(i)) => input == Ty::Struct(i),
            _ => false,
        };
        let bot = match entry(p, "bot") {
            Some(f) if p.signatures[f].gives() == Some(input) && p.signatures[f].refs.is_empty() && p.funcs[f].1.uses == 0 => match types(f)[..] {
                [w] if w == world => Some(false),
                [w, Ty::Int] if w == world => Some(true),
                _ => None,
            },
            _ => None,
        };
        let mut parts = vec![];
        parts_of(p, input, "", &mut parts);
        let fields = match input {
            Ty::Struct(s) => p.types.structs[s as usize].fields.iter().map(|f| p.names.get(f.0).to_string()).collect(),
            _ => vec![],
        };
        let h = hash::hash(p);
        let mut all = blake3::Hasher::new();
        let size = web::size(p);
        // Generated finger movements use these even when no game function does.
        all.update(&size.0.to_le_bytes()).update(&size.1.to_le_bytes());
        all.update(env!("BUILD_ID").as_bytes()).update(&[p.single as u8]);
        for f in [Some(start), Some(func), entry(p, "bot"), entry(p, "draw")].into_iter().flatten() {
            all.update(&h.funcs[f]);
        }
        let mut rules = vec![];
        for &(file, r) in &p.rules {
            let func = p.names.get(r.func).to_string();
            let f = entry(p, &func).unwrap();
            all.update(&h.funcs[f]);
            let before = match types(f)[..] {
                [w] if w == world => false,
                [a, b] if a == world && b == world => true,
                _ => return Err(format!("the rule \"{}\" has to take the {show} after a step, or the ones before and after it", r.title)),
            };
            rules.push(Rule { title: r.title.clone(), file, line: r.line, func, before });
        }
        Ok(Game {
            input: p.show(input),
            world: show,
            keys,
            step,
            changes,
            seconds,
            at: (p.funcs[func].0, p.funcs[func].1.line),
            size,
            draws: entry(p, "draw").is_some_and(|f| types(f) == [world] && p.signatures[f].gives() == Some(Ty::Unit)),
            bot,
            parts,
            fields,
            rules,
            own_no_input: !matches!(p.names.find("noInput").and_then(|n| p.by_name.get(&n)), Some(&Global::Func(i)) if p.funcs[i].0 == 0),
            hash: *all.finalize().as_bytes(),
        })
    }

    /// The code for one step.
    pub fn update(&self) -> String {
        format!("{}{}(world, input{})", if self.changes { "" } else { "world = " }, self.step, if self.seconds { format!(", {}", 1.0 / STEPS) } else { String::new() })
    }
    /// What an input is one step later, if the player does nothing new.
    pub fn held(&self) -> &str {
        if self.keys { "input.tapped = false; input.fired = false; input.second.tapped = false; " } else { "" }
    }
    pub fn compares(&self) -> bool {
        self.rules.iter().any(|r| r.before)
    }
    /// `Play.rules(before, world)` gives the number of the first rule that is broken, or 0.
    pub fn checks(&self) -> String {
        let mut out = format!("function Play.rules(before: {0}, world: {0}): int {{\n", self.world);
        for (i, r) in self.rules.iter().enumerate() {
            writeln!(out, "  if ({}({}world)) return {}", r.func, if r.before { "before, " } else { "" }, i + 1).unwrap();
        }
        out + "  return 0\n}\n"
    }

    /// All that is needed to play and to simplify an input.
    fn code(&self) -> String {
        let Game { world, input, .. } = self;
        let (before, start) = if self.compares() { ("const before = world", "before") } else { ("", "world") };
        let step = format!("{before}\n    {}\n    Play.step()\n    const broken = Play.rules({start}, world)\n    if (broken > 0) return broken", self.update());
        let next = match (self.bot, self.keys) {
            // Someone who knows how to play gets further, and does odd things for a moment.
            (Some(seed), true) => format!(
                "if (game % 2 == 1 && Play.chance(game, Math.floor(step / 20), 60) < 0.85) return bot(world{})\n  return Play.random(input, step, game)",
                if seed { ", game * 1000003 + step * 64" } else { "" }
            ),
            (None, true) => "return Play.random(input, step, game)".into(),
            _ => "return bot(world, game * 1000003 + step * 64)".into(),
        };
        let params = if self.keys { format!("world: {world}, input: {input}, step: int, game: int") } else { format!("world: {world}, step: int, game: int") };
        let call = if self.keys { "Play.next(world, input, step, game)" } else { "Play.next(world, step, game)" };
        let [no_input, slice] = ["noInput", "slice"].map(Names::written);
        let first = if self.keys { format!("let input = {no_input}()\n") } else { String::new() };
        let turn = if self.keys { format!("input = {call}") } else { format!("const input = {call}") };
        let end = if self.draws { "draw(world)" } else { "" };
        let uses = if self.draws { " uses Console, Canvas, Clock, Random" } else { "" };
        let mut simpler = String::new();
        let mut zeros = String::new();
        for (i, (path, ty)) in self.parts.iter().enumerate() {
            let zero = if *ty == Ty::Bool { "false" } else { "0" };
            writeln!(simpler, "      if (part == {i}) input{path} = {}", if *ty == Ty::Float { format!("round ? Math.round(input{path}) : 0") } else { zero.into() }).unwrap();
            writeln!(zeros, "    if (part == {i} && input{path} == {zero}) return true").unwrap();
        }
        // A replay is code of the program, where `noInput` can be another function.
        let shown = if self.keys && !self.own_no_input {
            let fields: String = self.fields.iter().map(|f| format!("  if (input.{f} != none.{f}) out += `, {f}: ${{input.{f}}}`\n")).collect();
            format!("  const none = {no_input}()\n  let out = \"\"\n{fields}  return out == \"\" ? \"noInput()\" : `{{ ...noInput()${{out}} }}`")
        } else {
            // A list shows its items the way that they are written in code.
            format!("  const text = `${{[input]}}`\n  return text.{slice}(1, text.length - 1)")
        };
        format!("\
{helpers}{checks}
function Play.next({params}): {input} {{
  {next}
}}
function Play.run(game: int, steps: int): int{uses} {{
  Play.game(game)
  let world = start()
  const first = Play.rules(world, world)
  if (first > 0) return first
  {first}for (let step = 0; step < steps; step++) {{
    {turn}
    {step}
  }}
  {end}
  return 0
}}
function Play.inputs(game: int, steps: int): {input}[] {{
  let world = start()
  let all: {input}[] = []
  {first}for (let step = 0; step < steps; step++) {{
    {turn}
    all.push(input)
    if (step < steps - 1) {update}
  }}
  return all
}}
function Play.again(inputs: {input}[]): int{uses} {{
  Play.game(1)
  let world = start()
  const first = Play.rules(world, world)
  if (first > 0) return first
  for (const input of inputs) {{
    {step}
  }}
  {end}
  return 0
}}
function Play.held(input: {input}): {input} {{ {held}return input }}
function Play.first(inputs: {input}[], count: int): {input}[] {{ return inputs.{slice}(0, count) }}
function Play.without(inputs: {input}[], from: int, to: int): {input}[] {{ return [...inputs.{slice}(0, from), ...inputs.{slice}(to)] }}
function Play.same(inputs: {input}[], from: int, to: int): {input}[] {{
  const input = Play.held(inputs[from - 1])
  for (let i = from; i < to; i++) inputs[i] = input
  return inputs
}}
function Play.simpler(inputs: {input}[], from: int, to: int, part: int, round: boolean): {input}[] {{
  for (let i = from; i < to; i++) {{
      let input = inputs[i]
{simpler}      inputs[i] = input
  }}
  return inputs
}}
function Play.zero(inputs: {input}[], part: int): boolean {{
  for (const input of inputs) {{
{zeros}  }}
  return false
}}
function Play.equal(a: {input}[], b: {input}[]): boolean {{ return a == b }}
// Where the player does something new.
function Play.turns(inputs: {input}[]): int[] {{
  let out: int[] = []
  for (let i = 0; i < inputs.length; i++) {{
    if (i == 0 || inputs[i] != Play.held(inputs[i - 1])) out.push(i)
  }}
  return out
}}
function Play.show(inputs: {input}[], i: int): string {{
  const input = inputs[i]
{shown}
}}
function Play.states(inputs: {input}[]): string[] {{
  let world = start()
  let before = world
  for (const input of inputs) {{
    before = world
    {update}
  }}
  return [`${{before}}`, `${{world}}`]
}}
",
            helpers = if self.keys { self.helpers() } else { String::new() },
            checks = self.checks(),
            update = self.update(),
            held = if self.keys { self.held() } else { "" },
        )
    }
}

fn parts_of(p: &Program, t: Ty, path: &str, out: &mut Vec<(String, Ty)>) {
    match t {
        Ty::Int | Ty::Float | Ty::Bool => out.push((path.into(), t)),
        Ty::Struct(s) => {
            for f in &p.types.structs[s as usize].fields {
                parts_of(p, f.1, &format!("{path}.{}", p.names.get(f.0)), out);
            }
        }
        _ => {}
    }
}

impl Game {
/// Random input, as from someone who tries everything.
pub fn helpers(&self) -> String {
    let (width, height) = self.size;
    let [clamp, key_down] = ["clamp", "keyDown"].map(Names::written);
    format!("\
function Play.chance(game: int, step: int, k: int): number {{ return noise(game * 1000003 + step * 64 + k) }}
function Play.finger(f: Finger, game: int, step: int, k: int): Finger {{
  if (Play.chance(game, step, k) < 0.06) {{
    const down = Play.chance(game, step, k + 1) < 0.6
    return {{ x: Play.chance(game, step, k + 2) * {width:?}, y: Play.chance(game, step, k + 3) * {height:?}, touching: down, tapped: down }}
  }}
  const [dx, dy] = [Play.chance(game, step, k + 4) - 0.5, Play.chance(game, step, k + 5) - 0.5]
  return {{ ...f, x: {clamp}(f.x + dx * 20, 0, {width:?}), y: {clamp}(f.y + dy * 20, 0, {height:?}), tapped: false }}
}}
function Play.random(input: Input, step: int, game: int): Input {{
  const first = Play.finger({{ x: input.x, y: input.y, touching: input.touching, tapped: false }}, game, step, 20)
  input.x = first.x
  input.y = first.y
  input.touching = first.touching
  input.tapped = first.tapped
  input.second = Play.finger(input.second, game, step, 30)
  input.fired = false
  // Someone changes what they press a few times each second.
  if (Play.chance(game, step, 0) < 0.12) {{
    input.left = Play.chance(game, step, 1) < 0.35
    input.right = Play.chance(game, step, 2) < 0.35
    input.up = Play.chance(game, step, 3) < 0.35
    input.down = Play.chance(game, step, 4) < 0.35
    const fire = Play.chance(game, step, 5) < 0.5
    input.fired = fire && !input.fire
    input.fire = fire
    input.letters = Play.chance(game, step, 6) < 0.3 ? Math.trunc(2 ** Math.floor(Play.chance(game, step, 7) * 26)) : 0
    input.digits = Play.chance(game, step, 8) < 0.2 ? Math.trunc(2 ** Math.floor(Play.chance(game, step, 9) * 10)) : 0
    // W, A, S and D also steer.
    if (input.{key_down}(\"W\")) input.up = true
    if (input.{key_down}(\"A\")) input.left = true
    if (input.{key_down}(\"S\")) input.down = true
    if (input.{key_down}(\"D\")) input.right = true
  }}
  return input
}}
")
}
/// Adds a rule that isn't in the program, as the first line of a file.
pub fn always(&mut self, text: &str, file: usize) {
    self.rules.push(Rule { title: format!("not ({text})"), file, line: 1, func: format!("{RULE}always"), before: false });
}
}

/// What went wrong: a rule's number, or where the code failed and why.
#[derive(PartialEq, Clone, Debug)]
enum Fault {
    Rule(usize),
    Crash(String, String),
}
impl Fault {
    /// Whether it is the same mistake. The numbers in a message can differ.
    fn like(&self, other: &Fault) -> bool {
        match (self, other) {
            (Fault::Crash(a, why), Fault::Crash(b, other)) => a == b && (!a.is_empty() || why == other),
            _ => self == other,
        }
    }
}

struct Player<'a> {
    game: &'a Game,
    script: Script,
    /// How much of the work is left.
    left: i64,
    /// When a step never ends: how long the ones before it may take.
    short: Option<i64>,
}

impl Player<'_> {
    fn call<const N: usize>(&mut self, name: &str, args: [Value; N]) -> Result<Value, String> {
        self.script.limit = self.short.unwrap_or(self.left.max(0) + LONGEST);
        let r = self.script.call(name, args);
        self.left -= self.script.taken();
        r
    }
    /// The same for what can't fail.
    fn get<const N: usize>(&mut self, name: &str, args: [Value; N]) -> Value {
        self.call(name, args).unwrap_or_else(|e| panic!("{name}: {e}"))
    }
    /// Plays, and returns what went wrong, and after how many steps.
    fn play<const N: usize>(&mut self, name: &str, args: [Value; N]) -> Option<(Fault, i64)> {
        let r = self.call(name, args);
        let done = drive::played().step;
        match r {
            Ok(Value::Int(0)) => None,
            Ok(n) => Some((Fault::Rule(n.int() as usize - 1), done)),
            Err(e) => {
                let (at, why) = e.split_once(": ").unwrap_or(("", &e));
                // A place in the code around the game says nothing.
                let at = if at.starts_with("the bots:") { "" } else { at };
                Some((Fault::Crash(at.into(), why.into()), done + 1))
            }
        }
    }

    /// Looks for a shorter and simpler input with the same fault.
    fn simplify(&mut self, fault: &Fault, mut inputs: Value) -> Value {
        self.left = SIMPLER;
        let size = |v: &Value| v.clone().object().len() as i64;
        // Takes over a change if the fault stays, and drops what comes after it.
        let attempt = |p: &mut Self, inputs: &mut Value, new: Value| -> bool {
            match p.play("Play.again", [new.clone()]) {
                Some((f, steps)) if f.like(fault) => {
                    *inputs = p.get("Play.first", [new, steps.into()]);
                    true
                }
                _ => false,
            }
        };
        loop {
            let old = inputs.clone();
            // Whole stretches of time, from long to short.
            let mut length = size(&inputs);
            while length > 0 && self.left > 0 {
                let mut to = size(&inputs);
                while to > 0 && self.left > 0 {
                    let from = (to - length).max(0);
                    let new = self.get("Play.without", [inputs.clone(), from.into(), to.into()]);
                    attempt(self, &mut inputs, new);
                    to = from.min(size(&inputs));
                }
                length /= 2;
            }
            // Parts of the input that don't matter: first in the whole game, and then in each turn.
            for whole in [true, false] {
                let mut i = 0;
                loop {
                    let mut turns: Vec<i64> = if whole { vec![0] } else { self.get("Play.turns", [inputs.clone()]).object().items().into_iter().map(Value::int).collect() };
                    turns.push(size(&inputs));
                    if i + 1 >= turns.len() || self.left <= 0 {
                        break;
                    }
                    let (from, to) = (turns[i], turns[i + 1]);
                    if !whole && i > 0 {
                        let new = self.get("Play.same", [inputs.clone(), from.into(), to.into()]);
                        if attempt(self, &mut inputs, new) {
                            continue;
                        }
                    }
                    for part in 0..self.game.parts.len() {
                        // A bot that never does nothing with this part may have a reason.
                        let zero = self.game.keys || self.get("Play.zero", [inputs.clone(), (part as i64).into()]).bool();
                        let ways = if self.game.parts[part].1 == Ty::Float { &[false, true][..] } else { &[false] };
                        for &round in &ways[!zero as usize * (ways.len().min(1))..] {
                            let to = to.min(size(&inputs));
                            let new = self.get("Play.simpler", [inputs.clone(), from.into(), to.into(), (part as i64).into(), round.into()]);
                            if self.left <= 0 || self.get("Play.equal", [inputs.clone(), new.clone()]).bool() || attempt(self, &mut inputs, new) {
                                break;
                            }
                        }
                    }
                    i += 1;
                }
            }
            if self.left <= 0 || self.get("Play.equal", [inputs.clone(), old]).bool() {
                return inputs;
            }
        }
    }

    fn script(&mut self, fault: &Fault, inputs: &Value) -> String {
        let mut out = String::new();
        let time = |step: i64| format!("{:.2}", step as f64 / STEPS);
        for i in self.get("Play.turns", [inputs.clone()]).object().items() {
            let i = i.int();
            writeln!(out, "{} input {}", time(i), self.get("Play.show", [inputs.clone(), i.into()]).text()).unwrap();
        }
        let steps = inputs.clone().object().len() as i64;
        writeln!(out, "{}", time(steps)).unwrap();
        if matches!(fault, Fault::Crash(..)) && self.game.draws {
            out += "draw\n";
        }
        out
    }
}

pub struct Found {
    /// A position in `file_names`, if it is known, and a line.
    pub at: Option<(usize, u32)>,
    pub title: String,
    pub text: String,
    /// A failing bot may stop before it can supply the input for a script.
    pub script: Option<String>,
}
pub struct Searched {
    pub games: i64,
    pub seconds: f64,
    pub found: Option<Found>,
}

/// Lets bots play until one breaks a rule, or until they did as much as they may.
pub fn search(p: &mut Project, game: &Game, more: &[(&str, &str)], games: i64, seconds: f64, work: i64) -> Result<Searched, String> {
    if !game.keys && game.bot != Some(true) {
        let Game { world, input, .. } = game;
        return Err(format!("to try the rules, this needs `function bot(state: {world}, seed: int): {input}`. It says what a player might do, with `noise(seed)`, `noise(seed + 1)` and so on, up to 63, for chance"));
    }
    let code = game.code();
    let own = [more, &[("the bots", &*code)]].concat();
    let script = p.with(&own, |p| Script::part(p, "Play."))?;
    let mut player = Player { game, script, left: work, short: None };
    let steps = (seconds * STEPS) as i64;
    let mut out = Searched { games: 0, seconds: 0.0, found: None };
    while out.games < games && player.left > 0 {
        out.games += 1;
        let broken = player.play("Play.run", [out.games.into(), steps.into()]);
        let Some((fault, count)) = broken else {
            out.seconds += seconds;
            continue;
        };
        out.seconds += count as f64 / STEPS;
        let late = matches!(&fault, Fault::Crash(_, why) if why == "took too long");
        let all = player.script.taken();
        player.left = SIMPLER;
        let after = |count| format!("{} step{}", count, if count == 1 { "" } else { "s" });
        let crash = |at: &str, why: &str, count, script| {
            let names = p.file_names();
            let place = at.rsplit_once(':').and_then(|(f, line)| Some((names.iter().position(|n| n == f)?, line.parse().ok()?)));
            Found {
                at: place.or(late.then_some(game.at)),
                title: "the bots stopped the game".into(),
                text: format!("{why}, after {}", after(count)),
                script,
            }
        };
        // A failure while drawing comes after the last step.
        let inputs = match player.call("Play.inputs", [out.games.into(), count.min(steps).into()]) {
            Ok(inputs) => inputs,
            Err(e) => {
                // Reconstructing the moves calls start and the bot again. Report the original failure.
                let Fault::Crash(at, why) = &fault else { return Err(e) };
                out.found = Some(crash(at, why, count, None));
                break;
            }
        };
        // The work ran out in the middle of this game, unless its last step never ends.
        let before = player.script.taken();
        if late {
            if all - before < LONGEST / 2 {
                break;
            }
            // Otherwise each attempt to simplify the input would take as long as this did.
            player.short = Some(before + LONGEST / 50);
        }
        let mut simple = player.simplify(&fault, inputs.clone());
        player.short = None;
        let (fault, count) = match player.play("Play.again", [simple.clone()]) {
            Some(r) if r.0.like(&fault) => r,
            _ => {
                simple = inputs;
                (fault, count)
            }
        };
        let inputs = simple;
        let script = Some(player.script(&fault, &inputs));
        out.found = Some(match &fault {
            Fault::Rule(r) => {
                let r = &game.rules[*r];
                let mut text = format!("this was true after {}", after(count));
                if let Ok(states) = player.call("Play.states", [inputs]) {
                    let states: Vec<String> = states.object().items().into_iter().map(Value::text).collect();
                    if states.iter().all(|s| s.len() < 400) {
                        text += &format!("\n    before: {}\n    after:  {}", states[0], states[1]);
                    }
                }
                Found { at: Some((r.file, r.line)), title: format!("never \"{}\"", r.title), text, script }
            }
            Fault::Crash(at, why) => crash(at, why, count, script),
        });
        break;
    }
    Ok(out)
}

/// What `test` has to say about the rules.
#[derive(Default)]
pub struct Tried {
    pub failed: Vec<(Option<(usize, u32)>, String, String)>,
    pub passed: usize,
    pub cached: usize,
    /// How many games the bots played now, and how long.
    pub games: i64,
    pub seconds: f64,
}

impl Project {
    fn replays(&self) -> PathBuf {
        let dir = if self.dir.is_dir() { &self.dir } else { self.dir.parent().unwrap() };
        dir.join(FOLDER)
    }

    fn replay_paths(&self) -> Vec<PathBuf> {
        let mut paths: Vec<_> = std::fs::read_dir(self.replays()).into_iter().flatten().flatten().map(|e| e.path()).collect();
        paths.retain(|p| p.extension().is_some_and(|x| x == END));
        paths.sort();
        paths
    }

    /// Watch the contents too, since a quick edit can keep both the size and timestamp.
    pub fn replay_hashes(&self) -> Vec<(PathBuf, Result<blake3::Hash, std::io::ErrorKind>)> {
        self.replay_paths().into_iter().map(|path| {
            let hash = std::fs::read(&path).map(|bytes| blake3::hash(&bytes)).map_err(|e| e.kind());
            (path, hash)
        }).collect()
    }

    /// Plays the saved replays, and then lets the bots look for something new. A new replay
    /// is only saved if `save` says so.
    pub fn try_rules(&mut self, work: i64, cached: bool, save: bool) -> Result<Tried, String> {
        let mut out = Tried::default();
        let mut game = None;
        let mut first = None;
        self.checked(|p| {
            first = p.rules.first().map(|r| (r.0, r.1.line, r.1.title.clone()));
            if first.is_some() {
                game = Some(Game::of(p));
            }
        })?;
        let Some((file, line, title)) = first else { return Ok(out) };
        let wrong = |e: String| (Some((file, line)), format!("never \"{title}\""), e);
        let game = match game.unwrap() {
            Ok(g) => g,
            Err(e) => {
                out.failed.push(wrong(e));
                return Ok(out);
            }
        };
        let mut new = vec![];
        for path in self.replay_paths() {
            let name = path.display().to_string();
            let text = match std::fs::read_to_string(&path) {
                Ok(t) => t,
                Err(e) => {
                    out.failed.push((None, name, e.to_string()));
                    continue;
                }
            };
            // A replay can use anything in the program, so any change plays it again.
            let mut key = blake3::Hasher::new();
            key.update(&game.hash).update(text.as_bytes());
            let mut all = [0; 32];
            self.checked(|p| all = hash::everything(p))?;
            let key = *key.update(&all).finalize().as_bytes();
            if cached && self.passed.contains(&key) {
                out.cached += 1;
                continue;
            }
            match drive::replay(self, &game, &name, &text) {
                Ok(()) => {
                    out.passed += 1;
                    new.push(key);
                }
                Err((at, e)) => out.failed.push((at, name, e)),
            }
        }
        let mut key = blake3::Hasher::new();
        let key = *key.update(&game.hash).update(&work.to_le_bytes()).finalize().as_bytes();
        if cached && self.passed.contains(&key) {
            out.cached += game.rules.len();
        } else if out.failed.is_empty() {
            match search(self, &game, &[], GAMES, 60.0, work) {
                Err(e) => out.failed.push(wrong(e)),
                Ok(s) => {
                    (out.games, out.seconds) = (s.games, s.seconds);
                    match s.found {
                        None => {
                            out.passed += game.rules.len();
                            new.push(key);
                        }
                        Some(f) => {
                            let mut text = f.text;
                            if let Some(script) = f.script.as_ref().filter(|_| save) {
                                let path = self.free_name(&f.title);
                                let script = format!("# {}\n# `{NAME} test` found this, and plays it again each time.\n{}", f.title, script);
                                let made = std::fs::create_dir_all(self.replays()).and_then(|_| std::fs::write(&path, script));
                                text += &match made {
                                    Ok(()) => format!("\n  To see it again: {NAME} drive {} {}", self.dir.display(), path.display()),
                                    Err(e) => format!("\n  {}: {e}", path.display()),
                                };
                            }
                            if let Some(script) = &f.script {
                                text += &format!("\n{}", short(script));
                            }
                            out.failed.push((f.at, f.title, text));
                        }
                    }
                }
            }
        }
        if cached && !new.is_empty() {
            self.passed.extend(new);
            if save {
                self.save_cache();
            }
        }
        Ok(out)
    }

    fn free_name(&self, title: &str) -> PathBuf {
        let mut name = String::new();
        for c in title.trim_start_matches("never ").chars() {
            match c {
                c if c.is_alphanumeric() => name.extend(c.to_lowercase()),
                _ if name.is_empty() || name.ends_with('-') => {}
                _ => name.push('-'),
            }
        }
        let name: String = name.trim_end_matches('-').chars().take(60).collect();
        let path = |n: String| self.replays().join(format!("{n}.{END}"));
        std::iter::once(path(name.clone())).chain((2..).map(|i| path(format!("{name}-{i}")))).find(|p| !p.exists()).unwrap()
    }
}

/// The start of a script, for a message.
fn short(script: &str) -> String {
    let lines: Vec<&str> = script.lines().collect();
    let mut out: String = lines.iter().take(12).map(|l| format!("    {l}\n")).collect();
    if lines.len() > 12 {
        writeln!(out, "    ... and {} more lines", lines.len() - 12).unwrap();
    }
    out.trim_end().into()
}
