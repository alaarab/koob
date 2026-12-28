//! Read both sides of a proposed join from Git. Match new declarations and
//! literal identifiers even if the edits are in completely different files.
use crate::{ir, syntax::{self, Expr, Kind, Names, RULE}, NAME};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

// Count occurrences within a declaration, so an unrelated edit or a new
// line above an old id doesn't make that id look new.
type Claims = BTreeMap<(String, String), Vec<u32>>;

fn literal(key: &str, value: &Expr) -> Option<String> {
    let key = key.split(['_', '.']).find_map(|word| {
        ["tag", "id", "name"].into_iter().find(|k| word.eq_ignore_ascii_case(k))
    })?;
    Some(match &value.kind {
        Kind::Int(i) => format!("{key} {i}"),
        Kind::Text(s) => format!("{key} {s:?}"),
        _ => return None,
    })
}

// Tables and functions may both contain objects nested in other values.
fn object(k: &Kind, name: &str, add: &mut impl FnMut(String, &str, u32)) {
    let Kind::Object(_, fields) = k else { return };
    for field in fields {
        if let Kind::Text(label) = &field.key.kind {
            if let Some(key) = literal(label, &field.value) {
                add(key, name, field.key.line);
            }
        }
    }
}

fn claims(src: &str) -> Result<Claims, syntax::Error> {
    let mut names = Names::default();
    let file = syntax::parse(src, &mut names, &Default::default()).1?;
    let mut out = Claims::new();
    let mut add = |key, who: &str, line| {
        out.entry((key, who.to_string())).or_default().push(line);
    };
    for c in &file.consts {
        let name = names.get(c.name);
        add(format!("name {name}"), name, c.line);
        ir::walk(&c.value, &mut |k| object(k, name, &mut add));
        if let Some(key) = literal(name, &c.value) {
            add(key, name, c.line);
        }
    }
    for f in &file.funcs {
        let name = names.get(f.name);
        if name.starts_with(RULE) {
            continue;
        }
        add(format!("name {name}"), name, f.line);
        let mut inspect = |k: &Kind| object(k, name, &mut add);
        for e in f.params.iter().filter_map(|q| q.default.as_ref()) {
            ir::walk(e, &mut inspect);
        }
        ir::walk_block(&f.body, &mut inspect);
    }
    for t in &file.structs {
        let name = names.get(t.name);
        add(format!("name {name}"), name, t.line);
        for (field, _) in &t.fields {
            add(format!("field {name}.{}", names.get(*field)), name, t.line);
        }
    }
    for e in &file.enums {
        let name = names.get(e.name);
        add(format!("name {name}"), name, e.line);
        for (case, _) in &e.cases {
            let variant = names.get(*case);
            let key = if e.strings { format!("case {name}.{variant:?}") } else { format!("case {name}.{variant}") };
            add(key, name, e.line);
        }
    }
    for test in &file.tests {
        add(format!("test {:?}", test.name), &test.name, test.line);
    }
    for rule in &file.rules {
        add(format!("rule {:?}", rule.title), &rule.title, rule.line);
    }
    Ok(out)
}

fn why(e: std::io::Error) -> String {
    format!("git: {e}")
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git").env("GIT_NO_LAZY_FETCH", "1").args(args).current_dir(root).output().map_err(why)?;
    if !out.status.success() {
        return Err(format!("git {} failed: {}", args[0], String::from_utf8_lossy(&out.stderr).trim()));
    }
    String::from_utf8(out.stdout).map_err(|_| "expected UTF-8 file names from git".into())
}

type Additions = BTreeMap<String, Vec<String>>;

fn additions(root: &Path, base: &str, tip: &str) -> Result<Additions, String> {
    let diff = git(root, &["diff-tree", "-r", "-z", "--raw", "--no-abbrev", "--no-renames",
        "--relative", base, tip, "--", &format!("*.{NAME}")])?;
    let mut added = Additions::new();
    if diff.is_empty() {
        return Ok(added);
    }

    // One Git process for all changed files. Request one blob at a time
    // to keep memory bounded by the largest file and avoid filling a pipe.
    let mut child = Command::new("git").env("GIT_NO_LAZY_FETCH", "1").args(["cat-file", "--batch"]).current_dir(root)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(why)?;
    let result = (|| {
        let mut input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let mut read = |oid: &str, path: &str| -> Result<Claims, String> {
            if oid.bytes().all(|b| b == b'0') {
                return Ok(Claims::new());
            }
            writeln!(input, "{oid}").map_err(why)?;
            let mut header = String::new();
            output.read_line(&mut header).map_err(why)?;
            let length = header.trim_end().split_once(" blob ").and_then(|(_, s)| s.parse::<u64>().ok())
                .ok_or_else(|| format!("git: missing blob for {path}"))?;
            let mut src = String::new();
            output.by_ref().take(length).read_to_string(&mut src).map_err(|e| format!("{path}: {e}"))?;
            output.read_exact(&mut [0]).map_err(why)?;
            claims(&src).map_err(|e| format!("{path}:{}: {}", e.line, e.msg))
        };
        let mut records = diff.split_terminator('\0');
        while let Some(header) = records.next() {
            let path = records.next().ok_or("missing git path")?;
            let fields: Vec<_> = header.split_ascii_whitespace().collect();
            let [before, after, old, new, status] = &fields[..] else { return Err("invalid git diff".into()) };
            if *status == "D" {
                continue;
            }
            if !matches!(*before, ":000000" | ":100644" | ":100755") || !matches!(*after, "100644" | "100755") {
                return Err(format!("expected a regular file at {path}"));
            }
            let previous = read(old, path)?;
            for ((key, who), lines) in read(new, path)? {
                let existing = previous.get(&(key.clone(), who.clone())).map_or(0, Vec::len);
                for line in lines.into_iter().skip(existing) {
                    added.entry(key.clone()).or_default().push(format!("{path}:{line} ({who})"));
                }
            }
        }
        Ok(added)
    })();
    let status = child.wait().map_err(why)?;
    if result.is_ok() && !status.success() {
        return Err("git cat-file failed".into());
    }
    result
}

pub(super) fn check(root: &Path, left: &str, right: &str) -> Result<(), String> {
    if !root.is_dir() {
        return Err("give a project directory for --join".into());
    }
    let resolve = |rev: &str| {
        git(root, &["rev-parse", "--verify", "--end-of-options", &format!("{rev}^{{commit}}")])
            .map_err(|e| format!("revision {rev}: {e}"))
    };
    let a = resolve(left)?;
    let b = resolve(right)?;
    let bases = git(root, &["merge-base", "--all", a.trim(), b.trim()])?;
    if bases.lines().count() != 1 {
        return Err("need a single common ancestor for --join".into());
    }
    let old = bases.trim();
    let first = additions(root, old, a.trim()).map_err(|e| format!("{left}: {e}"))?;
    let second = additions(root, old, b.trim()).map_err(|e| format!("{right}: {e}"))?;
    let mut conflicts = vec![];
    for (key, sites) in first {
        if let Some(others) = second.get(&key) {
            conflicts.push(format!("possible collision: {key}\n  {left}: {}\n  {right}: {}", sites.join(", "), others.join(", ")));
        }
    }
    if conflicts.is_empty() {
        println!("no collisions among new names and literal tags or ids");
        Ok(())
    } else {
        Err(conflicts.join("\n"))
    }
}
