//! Navigate a checked program without running it.
mod cache;
mod graph;
mod join;
mod parts;
mod recordings;

use crate::project::Project;
use crate::syntax::{effect_names, Effects, Func, Limit, Names, TypeExpr, RULE};
use crate::{check, modules, NAME};
use graph::Graph;
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;
use std::path::Path;

pub(crate) fn run(path: &str, args: &[String]) -> Result<(), String> {
    let cached = !args.last().is_some_and(|a| a == "--no-cache");
    let (query, tests) = match &args[..args.len() - usize::from(!cached)] {
        [flag, left, right] if flag == "--join" => return join::check(Path::new(path), left, right),
        [] => (None, false),
        [name] if !name.starts_with("--") => (Some(name), false),
        [name, flag] if !name.starts_with("--") && flag == "--tests" => (Some(name), true),
        _ => return Err(format!("usage: {NAME} map PATH [NAME [--tests]] [--no-cache] or {NAME} map PATH --join LEFT RIGHT")),
    };
    let mut p = Project::open(path, false);
    // Recordings need the source trees to check the generated driver.
    let scripts = tests && !p.replay_paths()?.is_empty();
    let index = if cached && !scripts { cache::load(&p).or_else(|| parts::independent(&p)) } else { None };
    let index = if let Some(index) = index {
        index
    } else {
        p.references = true;
        p.refresh().map_err(|e| format!("{path}: {e}"))?;
        let (view, graph) = checked(&p)?;
        // External imports aren't part of the directory scan on a warm lookup.
        if cached && p.dir.is_dir() && p.outside().is_empty() && view.definitions.len() >= cache::MINIMUM {
            cache::save(&p, p.source_hashes(), &[&cache::encode(&view, &graph)]);
        }
        vec![(view, graph)]
    };
    if let Some(name) = query {
        let mut out = String::new();
        for (view, graph) in index {
            out += &view.lookup(scripts.then_some(&mut p), &graph, name, tests)?;
        }
        if out.is_empty() { return Err(format!("no declaration named {name}")); }
        print!("{out}");
    } else {
        let mut views = index.into_iter().map(|(view, _)| view);
        let mut whole = views.next().unwrap();
        for mut v in views {
            let offset = whole.tests.len();
            for d in &mut v.definitions { d.file += offset; }
            whole.paths.truncate(1 + offset);
            whole.paths.extend(v.paths.into_iter().skip(1));
            whole.tests.extend(v.tests);
            whole.definitions.extend(v.definitions);
        }
        print!("{}", whole.page());
    }
    Ok(())
}

fn checked(p: &Project) -> Result<(View, Graph), String> {
    let mut result = None;
    p.checked(|prog| result = Some((View::new(p, prog), Graph::new(prog))))?;
    Ok(result.unwrap())
}

fn reaches(p: &check::Program, file: usize, name: &str) -> Vec<bool> {
    Graph::new(p).reaches(file, name)
}

pub(crate) fn ty(t: &TypeExpr, names: &Names) -> String {
    match t {
        TypeExpr::Name(n) => names.plain(*n),
        TypeExpr::List(t) => format!("{}[]", ty(t, names)),
        TypeExpr::Map(k, v) => format!("Record<{}, {}>", ty(k, names), ty(v, names)),
        TypeExpr::With(n, ts) => format!("{}<{}>", names.get(*n), ts.iter().map(|t| ty(t, names)).collect::<Vec<_>>().join(", ")),
        TypeExpr::Func(args, ret) => {
            let args: Vec<_> = args.iter().map(|(by_ref, t)| format!("{}{}", reference(*by_ref), ty(t, names))).collect();
            format!("({}) => {}", args.join(", "), ret.as_ref().map_or_else(|| "void".into(), |t| ty(t, names)))
        }
        TypeExpr::Known(_) => unreachable!("map shows types before specialization"),
    }
}

fn reference(by_ref: bool) -> &'static str {
    if by_ref { "ref " } else { "" }
}

pub(crate) fn signature(f: &Func, names: &Names, instances: Effects) -> String {
    let mut out = format!("function {}", names.plain(f.name));
    if !f.types.is_empty() {
        let params: Vec<_> = f.types.iter().map(|t| {
            let n = names.get(t.name);
            match &t.limit {
                Limit::Any => n.into(),
                Limit::Types(ts) => format!("{n} extends {}", ts.iter().map(|t| ty(t, names)).collect::<Vec<_>>().join(" | ")),
                Limit::Fields(fs) => {
                    let fields: Vec<_> = fs.iter().map(|(n, t)| format!("{}: {}", names.get(*n), ty(t, names))).collect();
                    format!("{n} extends {{ {} }}", fields.join(", "))
                }
            }
        }).collect();
        out += &format!("<{}>", params.join(", "));
    }
    let args: Vec<_> = f.params.iter().map(|q| {
        let default = if q.default.is_some() { " = …" } else { "" };
        format!("{}{}: {}{default}", reference(q.by_ref), names.get(q.name), ty(&q.ty, names))
    }).collect();
    write!(out, "({})", args.join(", ")).unwrap();
    if let Some(ret) = &f.ret {
        write!(out, ": {}", ty(ret, names)).unwrap();
    }
    if f.uses != 0 {
        write!(out, " uses {}", effect_names(f.uses)).unwrap();
    }
    if f.takes_functions() {
        let extra = instances & !f.uses;
        if extra != 0 {
            write!(out, " · callbacks may use {}", effect_names(extra)).unwrap();
        } else {
            out += " · effects depend on callbacks";
        }
    } else if f.uses == 0 {
        out += " · no effects";
    }
    out
}

struct Definition {
    file: usize,
    line: u32,
    name: String,
    description: String,
}

struct Import {
    file: usize,
    line: u32,
    target: usize,
    name: String,
    alias: String,
}

struct View {
    paths: Vec<String>,
    definitions: Vec<Definition>,
    imports: Vec<Import>,
    tests: Vec<usize>,
}

impl View {
    fn new(p: &Project, prog: &check::Program) -> Self {
        // A function parameter can add effects at a particular call. Show
        // the union for this declaration, keeping other files separate.
        let mut effects = HashMap::new();
        for (i, (file, f)) in prog.funcs.iter().enumerate() {
            if f.uses != 0 && prog.is_made(i) {
                *effects.entry((*file, prog.names.plain(f.name))).or_insert(0) |= f.uses;
            }
        }
        let paths = p.file_names();
        let sources: Vec<_> = p.source_hashes().map(|(path, _)| path).collect();
        let by_path: HashMap<_, _> = sources.iter().enumerate().map(|(i, path)| (modules::normal(path), i + 1)).collect();
        let mut definitions = vec![];
        let mut imports = vec![];
        let mut tests = vec![];
        let names = &p.names;
        for (file, source) in p.parsed_files() {
            tests.push(source.tests.len());
            for import in &source.imports {
                let target = by_path[&modules::target(&sources[file - 1], &import.from)];
                for &(name, alias) in &import.names {
                    imports.push(Import { file, line: import.line, target, name: names.plain(name), alias: names.plain(alias) });
                }
            }
            let rules: HashMap<_, _> = source.rules.iter().map(|r| (r.func, &r.title)).collect();
            let mut add = |line, name, description| definitions.push(Definition { file, line, name: names.plain(name), description });
            for f in &source.funcs {
                let desc = if names.get(f.name).starts_with(RULE) {
                    format!("rule {:?}", rules[&f.name])
                } else {
                    let uses = if f.takes_functions() { effects.get(&(file, names.plain(f.name))).copied().unwrap_or(0) } else { 0 };
                    signature(f, names, uses)
                };
                add(f.line, f.name, desc);
            }
            for s in &source.structs { add(s.line, s.name, format!("type {}", names.get(s.name))); }
            for e in &source.enums { add(e.line, e.name, format!("enum {}", names.get(e.name))); }
            for c in &source.consts { add(c.line, c.name, format!("const {}", names.get(c.name))); }
        }
        definitions.sort_by_key(|d| (d.file, d.line));
        View { paths, definitions, imports, tests }
    }

    fn page(&self) -> String {
        let files = self.tests.len();
        let funcs = self.definitions.iter().filter(|d| d.description.starts_with("function ")).count();
        let tests = self.tests.iter().sum::<usize>();
        let count = |n, word| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
        let mut out = format!("{} · {} · {} · {}\n", count(files, "file"), count(funcs, "function"),
            count(self.definitions.len() - funcs, "other declaration"), count(tests, "test"));
        // Show the entry points even when a long file starts with a table.
        let entry = |d: &&Definition| matches!(d.name.as_str(), "main" | "start" | "step" | "update" | "draw" | "view" | "bot" | "sound");
        let mut lines = 1;
        for d in self.definitions.iter().filter(entry).take(8) {
            let row = format!("{}:{}  {}\n", self.paths[d.file], d.line, d.description);
            if out.len() + row.len() > 1400 { break; }
            out += &row;
            lines += 1;
        }
        let mut all = self.definitions.as_slice();
        if files > 20 {
            out += "Files (declarations/tests)\n";
            lines += 1;
        }
        let mut column = 0;
        for (i, &cases) in self.tests.iter().enumerate() {
            let n = all.partition_point(|d| d.file == i + 1);
            let (here, rest) = all.split_at(n);
            all = rest;
            let mut row = self.paths[i + 1].clone();
            if files > 20 {
                write!(row, " ({n}/{cases})").unwrap();
            } else {
                let mut width = row.len();
                let mut listed = 0;
                let budget = ((3900usize.saturating_sub(out.len())) / (files - i)).max(80);
                let height = (30usize.saturating_sub(lines) / (files - i)).max(1);
                let mut rows = 1;
                for d in here {
                    let label = if d.description.starts_with("rule ") { &d.description } else { &d.name };
                    let piece = format!(" {label}:{}", d.line);
                    if row.len() + piece.len() > budget || piece.len() > 128 { break; }
                    if width + piece.len() > 128 {
                        if rows == height { break; }
                        row += "\n ";
                        width = 1;
                        rows += 1;
                    }
                    row += &piece;
                    width += piece.len();
                    listed += 1;
                }
                if listed < n { write!(row, " +{}", n - listed).unwrap(); }
                if cases > 0 { write!(row, " ({})", count(cases, "test")).unwrap(); }
            }
            let same = files > 20 && column > 0 && column + row.len() < 128;
            let extra = row.lines().count() - usize::from(same);
            if out.len() + row.len() > 3990 || lines + extra > 31 {
                writeln!(out, "… {} more files", files - i).unwrap();
                break;
            }
            if same {
                out.pop();
                out += "  ";
                column += 2;
            } else {
                column = 0;
            }
            column += row.len();
            lines += extra;
            writeln!(out, "{row}").unwrap();
        }
        out
    }

    fn lookup(&self, mut scripts: Option<&mut Project>, graph: &Graph, query: &str, tests: bool) -> Result<String, String> {
        let mut out = String::new();
        // An import renames every member with its namespace. A query for
        // the namespace alone should show all of those definitions.
        let (base, member) = query.split_once('.').unwrap_or((query, ""));
        let aliases: BTreeSet<_> = self.imports.iter().filter(|m| m.alias == base)
            .map(|m| (m.target, m.name.as_str())).collect();
        let rule = format!("rule {query:?}");
        let rules: HashMap<_, _> = self.definitions.iter().filter(|d| d.description.starts_with("rule "))
            .map(|d| (d.name.as_str(), d.description.as_str())).collect();
        for d in &self.definitions {
            let (holder, part) = d.name.split_once('.').unwrap_or((&d.name, ""));
            let matches = (member.is_empty() || part == member) && (holder == base || aliases.contains(&(d.file, holder)));
            if !matches && d.description != rule { continue; }
            writeln!(out, "{}:{}  {}", self.paths[d.file], d.line, d.description).unwrap();
            for m in self.imports.iter().filter(|m| m.target == d.file && m.name == holder) {
                let suffix = &d.name[holder.len()..];
                writeln!(out, "  imported as {}{suffix}  {}:{}", m.alias, self.paths[m.file], m.line).unwrap();
            }
            let mut users = BTreeSet::new();
            for i in graph.definitions(d.file, &d.name) {
                for &(j, line) in &graph.nodes[i].users {
                    let n = &graph.nodes[j];
                    if (1..=self.tests.len()).contains(&n.file) && !graph.tests.contains(&j) && n.name != "function" {
                        let label = rules.get(n.name.as_str()).copied().unwrap_or(&n.name);
                        users.insert((n.file, n.line, label, line));
                    }
                }
            }
            for (file, at, caller, line) in users {
                let path = &self.paths[file];
                write!(out, "  used by {caller}  {path}:{at}").unwrap();
                if line != at { write!(out, " (use {path}:{line})").unwrap(); }
                out.push('\n');
            }
            if tests {
                let seen = graph.reaches(d.file, &d.name);
                for i in graph.tests.clone().filter(|&i| seen[i]) {
                    let t = &graph.nodes[i];
                    writeln!(out, "  test {:?}  {}:{}", t.name, self.paths[t.file], t.line).unwrap();
                }
                if let Some(p) = scripts.as_deref_mut() {
                    for (path, line) in recordings::matching(p, d.file, &d.name)? {
                        writeln!(out, "  recording {path}:{line}").unwrap();
                    }
                }
            }
        }
        Ok(out)
    }
}
