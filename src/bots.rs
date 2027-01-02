//! Rules that a game can never break. `never("a score below 0", (w: World) => w.score < 0)` is
//! checked after each step while bots play many games. When one breaks a rule, this looks for
//! the shortest and simplest input that still does, and writes it as a script for `drive`.
//! The script is saved in `replays`, and played again with the tests from then on.
use crate::check::{Global, Program, Ty};
use crate::drive;
use crate::hash::{self, Hash};
use crate::project::{entry, settled, Project, Stamp};
use crate::script::{Script, Value};
use crate::syntax::{Names, MADE, RULE};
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
    pub result: bool,
    /// Reconstructing the input and printing the states must repeat this start.
    random_start: bool,
    /// Whether drawing uses chance.
    chance: bool,
    /// Whether there is a `bot`, and whether it takes a number for chance.
    bot: Option<bool>,
    /// Parts of the input that are numbers or truth values, and which of these it is.
    parts: Vec<(String, Ty)>,
    /// The first fields of the input, and what writes each as code.
    fields: Vec<(String, String)>,
    /// What writes all of an input as code.
    whole: String,
    /// The functions for that.
    coders: String,
    pub rules: Vec<Rule>,
    own_no_input: bool,
    /// Covers all that the rules and the bots can reach.
    hash: Hash,
    /// The same without the bot and the drawing, which a recording doesn't need.
    plays: Hash,
}

impl Game {
    pub fn of(p: &Program) -> Result<Game, String> {
        Self::with_hashes(p, &hash::hash(p))
    }
    fn with_hashes(p: &Program, h: &hash::Hashes) -> Result<Game, String> {
        let start = entry(p, "start").ok_or("a game needs a function `start`, which returns its first state")?;
        let world = p.signatures[start].ret;
        let show = p.show(world);
        if !p.signatures[start].params.is_empty() || p.funcs[start].1.uses & !RANDOM != 0 || world == Ty::Unit {
            return Err("`start` takes no parameters, may use only Random, and returns the game's first state".into());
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
        let mut coder = Coder { p, made: vec![] };
        let fields = match input {
            Ty::Struct(s) => p.types.structs[s as usize].fields.iter().map(|f| {
                let name = p.names.get(f.0).to_string();
                (name.clone(), coder.code(f.1, &format!("input.{name}")))
            }).collect(),
            _ => vec![],
        };
        let mut all = blake3::Hasher::new();
        let size = web::size(p);
        // Generated finger movements use these even when no game function does.
        all.update(&size.0.to_le_bytes()).update(&size.1.to_le_bytes());
        all.update(env!("BUILD_ID").as_bytes()).update(&[p.single as u8]);
        for f in [Some(start), Some(func)].into_iter().flatten() {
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
        let plays = *all.finalize().as_bytes();
        // One that is missing has to count as well, or the other could stand for it.
        for f in ["bot", "draw"] {
            all.update(&entry(p, f).map_or([0; 32], |f| h.funcs[f]));
        }
        Ok(Game {
            plays,
            input: p.show(input),
            world: show,
            keys,
            step,
            changes,
            seconds,
            at: (p.funcs[func].0, p.funcs[func].1.line),
            size,
            draws: entry(p, "draw").is_some_and(|f| types(f) == [world] && p.signatures[f].gives() == Some(Ty::Unit)),
            result: crate::replay::result(p, world).is_some(),
            bot,
            parts,
            fields,
            whole: coder.code(input, "input"),
            coders: coder.made.iter().map(|m| &*m.1).collect(),
            random_start: p.funcs[start].1.uses & RANDOM != 0,
            chance: entry(p, "draw").is_some_and(|f| p.funcs[f].1.uses & RANDOM != 0),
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
        let mut out = format!("function {MADE}.rules(before: {0}, world: {0}): int {{\n", self.world);
        for (i, r) in self.rules.iter().enumerate() {
            writeln!(out, "  if ({}({}world)) return {}", r.func, if r.before { "before, " } else { "" }, i + 1).unwrap();
        }
        // At the start there was no step before.
        write!(out, "  return 0\n}}\nfunction {MADE}.begins(world: {}): int {{\n", self.world).unwrap();
        for (i, r) in self.rules.iter().enumerate().filter(|r| !r.1.before) {
            writeln!(out, "  if ({}(world)) return {}", r.func, i + 1).unwrap();
        }
        out + "  return 0\n}\n"
    }

    /// All that is needed to play and to simplify an input.
    fn code(&self) -> String {
        let Game { world, input, .. } = self;
        let (before, start) = if self.compares() { ("const before = world", "before") } else { ("", "world") };
        let step = format!("{before}\n    {}\n    Play.step()\n    const broken = {MADE}.rules({start}, world)\n    if (broken > 0) return broken", self.update());
        let next = match (self.bot, self.keys) {
            // Someone who knows how to play gets further, and does odd things for a moment.
            (Some(seed), true) => format!(
                "if (game % 2 == 1 && {MADE}.chance(game, Math.floor(step / 20), 60) < 0.85) return bot(world{})\n  return {MADE}.random(input, step, game)",
                if seed { ", game * 1000003 + step * 64" } else { "" }
            ),
            (None, true) => format!("return {MADE}.random(input, step, game)"),
            _ => "return bot(world, game * 1000003 + step * 64)".into(),
        };
        let params = if self.keys { format!("world: {world}, input: {input}, step: int, game: int") } else { format!("world: {world}, step: int, game: int") };
        let call = format!("{MADE}.next(world, {}step, game)", if self.keys { "input, " } else { "" });
        let [no_input, slice, hash] = ["noInput", "slice", "hash"].map(Names::written);
        let first = if self.keys { format!("let input = {no_input}()\n") } else { String::new() };
        let turn = if self.keys { format!("input = {call}") } else { format!("const input = {call}") };
        let end = if self.draws { "draw(world)" } else { "" };
        let start_uses = if self.random_start { " uses Random" } else { "" };
        let uses = if self.draws { " uses Console, Canvas, Clock, Random" } else { start_uses };
        let mut simpler = String::new();
        let mut zeros = String::new();
        let mut zeros_alike = String::new();
        for (i, (path, ty)) in self.parts.iter().enumerate() {
            let zero = if *ty == Ty::Bool { "false" } else { "0" };
            writeln!(simpler, "      if (part == {i}) input{path} = {}", if *ty == Ty::Float { format!("round ? Math.round(input{path}) : 0") } else { zero.into() }).unwrap();
            if *ty == Ty::Float {
                write!(zeros_alike, " && (a{path} != 0 || 1 / a{path} == 1 / b{path})").unwrap();
            }
            writeln!(zeros, "    if (part == {i} && input{path} == {zero}) return true").unwrap();
        }
        // A replay is code of the program, where `noInput` can be another function.
        let shown = if self.keys && !self.own_no_input {
            let fields: String = self.fields.iter().map(|(f, code)| format!("  if (`{code}` != `{}`) out += `, {f}: {code}`\n", code.replace("(input.", "(none."))).collect();
            format!("  const none = {no_input}()\n  let out = \"\"\n{fields}  return out == \"\" ? \"noInput()\" : `{{ ...noInput()${{out}} }}`")
        } else {
            format!("  return `{}`", self.whole)
        };
        format!("\
{helpers}{checks}
function {MADE}.next({params}): {input} {{
  {next}
}}
function {MADE}.run(game: int, steps: int): int{uses} {{
  Play.game(game)
  let world = start()
  const first = {MADE}.begins(world)
  if (first > 0) return first
  {first}for (let step = 0; step < steps; step++) {{
    {turn}
    {step}
  }}
  {end}
  return 0
}}
function {MADE}.inputs(game: int, steps: int): {input}[]{start_uses} {{
  Play.game(game)
  let world = start()
  let all: {input}[] = []
  {first}for (let step = 0; step < steps; step++) {{
    {turn}
    all.push(input)
    if (step < steps - 1) {update}
  }}
  return all
}}
function {MADE}.again(inputs: {input}[], game: int): int{uses} {{
  Play.game(game)
  let world = start()
  const first = {MADE}.begins(world)
  if (first > 0) return first
  for (const input of inputs) {{
    {step}
  }}
  {end}
  return 0
}}
function {MADE}.held(input: {input}): {input} {{ {held}return input }}
function {MADE}.first(inputs: {input}[], count: int): {input}[] {{ return inputs.{slice}(0, count) }}
function {MADE}.without(inputs: {input}[], from: int, to: int): {input}[] {{ return [...inputs.{slice}(0, from), ...inputs.{slice}(to)] }}
function {MADE}.same(inputs: {input}[], from: int, to: int): {input}[] {{
  const input = {MADE}.held(inputs[from - 1])
  for (let i = from; i < to; i++) inputs[i] = input
  return inputs
}}
function {MADE}.simpler(inputs: {input}[], from: int, to: int, part: int, round: boolean): {input}[] {{
  for (let i = from; i < to; i++) {{
      let input = inputs[i]
{simpler}{steer}      inputs[i] = input
  }}
  return inputs
}}
function {MADE}.zero(inputs: {input}[], part: int): boolean {{
  for (const input of inputs) {{
{zeros}  }}
  return false
}}
function {MADE}.equal(a: {input}[], b: {input}[]): boolean {{ return {hash}(a) == {hash}(b) }}
// A NaN is the same as another one here, and the two zeros aren't.
function {MADE}.alike(a: {input}, b: {input}): boolean {{ return {hash}(a) == {hash}(b){zeros_alike} }}
// Where the player does something new.
function {MADE}.turns(inputs: {input}[]): int[] {{
  let out: int[] = []
  for (let i = 0; i < inputs.length; i++) {{
    if (i == 0 || !{MADE}.alike(inputs[i], {MADE}.held(inputs[i - 1]))) out.push(i)
  }}
  return out
}}
function {MADE}.number(x: number): string {{
  if (x != x) return \"(0.0 / 0.0)\"
  if (x == 0 && 1 / x < 0) return \"-0.0\"
  if (x != 0 && x / 2 == x) return x > 0 ? \"(1.0 / 0.0)\" : \"(-1.0 / 0.0)\"
  // Without a point it would be an integer, and maybe too large for one.
  const text = `${{x}}`
  return Math.abs(x) > 1e15 && Math.abs(x) < 1e21 && Math.trunc(x) == x ? text + \".0\" : text
}}
// A list shows its items the way that they are written in code.
function {MADE}.item<T>(x: T): string {{
  const text = `${{[x]}}`
  return text.{slice}(1, text.length - 1)
}}
function {MADE}.show(inputs: {input}[], i: int): string {{
  const input = inputs[i]
{shown}
}}
function {MADE}.states(inputs: {input}[], game: int): string[]{start_uses} {{
  Play.game(game)
  let world = start()
  let before = world
  for (const input of inputs) {{
    before = world
    {update}
  }}
  return [`${{before}}`, `${{world}}`]
}}
",
            helpers = if self.keys { self.helpers() } else { String::new() } + &self.coders,
            checks = self.checks(),
            // Nobody can press W without going up.
            steer = if self.keys { steer() } else { String::new() },
            update = self.update(),
            held = if self.keys { self.held() } else { "" },
        )
    }
}

/// Of `EFFECTS`.
const RANDOM: crate::syntax::Effects = 1 << 1;
/// W, A, S and D also steer.
fn steer() -> String {
    let down = Names::written("keyDown");
    [("W", "up"), ("A", "left"), ("S", "down"), ("D", "right")].map(|(key, way)| format!("    if (input.{down}(\"{key}\")) input.{way} = true\n")).concat()
}
/// Writes values as code. A text of a list or a case does that too, but not for each number.
struct Coder<'a, 'b> {
    p: &'a Program<'b>,
    /// Lists and enums with numbers inside, and a function for each.
    made: Vec<(Ty, String)>,
}
impl Coder<'_, '_> {
    /// The inside of a text that shows `place` as code. A number that has no way to write it is a calculation.
    fn code(&mut self, t: Ty, place: &str) -> String {
        let types = &self.p.types;
        match t {
            Ty::Float => format!("${{{MADE}.number({place})}}"),
            Ty::Struct(s) if !types.structs[s as usize].fields.is_empty() => {
                let fields: Vec<_> = types.structs[s as usize].fields.iter().map(|f| {
                    let name = self.p.names.get(f.0);
                    format!("{name}: {}", self.code(f.1, &format!("{place}.{name}")))
                }).collect();
                format!("{{ {} }}", fields.join(", "))
            }
            Ty::List(_) | Ty::Enum(_) if self.numbers(t, &mut vec![]) => {
                let k = self.made.iter().position(|m| m.0 == t).unwrap_or_else(|| {
                    let k = self.made.len();
                    self.made.push((t, String::new()));
                    let body = self.each(t);
                    self.made[k].1 = format!("function {MADE}.code{k}(x: {}): string {{\n{body}}}\n", self.p.show(t));
                    k
                });
                format!("${{{MADE}.code{k}({place})}}")
            }
            _ => format!("${{{MADE}.item({place})}}"),
        }
    }
    fn each(&mut self, t: Ty) -> String {
        let types = &self.p.types;
        match t {
            Ty::List(l) => format!("  let out = \"\"\n  for (const a of x) out += (out == \"\" ? \"\" : \", \") + `{}`\n  return \"[\" + out + \"]\"\n", self.code(types.item(l), "a")),
            Ty::Enum(e) => {
                let shown = self.p.show(t);
                let name = shown.split('<').next().unwrap();
                let mut out = String::from("  let out = \"\"\n  match (x) {\n");
                for c in &types.enums[e as usize].cases {
                    let case = self.p.names.get(c.name);
                    let (names, codes): (Vec<_>, Vec<_>) = c.fields.iter().zip(&c.boxed).enumerate().map(|(i, (f, &boxed))| {
                        // What holds itself is in a list of one in memory, and nowhere else.
                        let t = if let (Ty::List(l), true) = (f.0, boxed) { types.item(l) } else { f.0 };
                        (format!("a{i}"), self.code(t, &format!("a{i}")))
                    }).unzip();
                    let [names, codes] = [names, codes].map(|v| if v.is_empty() { String::new() } else { format!("({})", v.join(", ")) });
                    writeln!(out, "    {case}{names} => {{ out = `{name}.{case}{codes}` }}").unwrap();
                }
                out + "  }\n  return out\n"
            }
            _ => unreachable!(),
        }
    }
    /// Whether there are numbers in a value that aren't an `int`.
    fn numbers(&self, t: Ty, seen: &mut Vec<Ty>) -> bool {
        if seen.contains(&t) {
            return false;
        }
        seen.push(t);
        let types = &self.p.types;
        match t {
            Ty::Float => true,
            Ty::List(l) => self.numbers(types.item(l), seen),
            Ty::Struct(s) => types.structs[s as usize].fields.iter().any(|f| self.numbers(f.1, seen)),
            Ty::Enum(e) => types.enums[e as usize].cases.iter().flat_map(|c| &c.fields).any(|f| self.numbers(f.0, seen)),
            _ => false,
        }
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
    let (clamp, steer) = (Names::written("clamp"), steer());
    format!("\
function {MADE}.chance(game: int, step: int, k: int): number {{ return noise(game * 1000003 + step * 64 + k) }}
function {MADE}.finger(f: Finger, game: int, step: int, k: int): Finger {{
  if ({MADE}.chance(game, step, k) < 0.06) {{
    const down = {MADE}.chance(game, step, k + 1) < 0.6
    return {{ x: {MADE}.chance(game, step, k + 2) * {width:?}, y: {MADE}.chance(game, step, k + 3) * {height:?}, touching: down, tapped: down }}
  }}
  const [dx, dy] = [{MADE}.chance(game, step, k + 4) - 0.5, {MADE}.chance(game, step, k + 5) - 0.5]
  return {{ ...f, x: {clamp}(f.x + dx * 20, 0, {width:?}), y: {clamp}(f.y + dy * 20, 0, {height:?}), tapped: false }}
}}
function {MADE}.random(input: Input, step: int, game: int): Input {{
  const first = {MADE}.finger({{ x: input.x, y: input.y, touching: input.touching, tapped: false }}, game, step, 20)
  input.x = first.x
  input.y = first.y
  input.touching = first.touching
  input.tapped = first.tapped
  input.second = {MADE}.finger(input.second, game, step, 30)
  input.fired = false
  // Someone changes what they press a few times each second.
  if ({MADE}.chance(game, step, 0) < 0.12) {{
    input.left = {MADE}.chance(game, step, 1) < 0.35
    input.right = {MADE}.chance(game, step, 2) < 0.35
    input.up = {MADE}.chance(game, step, 3) < 0.35
    input.down = {MADE}.chance(game, step, 4) < 0.35
    const fire = {MADE}.chance(game, step, 5) < 0.5
    input.fired = fire && !input.fire
    input.fire = fire
    input.letters = {MADE}.chance(game, step, 6) < 0.3 ? Math.trunc(2 ** Math.floor({MADE}.chance(game, step, 7) * 26)) : 0
    input.digits = {MADE}.chance(game, step, 8) < 0.2 ? Math.trunc(2 ** Math.floor({MADE}.chance(game, step, 9) * 10)) : 0
{steer}  }}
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
        let r = self.script.call(&format!("{MADE}.{name}"), args);
        self.left -= self.script.taken();
        r
    }
    /// The same for what can't fail.
    fn get<const N: usize>(&mut self, name: &str, args: [Value; N]) -> Value {
        self.call(name, args).unwrap_or_else(|e| panic!("{name}: {e}"))
    }
    /// Plays, and returns what went wrong, and after how many steps.
    /// If the code failed inside of a step, that one counts too. After all `steps`, it was the drawing.
    fn play<const N: usize>(&mut self, name: &str, args: [Value; N], steps: i64) -> Option<(Fault, i64)> {
        let r = self.call(name, args);
        let done = drive::played().step;
        match r {
            Ok(Value::Int(0)) => None,
            Ok(n) => Some((Fault::Rule(n.int() as usize - 1), done)),
            Err(e) => {
                let (at, why) = e.split_once(": ").unwrap_or(("", &e));
                // A place in the code around the game says nothing.
                let at = if at.starts_with("the bots:") { "" } else { at };
                Some((Fault::Crash(at.into(), why.into()), done + (done < steps) as i64))
            }
        }
    }

    /// Looks for a shorter and simpler input with the same fault.
    fn simplify(&mut self, fault: &Fault, mut inputs: Value, number: i64) -> Value {
        self.left = SIMPLER;
        let size = |v: &Value| v.clone().object().len() as i64;
        // Takes over a change if the fault stays, and drops what comes after it.
        let attempt = |p: &mut Self, inputs: &mut Value, new: Value| -> bool {
            match p.play("again", [new.clone(), number.into()], size(&new)) {
                Some((f, steps)) if f.like(fault) => {
                    *inputs = p.get("first", [new, steps.into()]);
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
                    let new = self.get("without", [inputs.clone(), from.into(), to.into()]);
                    attempt(self, &mut inputs, new);
                    to = from.min(size(&inputs));
                }
                length /= 2;
            }
            // Parts of the input that don't matter: first in the whole game, and then in each turn.
            for whole in [true, false] {
                let mut i = 0;
                loop {
                    let mut turns: Vec<i64> = if whole { vec![0] } else { self.get("turns", [inputs.clone()]).object().items().into_iter().map(Value::int).collect() };
                    turns.push(size(&inputs));
                    if i + 1 >= turns.len() || self.left <= 0 {
                        break;
                    }
                    let (from, to) = (turns[i], turns[i + 1]);
                    if !whole && i > 0 {
                        let new = self.get("same", [inputs.clone(), from.into(), to.into()]);
                        if attempt(self, &mut inputs, new) {
                            continue;
                        }
                    }
                    for part in 0..self.game.parts.len() {
                        // A bot that never does nothing with this part may have a reason.
                        let zero = self.game.keys || self.get("zero", [inputs.clone(), (part as i64).into()]).bool();
                        let ways = if self.game.parts[part].1 == Ty::Float { &[false, true][..] } else { &[false] };
                        for &round in &ways[!zero as usize * (ways.len().min(1))..] {
                            let to = to.min(size(&inputs));
                            let new = self.get("simpler", [inputs.clone(), from.into(), to.into(), (part as i64).into(), round.into()]);
                            if self.left <= 0 || self.get("equal", [inputs.clone(), new.clone()]).bool() || attempt(self, &mut inputs, new) {
                                break;
                            }
                        }
                    }
                    i += 1;
                }
            }
            if self.left <= 0 || self.get("equal", [inputs.clone(), old]).bool() {
                return inputs;
            }
        }
    }

    fn script(&mut self, fault: &Fault, inputs: &Value, number: i64) -> String {
        let mut out = String::new();
        let draws = matches!(fault, Fault::Crash(..)) && self.game.draws;
        if self.game.random_start || draws && self.game.chance {
            writeln!(out, "chance {number}").unwrap();
        }
        let time = |step: i64| format!("{:.2}", step as f64 / STEPS);
        for i in self.get("turns", [inputs.clone()]).object().items() {
            let i = i.int();
            writeln!(out, "{} input {}", time(i), self.get("show", [inputs.clone(), i.into()]).text()).unwrap();
        }
        let steps = inputs.clone().object().len() as i64;
        writeln!(out, "{}", time(steps)).unwrap();
        if draws {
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
    /// Whether a step never ended, so that playing it again takes as long.
    late: bool,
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
    let script = p.with(more, &[("the bots", &*code)], |p| Script::part(p, MADE))?;
    let mut player = Player { game, script, left: work, short: None };
    let steps = (seconds * STEPS).round() as i64;
    let mut out = Searched { games: 0, seconds: 0.0, found: None };
    while out.games < games && player.left > 0 {
        out.games += 1;
        let broken = player.play("run", [out.games.into(), steps.into()], steps);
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
                late,
            }
        };
        // A failure while drawing comes after the last step.
        let inputs = match player.call("inputs", [out.games.into(), count.min(steps).into()]) {
            Ok(inputs) => inputs,
            Err(e) => {
                // Reconstructing the moves calls start and the bot again. Report the original failure.
                let Fault::Crash(at, why) = &fault else { return Err(e) };
                let mut found = crash(at, why, count, None);
                // The seed is what such a bot can be called with again, in a test.
                let seed = if game.bot == Some(true) { format!(", with the seed {}", out.games * 1000003 + (count - 1) * 64) } else { String::new() };
                found.text = format!("{why}, on turn {count} of game {}{seed}", out.games);
                out.found = Some(found);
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
        let mut simple = player.simplify(&fault, inputs.clone(), out.games);
        player.short = None;
        let (fault, count) = match player.play("again", [simple.clone(), out.games.into()], simple.clone().object().len() as i64) {
            Some(r) if r.0.like(&fault) => r,
            _ => {
                simple = inputs;
                (fault, count)
            }
        };
        let inputs = simple;
        let script = Some(player.script(&fault, &inputs, out.games));
        out.found = Some(match &fault {
            Fault::Rule(r) => {
                let r = &game.rules[*r];
                let mut text = format!("this was true after {}", after(count));
                if let Ok(states) = player.call("states", [inputs, out.games.into()]) {
                    let states: Vec<String> = states.object().items().into_iter().map(Value::text).collect();
                    if states.iter().all(|s| s.len() < 400) {
                        text += &format!("\n    before: {}\n    after:  {}", states[0], states[1]);
                    }
                }
                Found { at: Some((r.file, r.line)), title: format!("never \"{}\"", r.title), text, script, late }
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
    pub failed: Vec<Failure>,
    pub passed: usize,
    pub cached: usize,
    /// How many games the bots played now, and how long.
    pub games: i64,
    pub seconds: f64,
}

type Failure = (Option<(usize, u32)>, String, String);

/// What a test run needs after the checked program and its hashes go away.
pub struct Games {
    game: Game,
    replays: Vec<PathBuf>,
    outside: Option<hash::Outside>,
}

impl Games {
    pub fn prepare(p: &Program, h: &hash::Hashes, paths: Result<Vec<PathBuf>, String>) -> Result<Option<Self>, Failure> {
        let replays = paths.map_err(|e| (None, e, "could not list recordings".into()))?;
        if replays.is_empty() && p.rules.is_empty() {
            return Ok(None);
        }
        let game = Game::with_hashes(p, h).map_err(|e| match p.rules.first() {
            Some((file, rule)) => (Some((*file, rule.line)), format!("never \"{}\"", rule.title), e),
            None => (None, replays[0].display().to_string(), e),
        })?;
        // A recording can use anything in the program, including a function
        // neither the game nor its rules call. Its text says which.
        let outside = (!replays.is_empty()).then(|| hash::Outside::new(p, h));
        Ok(Some(Self { game, replays, outside }))
    }
}

/// Reading a pipe as a recording could wait forever.
pub(crate) fn read_recording(path: &std::path::Path) -> std::io::Result<String> {
    if !std::fs::metadata(path)?.is_file() {
        return Err(std::io::Error::other("expected a recording file"));
    }
    std::fs::read_to_string(path)
}

type ReplayCache = std::collections::HashMap<PathBuf, (Stamp, blake3::Hash)>;

// Read once more when the time settles. Keeping the hash then doesn't change the result.
fn replay_hash(path: &std::path::Path, stamp: Stamp, cache: &mut ReplayCache) -> std::io::Result<blake3::Hash> {
    if let Some((_, hash)) = cache.get(path).filter(|(old, _)| *old == stamp) {
        return Ok(*hash);
    }
    cache.remove(path);
    let stable = settled(stamp.0);
    let hash = blake3::hash(read_recording(path)?.as_bytes());
    if stable {
        cache.insert(path.to_owned(), (stamp, hash));
    }
    Ok(hash)
}

#[test]
fn two_replays_in_one_clock_step() {
    crate::objects::temporary(|dir| {
        let path = dir.join("a.play");
        let mut cache = ReplayCache::new();
        std::fs::write(&path, "expect 1 == 1").unwrap();
        let mut stamp = crate::project::stamp(&path.metadata().unwrap()).unwrap();
        stamp.0 = std::time::SystemTime::now();
        let first = replay_hash(&path, stamp, &mut cache).unwrap();
        std::fs::write(&path, "expect 1 == 2").unwrap();
        let second = replay_hash(&path, stamp, &mut cache).unwrap();
        assert_ne!(first, second);
        stamp.0 = std::time::SystemTime::UNIX_EPOCH;
        std::fs::write(&path, [0xff; 13]).unwrap();
        assert!(replay_hash(&path, stamp, &mut cache).is_err());
        std::fs::write(&path, "expect 1 == 2").unwrap();
        assert_eq!(second, replay_hash(&path, stamp, &mut cache).unwrap());
        assert!(cache.contains_key(&path));
    }).unwrap();
}

impl Project {
    fn replays(&self) -> PathBuf {
        let dir = if self.dir.is_dir() { &self.dir } else { self.dir.parent().unwrap() };
        dir.join(FOLDER)
    }

    pub(crate) fn replay_paths(&self) -> Result<Vec<PathBuf>, String> {
        let dir = self.replays();
        let error = |e| format!("{}: {e}", dir.display());
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !dir.is_symlink() => return Ok(vec![]),
            Err(e) => return Err(error(e)),
        };
        let mut paths = vec![];
        for entry in entries {
            let path = entry.map_err(error)?.path();
            if path.extension().is_some_and(|x| x == END) {
                paths.push(path);
            }
        }
        paths.sort();
        Ok(paths)
    }

    pub(crate) fn replay_stamps(&self, cache: &mut ReplayCache) -> Result<Vec<(PathBuf, Result<blake3::Hash, std::io::ErrorKind>)>, String> {
        let paths = self.replay_paths()?;
        cache.retain(|path, _| paths.binary_search(path).is_ok());
        Ok(paths.into_iter().map(|path| {
            let hash = path.metadata().and_then(|m| replay_hash(&path, crate::project::stamp(&m)?, cache));
            (path, hash.map_err(|e| e.kind()))
        }).collect())
    }

    /// Plays the saved replays, and then lets the bots look for something new. A new replay
    /// is only saved if `save` says so.
    pub fn try_rules(&mut self, prepared: Result<Option<Games>, Failure>, work: i64, cached: bool, save: bool) -> Tried {
        let mut out = Tried::default();
        let Games { game, replays, outside } = match prepared {
            Ok(None) => return out,
            Ok(Some(games)) => games,
            Err(e) => {
                out.failed.push(e);
                return out;
            }
        };
        let mut new = vec![];
        let mut paths = replays.iter().peekable();
        while paths.peek().is_some() {
            // Bound the generated code as in map. Stop at a read error so
            // the failures before it still come first.
            let mut batch = vec![];
            let mut bytes = 0;
            let mut unreadable = None;
            for path in paths.by_ref().take(512) {
                let name = path.display().to_string();
                let text = match read_recording(path) {
                    Ok(t) => t,
                    Err(e) => {
                        unreadable = Some((None, name, e.to_string()));
                        break;
                    }
                };
                let mut key = blake3::Hasher::new();
                key.update(&game.plays).update(text.as_bytes());
                // What it calls without its name in the text: a picture draws first.
                let draws = text.contains("picture").then_some("draw");
                let outside = outside.as_ref().unwrap().of(&text, draws.into_iter().chain(["noInput"]));
                let key = *key.update(&outside).finalize().as_bytes();
                if cached && self.passed.contains(&key) {
                    out.cached += 1;
                    continue;
                }
                bytes += text.len();
                batch.push((name, text, key));
                if bytes >= 256 * 1024 {
                    break;
                }
            }
            if !batch.is_empty() {
                let scripts: Vec<_> = batch.iter().map(|(name, text, _)| (name.as_str(), text.as_str())).collect();
                let mut entries = batch.iter();
                drive::replays(self, &game, &scripts, &mut |result| {
                    let (name, _, key) = entries.next().unwrap();
                    match result {
                        Ok(()) => {
                            out.passed += 1;
                            new.push(*key);
                        }
                        Err((at, e)) => out.failed.push((at, name.clone(), e)),
                    }
                });
            }
            out.failed.extend(unreadable);
        }
        if game.rules.is_empty() {
            return self.keep(out, new, cached, save);
        }
        let mut key = blake3::Hasher::new();
        let key = *key.update(&game.hash).update(&work.to_le_bytes()).finalize().as_bytes();
        if cached && self.passed.contains(&key) {
            out.cached += game.rules.len();
        } else if out.failed.is_empty() {
            match search(self, &game, &[], GAMES, 60.0, work) {
                Err(e) => {
                    let rule = &game.rules[0];
                    out.failed.push((Some((rule.file, rule.line)), format!("never \"{}\"", rule.title), e));
                }
                Ok(s) => {
                    (out.games, out.seconds) = (s.games, s.seconds);
                    match s.found {
                        None => {
                            out.passed += game.rules.len();
                            new.push(key);
                        }
                        Some(f) => {
                            let mut text = f.text;
                            // Nobody should trust a replay that shows something else.
                            let shows = |script: &String| f.late || drive::shows(self, &game, script);
                            let script = f.script.clone().filter(shows);
                            if f.script.is_some() && script.is_none() {
                                text += "\n  Playing the same moves again doesn't show it, so there is no replay";
                            }
                            if let Some(script) = script.as_ref().filter(|_| save) {
                                let path = self.free_name(&f.title);
                                let script = format!("# recording\n# Failure {:?}\n# `{NAME} test` found this, and plays it again each time.\n{}# end recording\n", f.title, script);
                                let made = std::fs::create_dir_all(self.replays()).and_then(|_| std::fs::write(&path, script));
                                text += &match made {
                                    Ok(()) => format!("\n  To see it again: {NAME} drive {} {}", self.dir.display(), path.display()),
                                    Err(e) => format!("\n  {}: {e}", path.display()),
                                };
                            }
                            if let Some(script) = &script {
                                text += &format!("\n{}", short(script));
                            }
                            out.failed.push((f.at, f.title, text));
                        }
                    }
                }
            }
        }
        self.keep(out, new, cached, save)
    }
    /// Remembers what passed.
    fn keep(&mut self, out: Tried, new: Vec<Hash>, cached: bool, save: bool) -> Tried {
        if cached && !new.is_empty() {
            self.passed.extend(new);
            if save {
                self.save_cache();
            }
        }
        out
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
        let mut name: String = name.trim_end_matches('-').chars().take(60).collect();
        if name.is_empty() {
            name = "rule".into();
        }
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
