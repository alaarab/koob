//! Pages made of HTML. A page is two functions:
//!
//! ```js
//! function start(): App
//! function view(app: App): Html
//! ```
//!
//! Handlers in the HTML, such as `onClick={() => app.count++}`, change the state. Each becomes a
//! function of its own, and the HTML only holds which one it is and the values that it needs. So
//! `Html` is a value like any other: tests can compare it, and find and use what is in it.
use crate::check::{self, Program};
use crate::syntax::{Changing, effect_names, html, parse_own, rewrite, Block, Error, File, Func, Handler, Names, Operations, Param, Print, Sym, TypeExpr, MADE};
use std::collections::{HashMap, HashSet};

const PRELUDE: &str = include_str!("page.txt");

fn type_text(t: &TypeExpr, names: &Names) -> Option<String> {
    Some(match t {
        TypeExpr::Name(n) => names.get(*n).into(),
        TypeExpr::List(t) => format!("{}[]", type_text(t, names)?),
        TypeExpr::With(n, v) => format!("{}<{}>", names.get(*n), v.iter().map(|t| type_text(t, names)).collect::<Option<Vec<_>>>()?.join(", ")),
        TypeExpr::Map(k, v) => format!("Record<{}, {}>", type_text(k, names)?, type_text(v, names)?),
        TypeExpr::Func(..) | TypeExpr::Known(_) => return None,
    })
}

/// The state's name in `view`, and its type.
struct State {
    name: Sym,
    ty: String,
}

/// What handlers may do besides changing the state: Clock, Random and Console.
const ALLOWED: u8 = 0b1011;

/// A handler, the file that it is in, and what it takes along with the types.
struct Known<'a> {
    file: usize,
    handler: &'a Handler,
    captures: Vec<(Sym, String)>,
}

/// The type `Handler`, and all functions that need the state.
fn made(state: &State, known: &[Known], uses: u8, name: impl Fn(usize) -> String) -> String {
    let ty = &state.ty;
    let uses = if uses == 0 { String::new() } else { format!("uses {}", effect_names(uses)) };
    let mut cases = String::from("Nothing");
    let mut arms = String::from("Nothing => {}\n");
    for (i, k) in known.iter().enumerate() {
        let types: Vec<&str> = k.captures.iter().map(|c| &*c.1).collect();
        let values: Vec<String> = (0..types.len()).map(|i| format!("a{i}")).collect();
        let n = name(i);
        if types.is_empty() {
            cases += &format!(", {n}");
            arms += &format!("{n} => {{ state = {MADE}.{n}(state, event) }}\n");
        } else {
            cases += &format!(", {n}({})", types.join(", "));
            arms += &format!("{n}({0}) => {{ state = {MADE}.{n}(state, event, {0}) }}\n", values.join(", "));
        }
    }
    format!(
        r#"enum Handler {{ {cases} }}
function {MADE}.handle(state: {ty}, handler: Handler, event: Event): {ty} {uses} {{
  match (handler) {{
{arms}  }}
  return state
}}
function {MADE}.next(state: {ty}, handlers: Handler[], event: Event): {ty} {uses} {{
  state = {MADE}.handle(state, handlers[0], event)
  return state
}}
function Page.click(state: {ty}, what: string): {ty} {uses} {{
  const all = Page.nodes(view(state))
  const hit = findHit(all, what, "click", "")
  const from = all[hit.from]
  return {MADE}.handle(state, all[hit.node].handlers[hit.at], {{ ...noEvent(), checked: checkedNow(from), value: nodeValue(from, "value") }})
}}
function Page.type(state: {ty}, what: string, value: string): {ty} {uses} {{
  const all = Page.nodes(view(state))
  const hit = findHit(all, what, "input", "")
  return {MADE}.handle(state, all[hit.node].handlers[hit.at], {{ ...noEvent(), value }})
}}
function Page.press(state: {ty}, what: string, key: string): {ty} {uses} {{
  const all = Page.nodes(view(state))
  const hit = findHit(all, what, "keydown", key)
  if (hit.at < 0) return state
  return {MADE}.handle(state, all[hit.node].handlers[hit.at], {{ ...noEvent(), key, checked: all[hit.from].names.includes("checked"), value: nodeValue(all[hit.from], "value") }})
}}
"#
    )
}

/// Checks a program that has HTML in it. `files` starts with the library. What the compiler adds
/// counts as the files after those.
pub fn check(files: &[&File], names: &Names, references: bool, then: impl FnOnce(&Program)) -> Result<(), Vec<(usize, Error)>> {
    let mut names = names.clone();
    let own = files.len();
    let view = names.intern("view");
    let start = names.intern("start");
    let has = |n: Sym| files.iter().enumerate().find_map(|(i, f)| Some((i, f.funcs.iter().find(|g| g.name == n)?)));
    let Some((file, f)) = has(view) else {
        let i = files.iter().position(|f| f.page).unwrap_or(0);
        return Err(vec![(i, Error { line: 1, msg: "a program with HTML in it needs `function start(): App` and `function view(app: App): Html`".into() })]);
    };
    let wrong = |msg| vec![(file, Error { line: f.line, msg })];
    if f.params.len() != 1 || f.params[0].by_ref {
        return Err(wrong("`view` takes the page's state, as in `function view(app: App): Html`".into()));
    }
    if !f.types.is_empty() || f.takes_functions() {
        if let Some(e) = check::handler_error(f, &names) {
            return Err(vec![(file, e)]);
        }
    }
    if !f.types.is_empty() {
        return Err(wrong("`view` needs a concrete state type. Leave out the type parameters, as in `function view(app: App): Html`".into()));
    }
    let ty = type_text(&f.params[0].ty, &names).ok_or_else(|| wrong("the page's state can't contain a function. Give `view` data, as in `function view(app: App): Html`".into()))?;
    let state = State { name: f.params[0].name, ty };
    if has(start).is_none() {
        return Err(wrong(format!("a page also needs `function start(): {}`", state.ty)));
    }
    // The library calls its own functions, also where the program has some with the same names.
    let mut to = rewrite::builtins(&mut names);
    for f in &files[0].funcs {
        if let Some(n) = names.find(&names.plain(f.name)) {
            to.insert(n, f.name);
        }
    }
    // A type written back into the page can exceed a parser limit, e.g. Array<T> becomes T[].
    let parsed = |text: &str, names: &mut Names| parse_own(text, names, &Operations::new()).map_err(|e| wrong(e.msg));
    let mut prelude = parsed(PRELUDE, &mut names)?;
    // What only the library uses can have any name in the program.
    for f in &prelude.funcs {
        let n = names.get(f.name).to_string();
        if !n.contains('.') {
            to.insert(f.name, names.builtin(&n));
        }
    }
    let known = |n: &str| matches!(n, "Html" | "Event" | "Handler");
    let mut types = HashMap::new();
    for n in prelude.structs.iter().map(|s| s.name).chain(prelude.enums.iter().map(|e| e.name)) {
        let text = names.get(n).to_string();
        if !known(&text) {
            types.insert(n, names.builtin(&text));
        }
    }
    for (i, f) in files.iter().enumerate().skip(1) {
        let all = f.structs.iter().map(|s| (s.name, s.line))
            .chain(f.enums.iter().map(|e| (e.name, e.line)))
            .chain(f.consts.iter().map(|c| (c.name, c.line)))
            .chain(f.funcs.iter().map(|g| (g.name, g.line)));
        if let Some((n, line)) = all.map(|(n, line)| (names.get(n), line)).find(|n| known(n.0)) {
            return Err(vec![(i, Error { line, msg: check::belongs(n) })]);
        }
    }
    prelude = rewrite::renamed(&prelude, &to, &types, &names);
    let library = |text: &str, names: &mut Names| parsed(text, names).map(|f| rewrite::renamed(&f, &to, &HashMap::new(), names));
    prelude.file = Some(own);

    // First everything is checked but the insides of the handlers, which says what they take along.
    let mut first = library(&made(&state, &[], 0, |_| String::new()), &mut names)?;
    first.file = Some(own + 1);
    let mut captures: HashMap<Sym, Vec<(Sym, String)>> = HashMap::new();
    {
        let all: Vec<&File> = files.iter().copied().chain([&prelude, &first]).collect();
        let p = check::check_types(&all, &names, Some(state.name), false)?;
        for (n, v) in p.captures.borrow().iter() {
            captures.insert(*n, v.iter().map(|c| (c.0, p.show(c.1))).collect());
        }
    }

    // Then they become functions.
    let mut known = vec![];
    for (i, f) in files.iter().enumerate() {
        for g in &f.funcs {
            html::handlers(&g.body, &mut |h| known.push((i, h.clone(), captures[&h.name].clone())));
        }
        for t in &f.tests {
            html::handlers(&t.body, &mut |h| known.push((i, h.clone(), captures[&h.name].clone())));
        }
    }
    let known: Vec<Known> = known.iter().map(|(file, handler, captures)| Known { file: *file, handler, captures: captures.clone() }).collect();
    let effects = |h: &Handler| {
        let mut e = 0;
        let mut called = HashSet::new();
        html::calls(&h.body, &mut |n| { called.insert(n); });
        // The state and what the handler takes along are variables, whatever else has their names, unless they are called.
        for n in h.print.names.iter().filter(|&&n| called.contains(&n) || n != state.name && h.captures.iter().all(|c| c.0 != n)) {
            for f in files.iter().flat_map(|f| &f.funcs).filter(|f| f.name == *n) {
                e |= f.uses;
            }
        }
        html::calls(&h.body, &mut |n| {
            let n = names.get(n);
            e |= check::BUILTINS.iter().find(|b| b.0 == n).map_or(0, |b| b.3) | if n == "console.log" { 8 } else { 0 };
        });
        e & ALLOWED
    };
    let each: Vec<u8> = known.iter().map(|k| effects(k.handler)).collect();
    let uses = each.iter().fold(0, |a, b| a | b);
    let case = |i: usize| names.get(known[i].handler.name).to_string();
    let text = made(&state, &known, uses, case);
    // The numbers in the names depend on what was compiled before, so the hash is of other names.
    let tokens = *blake3::hash(made(&state, &known, uses, |i| format!("On{i}")).as_bytes()).as_bytes();
    let mut second = library(&text, &mut names)?;
    second.file = Some(own + 1);
    second.funcs.iter_mut().for_each(|f| f.print.tokens = tokens);
    second.enums[0].print.tokens = tokens;
    // A type of the program can have the name of a function that `library` changed.
    let types = known.iter().flat_map(|k| &k.captures).map(|c| &c.1).chain([&state.ty]);
    let mut used = vec![];
    let mut fields = HashMap::new();
    for t in types {
        let mut record = parsed(&format!("type T = {{ x: {t} }}"), &mut names)?.structs.remove(0);
        used.extend(record.print.names);
        fields.insert(t, record.fields.pop().unwrap().1);
    }
    second.funcs.iter_mut().map(|f| &mut f.print).chain(second.enums.iter_mut().map(|e| &mut e.print)).for_each(|p| p.names.extend(&used));

    let event = names.intern("event of the handler");
    let event_type = TypeExpr::Name(names.intern("Event"));
    let mut handlers: Vec<File> = vec![];
    let changing = Changing::new(files);
    for (k, uses) in known.iter().zip(&each) {
        let h = k.handler;
        let name = format!("{MADE}.{}", names.get(h.name));
        let name = names.intern(&name);
        let ty = |text: &String| fields[text].clone();
        let param = |name, ty| Param { name, ty, mutable: false, by_ref: false, default: None };
        let mut params = vec![param(state.name, ty(&state.ty)), param(h.event.unwrap_or(event), event_type.clone())];
        params.extend(k.captures.iter().map(|c| param(c.0, ty(&c.1))));
        let ret = ty(&state.ty);
        let taken: Vec<Sym> = k.captures.iter().map(|c| c.0).collect();
        let mut body: Block = h.function(state.name, &taken);
        changing.loops_in(&mut body, &mut names);
        params[0].mutable = body.changes(state.name);
        let mut print = Print { tokens: *blake3::hash(&[&h.print.tokens[..], &tokens[..]].concat()).as_bytes(), names: h.print.names.clone() };
        print.names.extend(&second.enums[0].print.names);
        let line = first_line(&body);
        let func = Func { name, line, types: vec![], params, ret: Some(ret), uses: *uses, body, export: false, declared: false, print };
        handlers.push(File { funcs: vec![func], file: Some(k.file), ..File::default() });
    }
    let all: Vec<&File> = files.iter().copied().chain([&prelude, &second]).chain(&handlers).collect();
    let p = check::check(&all, &names, Some(state.name), references)?;
    then(&p);
    Ok(())
}
fn first_line(b: &Block) -> u32 {
    b.stmts.first().map(|s| s.line).or(b.tail.as_ref().map(|e| e.line)).unwrap_or(0)
}

/// What the compiler's own parts of a page are called in messages.
pub const FILES: [&str; 2] = ["page", "page"];

/// The functions that make a program a page, if it is one.
pub fn functions(p: &Program) -> Option<Page> {
    let find = |n: &str| crate::project::entry(p, n);
    let view = find("view")?;
    // A component without side effects gives the same for the same arguments.
    let memo = (0..p.funcs.len()).filter(|&i| {
        let (f, s) = (&p.funcs[i].1, &p.signatures[i]);
        let slots: usize = s.params.iter().map(|q| p.types.slots(q.1).len()).sum();
        let named = p.names.get(f.name).starts_with(|c: char| c.is_ascii_uppercase());
        s.ret == p.signatures[view].ret && named && f.uses == 0 && (1..=24).contains(&slots) && !s.params.iter().any(|q| q.2)
    });
    Some(Page { start: find("start")?, view, next: find(&format!("{MADE}.next"))?, memo: memo.collect() })
}
pub struct Page {
    /// The functions whose results are kept from one version of the page to the next.
    pub memo: HashSet<usize>,
    pub start: usize,
    pub view: usize,
    pub next: usize,
}

/// Whether there is HTML in any of these.
pub fn used(files: &[&File]) -> bool {
    files.iter().any(|f| f.page)
}
