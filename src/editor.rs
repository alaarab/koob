//! `editor`: a language server. While you type, it checks the program and runs the tests that
//! the edit could affect, and marks mistakes and failed tests in the code. It speaks the
//! protocol that most editors know: https://microsoft.github.io/language-server-protocol
mod changes;
mod navigation;
mod repair;

use crate::check::Local;
use crate::project::{Problem, Project};
use crate::{jit, syntax, NAME};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// A test that takes longer than this fails here, so that typing never waits for long.
const TIMEOUT_MS: i64 = 500;

struct Program {
    project: Project,
    changed: bool,
    /// The files that have marks now.
    marked: HashSet<PathBuf>,
    /// Results belong only to the most recent check, including cached passes.
    hints: HashMap<PathBuf, Vec<Value>>,
    can_refresh: bool,
    fixes: HashMap<PathBuf, Vec<Value>>,
    checked: bool,
    baseline: Option<changes::Checked>,
    types: HashMap<(usize, Local), String>,
    fields: HashMap<(usize, usize), Vec<(usize, syntax::Sym)>>,
}

#[derive(Default)]
struct Server {
    top: Option<PathBuf>,
    can_refresh: bool,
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
            rx.recv_timeout(Duration::from_millis(5))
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
    crate::output(write!(out, "Content-Length: {}\r\n\r\n{m}", m.len()).and_then(|_| out.flush()));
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
            if holds_code(up) || self.programs.get(up).is_some_and(|p| p.project.open.keys().any(|f| f.parent() == Some(up))) {
                root = up;
            }
        }
        Some(self.programs.entry(root.into()).or_insert_with(|| Program::new(root, self.can_refresh)))
    }
    fn handle(&mut self, m: &Value) {
        // The client acknowledges inlay refresh requests. A response needs no reply.
        if m["method"].is_null() {
            return;
        }
        let q = &m["params"];
        let file = path_of(&q["textDocument"]["uri"]);
        let result = match (m["method"].as_str().unwrap_or(""), &file) {
            ("initialize", _) => {
                self.can_refresh = q["capabilities"]["workspace"]["inlayHint"]["refreshSupport"] == true;
                self.top = path_of(&q["workspaceFolders"][0]["uri"]).or_else(|| path_of(&q["rootUri"]));
                json!({
                    "capabilities": {
                        "textDocumentSync": { "openClose": true, "change": 1, "save": true },
                        "completionProvider": {"triggerCharacters": ["."]},
                        "definitionProvider": true,
                        "referencesProvider": true,
                        "renameProvider": { "prepareProvider": true },
                        "hoverProvider": true,
                        "inlayHintProvider": true,
                        "codeActionProvider": {"codeActionKinds": ["quickfix"]},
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
            ("textDocument/completion", Some(f)) => self.program(f)
                .and_then(|p| p.members(f, &q["position"])).unwrap_or_else(|| json!([])),
            ("textDocument/rename", Some(f)) => match self.rename(f, q) {
                Ok(result) => result,
                Err(message) => return send(json!({"id": m["id"], "error": {"code": -32602, "message": message}})),
            },
            (method @ ("textDocument/definition" | "textDocument/hover" | "textDocument/references" |
                "textDocument/prepareRename"), Some(f)) => {
                let Some(p) = self.program(f) else { return send(json!({"id": m["id"], "result": null})) };
                if p.changed && method == "textDocument/definition" {
                    if let Some(result) = p.first_definition(f, &q["position"]) {
                        return send(json!({ "id": m["id"], "result": result }));
                    }
                }
                if p.changed {
                    p.update();
                }
                match p.navigate(method, f, q) {
                    Ok(result) => result,
                    Err(message) => return send(json!({"id": m["id"], "error": {"code": -32602, "message": message}})),
                }
            }
            ("textDocument/inlayHint" | "textDocument/codeAction", Some(f)) => {
                let Some(p) = self.program(f) else { return send(json!({"id": m["id"], "result": []})) };
                if p.changed {
                    p.update();
                }
                let range = &q["range"];
                let pos = |at: &Value| (at["line"].as_u64().unwrap_or(0), at["character"].as_u64().unwrap_or(0));
                let (from, to) = (pos(&range["start"]), pos(&range["end"]));
                if m["method"] == "textDocument/inlayHint" {
                    p.hints.get(f).iter().flat_map(|v| v.iter()).filter(|h| (from..=to).contains(&pos(&h["position"]))).cloned().collect()
                } else if q["context"]["only"].as_array().is_some_and(|a| !a.iter().any(|k| k == "quickfix")) {
                    json!([])
                } else {
                    p.fixes.get(f).iter().flat_map(|v| v.iter()).filter(|action| {
                        let at = &action["diagnostics"][0]["range"];
                        pos(&at["start"]) <= to && pos(&at["end"]) >= from
                    }).cloned().collect()
                }
            }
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

}

impl Program {
    fn new(root: &Path, can_refresh: bool) -> Self {
        Program {
            project: {
                let mut project = Project::open(&root.to_string_lossy(), false);
                project.names.locate = true;
                project
            },
            changed: true,
            marked: HashSet::new(),
            checked: false,
            baseline: None,
            types: HashMap::new(),
            fields: HashMap::new(),
            hints: HashMap::new(),
            can_refresh,
            fixes: HashMap::new(),
        }
    }

    /// All of a line, without the spaces before and after it.
    fn range(&self, file: usize, line: u32) -> Value {
        let line = line.saturating_sub(1);
        let text = self.project.source_text(file);
        let text = text.lines().nth(line as usize).unwrap_or("").trim_end();
        let units = |s: &str| s.encode_utf16().count();
        let from = units(text) - units(text.trim_start());
        json!({ "start": { "line": line, "character": from }, "end": { "line": line, "character": units(text) } })
    }
    /// Checks the program, runs the tests, and sends the marks for each file.
    fn update(&mut self) {
        self.changed = false;
        self.checked = false;
        let previous = std::mem::take(&mut self.hints);
        self.fixes.clear();
        if self.project.refresh().is_err() {
            return;
        }
        let files: Vec<PathBuf> = self.project.file_names().into_iter().map(PathBuf::from).collect();

        let mut problems: Vec<(Problem, Option<String>)> = vec![];
        let mut results = vec![];
        let mut passed = vec![];
        let active = self.baseline.as_ref().and_then(|b| b.affected(&self.project));
        self.project.spelling_suggestions(active.as_deref());
        let checked = self.project.problems_in(active.as_deref(), |p| {
            match &active {
                Some(a) => {
                    self.types.retain(|(file, _), _| a.get(*file) == Some(&false));
                    self.fields.retain(|(file, _), _| a.get(*file) == Some(&false));
                }
                None => {
                    self.types.clear();
                    self.fields.clear();
                }
            }
            record_fields(p, &self.project.names, &mut self.fields);
            if let Some(locals) = &p.locals {
                for &(file, mut local, ty) in locals.borrow().iter() {
                    if let Local::Line(line, name) = local {
                        let Some(n) = self.project.names.find(&p.names.plain(name)) else { continue };
                        local = Local::Line(line, n);
                    }
                    self.types.entry((file, local)).or_insert_with(|| syntax::Names::without_tags(&p.show(ty)));
                }
            }
            // Never run tests with real effects. A pure test either passed earlier
            // with the same inputs or gets a fresh result here.
            let mut failed = HashMap::new();
            if !p.tests.is_empty() {
                (_, passed) = self.project.checked_tests(p, Instant::now(), |_| false, TIMEOUT_MS, |_, _| {}, |i, error| {
                    if let Some(problem) = error {
                        failed.insert(i, problem.text.clone());
                        problems.push((problem, Some(p.tests[i].1.name.clone())));
                    }
                });
            }
            for (i, &(file, t)) in p.tests.iter().enumerate() {
                if t.uses == 0 {
                    results.push((file, t.line, failed.remove(&i)));
                }
            }
        });
        let mut marks: HashMap<PathBuf, Vec<Value>> = self.marked.drain().map(|f| (f, vec![])).collect();
        match checked {
            Ok(()) => {
                self.checked = true;
                if active.is_none() {
                    self.baseline = changes::Checked::new(&self.project);
                } else if let Some(b) = &mut self.baseline {
                    b.advance(&self.project);
                }
                self.project.passed.extend(passed);
                for (file, line, failure) in results {
                    let path = &files[file];
                    let mut hint = json!({
                        "position": self.range(file, line)["end"], "paddingLeft": true,
                        "label": if failure.is_some() { "failed" } else { "passed" },
                    });
                    if let Some(why) = failure {
                        hint["tooltip"] = json!(why);
                    }
                    self.hints.entry(path.clone()).or_default().push(hint);
                }
            }
            Err(errors) => problems.extend(errors.into_iter().map(|e| (e, None))),
        }
        for (p, test) in problems {
            let file = &files[p.file];
            let repair = test.is_none().then(|| self.repair(&p)).flatten();
            let text = match test {
                Some(t) => format!("the test \"{t}\" failed: {}", p.text),
                None => p.text,
            };
            let range = repair.as_ref().and_then(|r| r.mark.clone()).unwrap_or_else(|| self.range(p.file, p.line));
            let mark = json!({ "range": range, "severity": 1, "source": NAME, "message": text });
            if let Some(fix) = repair {
                self.fixes.entry(file.clone()).or_default().push(json!({
                    "title": fix.title, "kind": "quickfix", "diagnostics": [mark],
                    "edit": { "changes": { (uri_of(file)): [fix.edit] } },
                }));
            }
            marks.entry(file.clone()).or_default().push(mark);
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
        // A change here can alter a result in a different editor tab.
        if self.can_refresh && previous != self.hints {
            static NEXT: AtomicUsize = AtomicUsize::new(1);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            send(json!({ "id": format!("inlay-{id}"), "method": "workspace/inlayHint/refresh" }));
        }
    }
}

fn record_fields(p: &crate::check::Program, names: &syntax::Names, targets_by_site: &mut HashMap<(usize, usize), Vec<(usize, syntax::Sym)>>) {
    if let Some(fields) = &p.fields {
        for &(file, id, owner, name) in fields.borrow().iter() {
            if let Some(n) = names.find(&p.names.plain(name)) {
                let targets = targets_by_site.entry((file, id)).or_default();
                if !targets.contains(&(owner, n)) {
                    targets.push((owner, n));
                }
            }
        }
    }
}

impl Program {
    /// Check a copy without running tests or changing marks on the real file.
    fn members(&self, path: &Path, pos: &Value) -> Option<Value> {
        use crate::check::Ty;
        use std::rc::Rc;
        let text = self.project.open.get(path).cloned().or_else(|| std::fs::read_to_string(path).ok())?;
        let (at, full, prefix) = syntax::member_source(&text, pos["line"].as_u64()? as usize, pos["character"].as_u64()? as usize)?;
        let mut project = Project::open(self.project.dir.to_str()?, false);
        project.names.locate = true;
        project.open.clone_from(&self.project.open);
        for source in [full, prefix] {
            project.open.insert(path.into(), source);
            project.refresh().ok()?;
            let target = project.documents().find(|d| d.1 == path).and_then(|(file, _, _, sites, _)| {
                let index = sites.all.iter().position(|s| s.byte == at && s.role == syntax::sites::Role::Field)?;
                Some((file, index as u32 + 1))
            });
            let Some((file, site)) = target else { continue };
            let result = Rc::new(std::cell::RefCell::new(None));
            let out = result.clone();
            project.names.member = Some((file, site, Rc::new(move |p, ty| {
                let mut items = vec![];
                let methods: &[&str] = match ty {
                    Ty::List(l) => {
                        items.push(json!({"label": "length", "kind": 10}));
                        if p.types.item(l) == Ty::Text { items.push(json!({"label": "join", "kind": 2})); }
                        &["at", "push", "pop", "shift", "splice", "slice", "map", "filter", "reduce", "forEach",
                          "sort", "sortBy", "reverse", "findIndex", "indexOf", "includes", "some", "every", "sum"]
                    }
                    Ty::Map(_) => {
                        for name in ["length", "keys", "values"] { items.push(json!({"label": name, "kind": 10})); }
                        &["get", "has"]
                    }
                    Ty::Struct(s) => {
                        for field in &p.types.structs[s as usize].fields {
                            items.push(json!({"label": p.names.plain(field.0), "kind": 5}));
                        }
                        &[]
                    }
                    _ => &[],
                };
                items.extend(methods.iter().map(|name| json!({"label": name, "kind": 2})));
                *out.borrow_mut() = Some(Value::Array(items));
            })));
            // The surrounding expression may still be incomplete or expect another type.
            let _ = project.problems(|_| {});
            if let Some(items) = result.take() { return Some(items); }
        }
        None
    }
}
