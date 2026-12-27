//! Puts a game in a web page. A game is three functions:
//!
//! ```js
//! function start(): World
//! function update(world: World, input: Input, seconds: number): World
//! function draw(world: World) uses Canvas
//! ```
//!
//! It can have a fourth, which runs after each update:
//!
//! ```js
//! function sound(world: World) uses Sound
//! ```
use crate::check::{Program, Ty};
use crate::project::entry;
use crate::ir::Locs;
use crate::syntax::Kind;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub struct Game {
    pub start: usize,
    pub update: usize,
    pub draw: usize,
    pub sound: Option<usize>,
}

const PAGE: &str = include_str!("page.html");
const DRAW: &str = include_str!("draw.js");
const HOST: &str = concat!(include_str!("host.js"), include_str!("state.js"));
const APP: &str = include_str!("app.html");
const DOM: &str = include_str!("dom.js");
const LIVE_APP: &str = include_str!("live_app.js");
const LIVE: &str = include_str!("live.js");

pub fn functions(p: &Program) -> Result<Game, String> {
    let find = |n: &str| entry(p, n).ok_or(format!("a game needs a function `{n}`"));
    let (start, update, draw) = (find("start")?, find("update")?, find("draw")?);
    let world = p.signatures[start].ret;
    let show = p.show(world);
    if !p.signatures[start].params.is_empty() || p.types.slots(world).is_empty() {
        return Err("`start` takes no parameters, and returns the game's first state".into());
    }
    let input = p.names.find("Input").and_then(|n| p.by_name.get(&n));
    let Some(&crate::check::Global::Struct(input)) = input else { unreachable!() };
    let types = |f: usize| p.signatures[f].params.iter().map(|q| q.1).collect::<Vec<_>>();
    if types(update) != [world, Ty::Struct(input), Ty::Float] || p.signatures[update].gives() != Some(world) || p.signatures[update].refs.contains(&1) {
        return Err(format!("`update` has to be `function update(ref world: {show}, input: Input, seconds: number)`, or without `ref` and with `: {show}` at the end"));
    }
    if p.funcs[update].1.uses != 0 {
        return Err("`update` can't use side effects. Everything that it needs has to be in the state and the input".into());
    }
    if types(draw) != [world] || p.signatures[draw].gives() != Some(Ty::Unit) {
        return Err(format!("`draw` has to be `function draw(world: {show}) uses Canvas`"));
    }
    let sound = entry(p, "sound");
    if sound.is_some_and(|f| types(f) != [world] || p.signatures[f].gives() != Some(Ty::Unit)) {
        return Err(format!("`sound` has to be `function sound(world: {show}) uses Sound`"));
    }
    Ok(Game { start, update, draw, sound })
}

pub fn base64(b: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(b.len() * 4 / 3 + 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            s.push(if k <= c.len() { DIGITS[(n >> (18 - 6 * k) & 63) as usize] as char } else { '=' });
        }
    }
    s
}

const PICTURES: [(&str, &str); 6] = [
    ("png", "png"), ("jpg", "jpeg"), ("jpeg", "jpeg"), ("webp", "webp"), ("gif", "gif"), ("svg", "svg+xml"),
];

pub fn picture_kind(path: &Path) -> Option<&'static str> {
    let end = path.extension()?.to_str()?;
    PICTURES.iter().find(|k| end.eq_ignore_ascii_case(k.0)).map(|k| k.1)
}

/// The picture files in a program's folder: path, kind, and when each last changed.
pub fn picture_files(dir: &Path) -> Vec<(PathBuf, &'static str, Option<SystemTime>, u64)> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (path, Ok(m)) = (e.path(), e.metadata()) else { continue };
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if m.is_dir() {
            out.extend(picture_files(&path));
        } else if let Some(k) = picture_kind(&path) {
            out.push((path, k, m.modified().ok(), m.len()));
        }
    }
    out.sort();
    out
}
fn pictures(dir: &Path) -> String {
    let rows = picture_files(dir).into_iter().filter_map(|(path, kind, ..)| {
        let name = path.strip_prefix(dir).ok()?.to_string_lossy().into_owned();
        Some(format!("{}:\"data:image/{kind};base64,{}\"", quote(&name), base64(&std::fs::read(&path).ok()?)))
    });
    format!("{{{}}}", rows.collect::<Vec<_>>().join(","))
}

/// The style files in a program's folder.
pub fn style_files(dir: &Path) -> Vec<(PathBuf, Option<SystemTime>, u64)> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (path, Ok(m)) = (e.path(), e.metadata()) else { continue };
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if m.is_dir() {
            out.extend(style_files(&path));
        } else if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("css")) {
            out.push((path, m.modified().ok(), m.len()));
        }
    }
    out.sort();
    out
}

/// What differs between two games, as pieces of JavaScript.
pub struct Parts {
    pub title: String,
    pub width: String,
    pub height: String,
    pub locs: String,
    pub files: String,
    /// The picture files, by name.
    pub pictures: String,
    pub wasm: String,
}

/// What the game says with a constant, if it has it.
fn constant(p: &Program, name: &str) -> Option<String> {
    let i = p.consts.iter().position(|c| p.names.get(c.1.name) == name)?;
    let c = &p.consts[i];
    if p.tables.init[i].is_some() {
        let value = *p.tables.values[i].first()?;
        return match p.tables.types[i].get()? {
            Ty::Int => Some(value.to_string()),
            Ty::Float => Some(f64::from_bits(value as u64).to_string()),
            Ty::Text => {
                let obj = &p.tables.objects[value as usize];
                String::from_utf8(obj.words.iter().flat_map(|w| w.to_ne_bytes()).take(obj.len).collect()).ok()
            }
            _ => None,
        };
    }
    match &c.1.value.kind {
        Kind::Int(n) => Some(n.to_string()),
        Kind::Float((n, f)) => Some(if p.single { *f as f64 } else { *n }.to_string()),
        Kind::Text(s) => Some(s.to_string()),
        _ => None,
    }
}
/// How wide and how high the game is.
pub fn size(p: &Program) -> (f32, f32) {
    let number = |n, other| constant(p, n).and_then(|s| s.parse().ok()).unwrap_or(other);
    (number("WIDTH", 480.0), number("HEIGHT", 640.0))
}

/// The game can set its size with the constants WIDTH and HEIGHT, and its name with TITLE.
pub fn parts(p: &Program, wasm: &[u8], locs: &Locs, files: &[String], dir: &Path) -> Parts {
    let constant = |n: &str, other: &str| constant(p, n).unwrap_or(other.into());
    let rows: Vec<String> = locs.0.iter().map(|l| format!("[{},{}]", l.0, l.1)).collect();
    let names: Vec<String> = files.iter().map(|f| quote(f)).collect();
    Parts {
        title: constant("TITLE", "Game"),
        width: constant("WIDTH", "480"),
        height: constant("HEIGHT", "640"),
        locs: format!("[{}]", rows.join(",")),
        files: format!("[{}]", names.join(",")),
        pictures: pictures(dir),
        wasm: base64(wasm),
    }
}

/// A text for JavaScript and JSON, which also can't end a script element.
pub fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            '<' | '\0'..='\x1f' | '\u{2028}' | '\u{2029}' => out += &format!("\\u{:04x}", c as u32),
            _ => out.push(c),
        }
    }
    out + "\""
}

/// One file that holds everything.
pub fn page(p: &Parts, live: bool) -> String {
    let title = p.title.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;");
    // The tests also look at a game without WebGL.
    let webgl = if std::env::var_os("NO_WEBGL").is_some() { "false" } else { "true" };
    PAGE.replace("{{HOST}}", HOST)
        .replace("{{DRAW}}", &DRAW.replace("{{WEBGL}}", webgl))
        .replace("{{TITLE}}", &title)
        .replace("{{WIDTH}}", &p.width)
        .replace("{{HEIGHT}}", &p.height)
        .replace("{{LOCS}}", &p.locs)
        .replace("{{FILES}}", &p.files)
        .replace("{{PICTURES}}", if live { "{}" } else { &p.pictures })
        .replace("{{WASM}}", if live { "" } else { &p.wasm })
        .replace("{{LIVE}}\n", if live { LIVE } else { "" })
}

/// One file that holds a page made of HTML, with the styles from its folder. A `live` one comes
/// again after each save, and says so if there is a mistake.
pub fn app(p: &Program, wasm: &[u8], locs: &Locs, files: &[String], dir: &Path, live: bool) -> String {
    let parts = parts(p, wasm, locs, files, dir);
    let style: String = style_files(dir).iter().filter_map(|f| std::fs::read_to_string(&f.0).ok()).collect();
    let title = constant(p, "TITLE").unwrap_or("Page".into()).replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;");
    APP.replace("{{HOST}}", HOST)
        .replace("{{DOM}}", DOM)
        .replace("{{LIVE}}", if live { LIVE_APP } else { "const opened = () => {};" })
        .replace("{{TITLE}}", &title)
        .replace("{{STYLE}}", &style.replace("</", "<\\/"))
        .replace("{{LOCS}}", &parts.locs)
        .replace("{{FILES}}", &parts.files)
        .replace("{{PICTURES}}", &parts.pictures)
        .replace("{{WASM}}", &parts.wasm)
}
