//! `editor`: a language server. While you type, it checks the program and runs the tests that
//! the edit could affect, and marks mistakes and failed tests in the code. It speaks the
//! protocol that most editors know: https://microsoft.github.io/language-server-protocol
use crate::project::{Problem, Project};
use crate::{jit, NAME};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// A test that takes longer than this fails here, so that typing never waits for long.
const TIMEOUT_MS: i64 = 500;

struct Program {
    project: Project,
    changed: bool,
    /// The files that have marks now.
    marked: HashSet<PathBuf>,
    /// Where each name is defined, as of the last time that the program had no mistakes.
    places: HashMap<String, Vec<(PathBuf, u32)>>,
}

#[derive(Default)]
struct Server {
    top: Option<PathBuf>,
    programs: HashMap<PathBuf, Program>,
}

pub fn serve() {
    jit::init(&[]);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        while let Some(m) = receive(&mut input) {
            if tx.send(m).is_err() {
                break;
            }
        }
    });
    let mut s = Server::default();
    loop {
        let next = if s.programs.values().any(|p| p.changed) {
            rx.recv_timeout(Duration::from_millis(20))
        } else {
            rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected)
        };
        match next {
            Ok(m) if m["method"] == "exit" => return,
            Ok(m) => s.handle(&m),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                s.programs.values_mut().filter(|p| p.changed).for_each(Program::update);
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn receive(input: &mut impl BufRead) -> Option<Value> {
    let mut length = 0;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim();
        if line.is_empty() {
            break;
        }
        let (k, v) = line.split_once(':')?;
        if k.eq_ignore_ascii_case("content-length") {
            length = v.trim().parse().ok()?;
        }
    }
    let mut body = vec![];
    input.take(length).read_to_end(&mut body).ok()?;
    serde_json::from_slice(&body).ok()
}
fn send(mut m: Value) {
    m["jsonrpc"] = json!("2.0");
    let m = m.to_string();
    let mut out = std::io::stdout().lock();
    let _ = write!(out, "Content-Length: {}\r\n\r\n{m}", m.len()).and_then(|_| out.flush());
}

fn path_of(uri: &Value) -> Option<PathBuf> {
    path_in(uri.as_str()?, cfg!(windows)).map(PathBuf::from)
}
/// `file:///a%20b` as a path. On Windows, `file:///C:/a` is `C:\\a`, and `file://server/a` is `\\\\server\\a`.
fn path_in(uri: &str, windows: bool) -> Option<String> {
    let s = uri.strip_prefix("file://")?.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < s.len() {
        let hex = s.get(i + 1..i + 3).filter(|_| s[i] == b'%').and_then(|h| std::str::from_utf8(h).ok());
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(s[i]);
                i += 1;
            }
        }
    }
    let path = String::from_utf8(out).ok()?;
    if !windows {
        return Some(path);
    }
    let local = path.strip_prefix('/').filter(|p| p.as_bytes().get(1) == Some(&b':'));
    Some(local.map_or_else(|| format!("//{path}"), String::from).replace('/', "\\"))
}
fn uri_of(p: &Path) -> String {
    uri_from(&p.to_string_lossy(), cfg!(windows))
}
fn uri_from(path: &str, windows: bool) -> String {
    let mut out = String::from("file://");
    let mut path = path.to_string();
    if windows {
        path = path.replace('\\', "/");
        match path.strip_prefix("//") {
            Some(shared) => path = shared.into(),
            None => out.push('/'),
        }
    }
    for (i, &b) in path.as_bytes().iter().enumerate() {
        match b {
            b':' if windows && i == 1 => out.push(':'),
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out += &format!("%{b:02X}"),
        }
    }
    out
}

#[test]
fn paths_in_the_editor() {
    assert_eq!(path_in("https://example.com/game", false), None);
    for (windows, path, uri) in [
        (false, "/games/a b/é#.koob", "file:///games/a%20b/%C3%A9%23.koob"),
        (true, r"C:\games\a b\é#.koob", "file:///C:/games/a%20b/%C3%A9%23.koob"),
        (true, r"\\server\share\main.koob", "file://server/share/main.koob"),
    ] {
        assert_eq!(path_in(uri, windows).as_deref(), Some(path));
        assert_eq!(uri_from(path, windows), uri);
    }
    // Some editors write the drive's colon like this.
    assert_eq!(path_in("file:///c%3A/a.koob", true).as_deref(), Some(r"c:\a.koob"));
}

fn holds_code(dir: &Path) -> bool {
    let is_code = |e: std::fs::DirEntry| e.path().extension().is_some_and(|x| x == NAME);
    std::fs::read_dir(dir).is_ok_and(|d| d.flatten().any(is_code))
}

impl Server {
    /// The program that a file belongs to: its folder, or the highest one above it that
    /// also holds code, up to the folder that the editor has open.
    fn program(&mut self, file: &Path) -> Option<&mut Program> {
        let mut root = file.parent()?;
        for up in root.ancestors().skip(1) {
            if !self.top.as_ref().is_some_and(|t| up.starts_with(t)) {
                break;
            }
            if holds_code(up) {
                root = up;
            }
        }
        Some(self.programs.entry(root.into()).or_insert_with(|| Program {
            project: Project::open(&root.to_string_lossy(), false),
            changed: true,
            marked: HashSet::new(),
            places: HashMap::new(),
        }))
    }
    fn handle(&mut self, m: &Value) {
        let q = &m["params"];
        let file = path_of(&q["textDocument"]["uri"]);
        let result = match (m["method"].as_str().unwrap_or(""), &file) {
            ("initialize", _) => {
                self.top = path_of(&q["workspaceFolders"][0]["uri"]).or_else(|| path_of(&q["rootUri"]));
                json!({
                    "capabilities": {
                        "textDocumentSync": { "openClose": true, "change": 1, "save": true },
                        "definitionProvider": true,
                        "hoverProvider": true,
                    },
                    "serverInfo": { "name": NAME, "version": env!("CARGO_PKG_VERSION") },
                })
            }
            ("textDocument/didOpen", Some(f)) => {
                self.edit(f, q["textDocument"]["text"].as_str());
                Value::Null
            }
            ("textDocument/didChange", Some(f)) => {
                let all = q["contentChanges"].as_array().and_then(|c| c.last());
                self.edit(f, all.and_then(|c| c["text"].as_str()));
                Value::Null
            }
            ("textDocument/didClose", Some(f)) => {
                self.edit(f, None);
                Value::Null
            }
            ("textDocument/didSave" | "workspace/didChangeWatchedFiles", _) => {
                self.programs.values_mut().for_each(|p| p.changed = true);
                Value::Null
            }
            ("textDocument/definition", Some(f)) => self.definition(f, &q["position"]),
            ("textDocument/hover", Some(f)) => self.hover(f, &q["position"]),
            ("shutdown", _) => Value::Null,
            (_, _) if m["id"].is_null() => return,
            (name, _) => {
                let error = json!({ "code": -32601, "message": format!("{name} isn't supported") });
                return send(json!({ "id": m["id"], "error": error }));
            }
        };
        if !m["id"].is_null() {
            send(json!({ "id": m["id"], "result": result }));
        }
    }
    fn edit(&mut self, file: &Path, text: Option<&str>) {
        let Some(p) = self.program(file) else { return };
        match text {
            Some(t) => drop(p.project.open.insert(file.into(), t.into())),
            None => drop(p.project.open.remove(file)),
        }
        p.changed = true;
    }
    /// Where the name at a position is defined, which can be more than one place.
    fn found(&mut self, file: &Path, at: &Value) -> Option<(&Program, &Vec<(PathBuf, u32)>)> {
        let p = self.program(file)?;
        if p.changed {
            p.update();
        }
        let text = p.text(file);
        let line = text.lines().nth(at["line"].as_u64()? as usize)?;
        let is_name = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
        let want = at["character"].as_u64()? as usize;
        let mut units = 0;
        let at = line.char_indices().find(|(_, c)| {
            units += c.len_utf16();
            units > want
        });
        let at = at.map_or(line.len(), |c| c.0);
        let from = line.as_bytes()[..at].iter().rposition(|&c| !is_name(c)).map_or(0, |i| i + 1);
        let to = line.as_bytes()[at..].iter().position(|&c| !is_name(c)).map_or(line.len(), |i| at + i);
        let places = p.places.get(line.get(from..to)?)?;
        Some((p, places))
    }
    fn definition(&mut self, file: &Path, at: &Value) -> Value {
        let Some((p, places)) = self.found(file, at) else { return Value::Null };
        places.iter().map(|(f, line)| json!({ "uri": uri_of(f), "range": p.range(f, *line) })).collect()
    }
    /// Shows the first line of the definition, or all of a short struct or enum.
    fn hover(&mut self, file: &Path, at: &Value) -> Value {
        let Some((p, places)) = self.found(file, at) else { return Value::Null };
        let mut out = String::new();
        for (f, line) in places {
            let text = p.text(f);
            let mut lines = text.lines().skip((*line as usize).saturating_sub(1));
            let first = lines.next().unwrap_or("");
            out += &format!("```{NAME}\n");
            if (first.starts_with("struct") || first.starts_with("enum")) && !first.contains('}') {
                out += first;
                for l in lines.take(20) {
                    out += &format!("\n{l}");
                    if l.starts_with('}') {
                        break;
                    }
                }
            } else {
                out += first.trim_end().trim_end_matches('{').trim_end();
            }
            out += "\n```\n";
        }
        json!({ "contents": { "kind": "markdown", "value": out } })
    }
}

impl Program {
    fn text(&self, file: &Path) -> String {
        self.project.open.get(file).cloned().unwrap_or_else(|| std::fs::read_to_string(file).unwrap_or_default())
    }
    /// All of a line, without the spaces before and after it.
    fn range(&self, file: &Path, line: u32) -> Value {
        let line = line.saturating_sub(1);
        let text = self.text(file);
        let text = text.lines().nth(line as usize).unwrap_or("").trim_end();
        let units = |s: &str| s.encode_utf16().count();
        let from = units(text) - units(text.trim_start());
        json!({ "start": { "line": line, "character": from }, "end": { "line": line, "character": units(text) } })
    }
    /// Checks the program, runs the tests, and sends the marks for each file.
    fn update(&mut self) {
        self.changed = false;
        if self.project.refresh().is_err() {
            return;
        }
        let files: Vec<PathBuf> = self.project.file_names().into_iter().map(PathBuf::from).collect();
        let mut places = HashMap::new();
        let checked = self.project.problems(|p| {
            let mut add = |name, file: usize, line| {
                // The first file is the library, which has no place on disk.
                if file > 0 {
                    let all: &mut Vec<_> = places.entry(p.names.plain(name)).or_default();
                    if !all.contains(&(files[file].clone(), line)) {
                        all.push((files[file].clone(), line));
                    }
                }
            };
            p.generics.iter().for_each(|(i, g)| add(g.name(), *i, g.line()));
            p.funcs.iter().for_each(|(i, f)| add(f.name, *i, f.line));
            p.structs.iter().for_each(|(i, s)| add(s.name, *i, s.line));
            p.consts.iter().for_each(|&(i, c)| add(c.name, i, c.line));
            for &(i, ref e) in p.enums.iter() {
                add(e.name, i, e.line);
                e.cases.iter().for_each(|c| add(c.0, i, e.line));
            }
        });
        let mut marks: HashMap<PathBuf, Vec<Value>> = self.marked.drain().map(|f| (f, vec![])).collect();
        let mut problems: Vec<(Problem, Option<String>)> = vec![];
        match checked {
            Ok(()) => {
                self.places = places;
                // Tests that touch real files or the clock never run by themselves here.
                let _ = self.project.run_tests(Instant::now(), false, |_| false, TIMEOUT_MS, |_, _| {}, |t, p| {
                    problems.extend(p.map(|p| (p, Some(t.name.clone()))));
                });
            }
            Err(errors) => problems.extend(errors.into_iter().map(|e| (e, None))),
        }
        for (p, test) in problems {
            let file = &files[p.file];
            let text = match test {
                Some(t) => format!("the test \"{t}\" failed: {}", p.text),
                None => p.text,
            };
            marks.entry(file.clone()).or_default().push(json!({
                "range": self.range(file, p.line), "severity": 1, "source": NAME, "message": text,
            }));
        }
        for (file, marks) in marks {
            send(json!({
                "method": "textDocument/publishDiagnostics",
                "params": { "uri": uri_of(&file), "diagnostics": marks },
            }));
            if !marks.is_empty() {
                self.marked.insert(file);
            }
        }
    }
}
