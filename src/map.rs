//! Navigate a checked program without running it.
mod cache;
mod graph;
mod join;
mod recordings;

use crate::project::Project;
use crate::syntax::{effect_names, Func, Limit, Names, TypeExpr, RULE};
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
    let scripts = tests && !p.replay_paths().is_empty();
    let index = if cached && !scripts { cache::load(&p) } else { None };
    let (view, graph) = if let Some(index) = index {
        index
    } else {
        p.references = true;
        p.refresh().map_err(|e| format!("{path}: {e}"))?;
        let mut graph = None;
        p.checked(|prog| graph = Some(Graph::new(prog)))?;
        let graph = graph.unwrap();
        let view = View::new(&p);
        if cached { cache::save(&p, &view, &graph); }
        (view, graph)
    };
    if let Some(name) = query {
        print!("{}", view.lookup(scripts.then_some(&mut p), &graph, name, tests)?);
    } else {
        print!("{}", view.page());
    }
    Ok(())
}

fn reaches(p: &check::Program, file: usize, name: &str) -> Vec<bool> {
    Graph::new(p).reaches(file, name)
}

fn ty(t: &TypeExpr, names: &Names) -> String {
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

fn signature(f: &Func, names: &Names) -> String {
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
    if f.uses == 0 { out += " · no effects"; } else { write!(out, " uses {}", effect_names(f.uses)).unwrap(); }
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
    fn new(p: &Project) -> Self {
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
            let mut add = |line, name, description| definitions.push(Definition { file, line, name: names.plain(name), description });
            for f in &source.funcs {
                let desc = if names.get(f.name).starts_with(RULE) {
                    format!("rule {:?}", names.get(f.name).trim_start_matches(RULE))
                } else {
                    signature(f, names)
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
        let mut out = format!("{files} files · {funcs} functions · {} other declarations · {tests} tests\n", self.definitions.len() - funcs);
        let mut all = self.definitions.as_slice();
        for (i, count) in self.tests.iter().enumerate() {
            let n = all.partition_point(|d| d.file == i + 1);
            let (here, rest) = all.split_at(n);
            all = rest;
            let mut row = format!("{}  ", self.paths[i + 1]);
            let mut listed = 0;
            for d in here {
                if row.len() + d.name.len() > 145 { break; }
                write!(row, "{}:{} ", d.name, d.line).unwrap();
                listed += 1;
            }
            if listed < n { write!(row, "+{} ", n - listed).unwrap(); }
            if *count > 0 { write!(row, "({count} tests)").unwrap(); }
            if out.len() + row.len() > 3950 || i >= 30 {
                writeln!(out, "… {} more files", files - i).unwrap();
                break;
            }
            writeln!(out, "{}", row.trim_end()).unwrap();
        }
        out
    }

    fn lookup(&self, mut scripts: Option<&mut Project>, graph: &Graph, query: &str, tests: bool) -> Result<String, String> {
        let mut out = String::new();
        let aliases: BTreeSet<_> = self.imports.iter().filter(|m| m.alias == query).map(|m| (m.target, &m.name)).collect();
        for d in &self.definitions {
            if d.name != query && !aliases.contains(&(d.file, &d.name)) {
                continue;
            }
            writeln!(out, "{}:{}  {}", self.paths[d.file], d.line, d.description).unwrap();
            for m in self.imports.iter().filter(|m| m.target == d.file && m.name == d.name) {
                writeln!(out, "  imported as {}  {}:{}", m.alias, self.paths[m.file], m.line).unwrap();
            }
            let mut users = BTreeSet::new();
            for i in graph.definitions(d.file, &d.name) {
                for &(j, line) in &graph.nodes[i].users {
                    let n = &graph.nodes[j];
                    if (1..=self.tests.len()).contains(&n.file) && !graph.tests.contains(&j) {
                        users.insert((n.file, n.line, &n.name, line));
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
        if out.is_empty() { return Err(format!("no declaration named {query}")); }
        Ok(out)
    }
}
