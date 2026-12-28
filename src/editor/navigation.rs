//! Resolve the parser's positions through imports. A binding is identified by
//! its file and declaration, never by its spelling alone.
use super::*;
use crate::syntax::sites::{valid_name, Role, Site, Sites};
use crate::syntax::{File, Names, Sym};
use crate::{check, map, modules};

struct Document<'a> {
    number: usize,
    path: &'a Path,
    file: &'a File,
    sites: &'a Sites,
    text: &'a str,
}

struct View<'a> {
    docs: Vec<Document<'a>>,
    names: &'a Names,
    program: &'a Program,
    modules: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Place {
    doc: usize,
    index: usize,
}

#[derive(Clone, Copy)]
struct Symbol {
    definition: Place,
    /// An alias has the same definition but renames independently.
    alias: Option<(usize, Sym)>,
}

impl<'a> View<'a> {
    fn new(program: &'a Program) -> Self {
        let project = &program.project;
        let docs: Vec<_> = project.documents().map(|(number, path, file, sites, text)| {
            Document { number, path, file, sites, text }
        }).collect();
        let modules = docs.iter().any(|d| !d.file.imports.is_empty());
        Self { docs, names: &project.names, modules, program }
    }

    fn site(&self, place: Place) -> &Site {
        &self.docs[place.doc].sites.all[place.index]
    }
    fn spelling(&self, place: Place) -> &str {
        self.names.get(self.site(place).name).rsplit('.').next().unwrap()
    }
    fn range(&self, place: Place) -> Value {
        let s = self.site(place);
        let line = s.line - 1;
        json!({
            "start": {"line": line, "character": s.column},
            "end": {"line": line, "character": s.column + self.spelling(place).len() as u32},
        })
    }
    fn location(&self, place: Place) -> Value {
        json!({"uri": uri_of(self.docs[place.doc].path), "range": self.range(place)})
    }
    fn at(&self, path: &Path, pos: &Value) -> Option<Place> {
        let line = u32::try_from(pos["line"].as_u64()?).ok()?.checked_add(1)?;
        let col = u32::try_from(pos["character"].as_u64()?).ok()?;
        let doc = self.docs.iter().position(|d| d.path == path)?;
        let index = self.docs[doc].sites.all.iter().enumerate().position(|(index, s)| {
            s.line == line && s.column <= col && col - s.column <= self.spelling(Place { doc, index }).len() as u32
        })?;
        Some(Place { doc, index })
    }
    fn defined(&self, doc: usize, name: Sym) -> Option<Place> {
        Some(Place { doc, index: *self.docs[doc].sites.definitions.get(&name)? })
    }
    fn target(&self, doc: usize, from: &str) -> Option<usize> {
        let path = modules::target(self.docs[doc].path, from);
        self.docs.iter().position(|d| d.path == path)
    }
    fn global(&self, doc: usize, name: Sym) -> Option<Symbol> {
        let mut alias = None;
        let definition = if !self.modules {
            self.docs.iter().enumerate().find_map(|(i, _)| self.defined(i, name))?
        } else if let Some(place) = self.defined(doc, name) {
            place
        } else {
            let (import, original) = self.docs[doc].file.imports.iter().find_map(|import| {
                let &(n, _) = import.names.iter().find(|t| t.1 == name)?;
                Some((import, n))
            })?;
            if original != name {
                alias = Some((doc, name));
            }
            self.defined(self.target(doc, &import.from)?, original)?
        };
        Some(Symbol { definition, alias })
    }
    /// Specializations of a generic share source tokens. Keep every concrete
    /// field they name, including in the type parameter's constraint.
    fn field_targets(&self, place: Place) -> impl Iterator<Item = Place> + '_ {
        let site = self.site(place);
        let id = match site.role {
            Role::Pattern(first) | Role::Constraint(first) => first,
            _ => place.index,
        };
        let key = (self.docs[place.doc].number, id);
        self.program.fields.get(&key).into_iter().flatten().filter_map(move |&(number, owner)| {
            if !self.program.checked { return None; }
            let doc = self.docs.iter().position(|d| d.number == number)?;
            let sites = self.docs[doc].sites;
            let &index = sites.named.get(&site.name)?.iter().find(|&&i| sites.all[i].role == Role::FieldDefinition(owner))?;
            Some(Place { doc, index })
        })
    }

    fn resolve(&self, place: Place) -> Option<Symbol> {
        let doc = place.doc;
        let site = self.site(place);
        let definition = match site.role {
            Role::Definition | Role::FieldDefinition(_) => place,
            Role::Field | Role::Pattern(_) | Role::Constraint(_) => self.field_targets(place).next()?,
            Role::Method(receiver) => match self.field_targets(place).next() {
                Some(target) => target,
                None => return self.method(doc, receiver, site.name),
            },
            Role::Local(index) => Place { doc, index },
            Role::Import(i) => {
                let import = self.docs[doc].file.imports.get(i)?;
                self.defined(self.target(doc, &import.from)?, site.name)?
            }
            Role::Global | Role::Component => return self.global(doc, site.name),
            Role::Attribute(component) => {
                let function = self.global(doc, component)?.definition;
                let sites = self.docs[function.doc].sites;
                let owner = self.site(function).owner;
                let &index = sites.named.get(&site.name)?.iter().find(|&&i| {
                    sites.all[i].owner == owner && sites.annotations.contains_key(&i)
                })?;
                Place { doc: function.doc, index }
            }
        };
        Some(Symbol { definition, alias: None })
    }

    fn method(&self, doc: usize, receiver: Option<Sym>, name: Sym) -> Option<Symbol> {
        if let Some(n) = receiver {
            let full = format!("{}.{}", self.names.get(n), self.names.get(name));
            if let Some(s) = self.names.find(&full).and_then(|n| self.global(doc, n)) {
                return Some(s);
            }
        }
        self.global(doc, name)
    }
    fn description(&self, def: Place) -> String {
        let d = &self.docs[def.doc];
        let site = self.site(def);
        let name = self.names.get(site.name);
        if let Some(t) = d.sites.annotations.get(&def.index) {
            return format!("{name}: {}", map::ty(t, self.names));
        }
        if let Role::FieldDefinition(owner) = site.role {
            if let Some(en) = d.file.enums.iter().find(|e| e.name == owner) {
                if let Some((_, args)) = en.cases.iter().find(|c| c.0 == site.name) {
                    let mut text = format!("{}.{name}", self.names.get(owner));
                    if !args.is_empty() {
                        text += &format!("({})", args.iter().map(|a| map::ty(a, self.names)).collect::<Vec<_>>().join(", "));
                    }
                    return text;
                }
            }
        }
        if matches!(site.role, Role::Local(_)) {
            let lookup = |key| self.program.types.get(&(d.number, key));
            let ty = lookup(Local::Binding(def.index)).or_else(|| lookup(Local::Line(site.line, site.name)));
            if let Some(ty) = ty.filter(|_| self.program.checked) {
                return format!("{name}: {ty}");
            }
        } else if let Some(f) = d.file.funcs.iter().find(|f| f.name == site.name) {
            return map::signature(f, self.names, 0);
        }
        d.text.lines().nth((site.line - 1) as usize).unwrap_or("").trim().to_string()
    }

    /// Only look through occurrences of the source spelling and its local aliases.
    fn occurrences(&self, symbol: Symbol, rename: bool) -> Vec<Place> {
        let def = symbol.definition;
        let site = self.site(def);
        let mut places = vec![];
        for (doc, d) in self.docs.iter().enumerate() {
            if matches!(site.role, Role::Local(_)) && doc != def.doc && !d.file.page {
                continue;
            }
            let mut names = vec![site.name];
            for import in &d.file.imports {
                names.extend(import.names.iter().filter(|n| n.0 == site.name && n.0 != n.1).map(|n| n.1));
            }
            if let Some((_, part)) = self.names.get(site.name).split_once('.') {
                names.extend(self.names.find(part));
            }
            for name in names {
                for &index in d.sites.named.get(&name).into_iter().flatten() {
                    let place = Place { doc, index };
                    if self.resolve(place).is_some_and(|s| s.definition == def && (!rename || s.alias == symbol.alias))
                        || matches!(site.role, Role::FieldDefinition(_)) && self.field_targets(place).skip(1).any(|p| p == def) {
                        places.push(place);
                    }
                }
            }
        }
        places.sort_unstable_by_key(|&p| (p.doc, self.site(p).line, self.site(p).column));
        places.dedup();
        places
    }
    fn rename(&self, symbol: Symbol, new: &str, preview: &mut HashMap<PathBuf, String>) -> Result<Value, String> {
        if !valid_name(new) {
            return Err(format!("`{new}` isn't a valid name"));
        }
        let def = self.site(symbol.definition);
        // A call in a file without edits can silently change meaning even
        // when the proposed program still passes the type check.
        let project = &self.program.project;
        let saved = self.docs.iter().filter(|d| !project.open.contains_key(d.path)).map(|d| (d.path, d.text));
        for (path, text) in project.open.iter().map(|(p, t)| (p.as_path(), t.as_str())).chain(saved) {
            let line = if path.extension().is_some_and(|x| x == "play") {
                text.lines().position(|l| !l.trim_start().starts_with('#') && syntax::sites::name_line(l, new).is_some())
                    .map(|i| i as u32 + 1)
            } else {
                syntax::sites::name_line(text, new)
            };
            if let Some(line) = line {
                return Err(format!("{}:{line} already uses `{new}`", path.display()));
            }
        }
        if let Some(line) = project.library_line(new) {
            return Err(format!("prelude:{line} defines the library function `{new}`"));
        }
        if check::builtin_type(new) || check::BUILTINS.iter().any(|b| b.0 == new)
            || check::SPECIALS.iter().any(|&(n, s)| n == new && !s.replaceable()) {
            let home = self.docs[symbol.definition.doc].path;
            return Err(format!("{}:{}: {}", home.display(), def.line, check::belongs(new)));
        }
        self.check_callers(symbol)?;
        let mut changes = json!({});
        let mut replacements = Vec::new();
        for place in self.occurrences(symbol, true) {
            let doc = &self.docs[place.doc];
            if matches!(def.role, Role::FieldDefinition(_)) && self.field_targets(place).nth(1).is_some() {
                return Err("This field is shared by several types in generic code. Renaming only one would break the others".into());
            }
            let old = self.spelling(place);
            let site = self.site(place);
            if matches!(site.role, Role::Component | Role::Pattern(_)) && !new.starts_with(|c: char| c.is_ascii_uppercase()) {
                return Err("This name needs to start with an uppercase letter here".into());
            }
            let replacement = match (site.shorthand, site.role) {
                (true, Role::Field) => format!("{new}: {old}"),
                (true, _) => format!("{old}: {new}"),
                _ => new.into(),
            };
            replacements.push((place, replacement.clone()));
            let edits = &mut changes[uri_of(doc.path)];
            if edits.is_null() { *edits = json!([]); }
            edits.as_array_mut().unwrap().push(json!({"range": self.range(place), "newText": replacement}));
        }
        // Apply the same edits from the end, so earlier offsets stay valid.
        for (place, replacement) in replacements.into_iter().rev() {
            let doc = &self.docs[place.doc];
            let text = preview.entry(doc.path.to_owned()).or_insert_with(|| doc.text.to_owned());
            let from = self.site(place).byte;
            let old = self.spelling(place);
            let range = from..from + old.len();
            if text.get(range.clone()) != Some(old) { return Err("The edits overlap".into()); }
            text.replace_range(range, &replacement);
        }
        Ok(json!({"changes": changes}))
    }
}

impl Program {
    /// A jump sent together with didOpen need not wait for unrelated bodies
    /// and tests. Use the real lexer to narrow the candidates, then the same
    /// parser, scopes and declaration lookup as later requests. Keep the full
    /// update pending for diagnostics, even if this request succeeds.
    pub(super) fn first_definition(&mut self, path: &Path, pos: &Value) -> Option<Value> {
        if self.project.source_hashes().next().is_some() || self.project.open.len() != 1 || !self.project.open.contains_key(path) {
            return None;
        }
        let mut paths = vec![];
        crate::project::find(&self.project.dir, &mut paths).ok()?;
        if paths.len() < 8 { return None; }
        self.project.prime(path)?;
        let view = View::new(self);
        let place = view.at(path, pos)?;
        let site = view.site(place);
        if let Role::Local(index) = site.role {
            return Some(json!([view.location(Place { index, ..place })]));
        }
        if !matches!(site.role, Role::Definition | Role::Global) { return None; }
        let name = view.names.get(site.name);
        let name_id = site.name;
        paths.retain(|p| p != path);
        let workers = std::thread::available_parallelism().ok()?.get().min(4);
        let candidates = std::thread::scope(|scope| {
            let jobs: Vec<_> = paths.chunks(paths.len().div_ceil(workers)).map(|chunk| {
                scope.spawn(move || {
                    let mut found = vec![];
                    for path in chunk {
                        let text = std::fs::read_to_string(path).ok()?;
                        if syntax::sites::mentions(&text, name)? {
                            found.push(path);
                        }
                    }
                    Some(found)
                })
            }).collect();
            jobs.into_iter().map(|j| j.join().ok()?).collect::<Option<Vec<_>>>()
        })?;
        for p in candidates.into_iter().flatten() {
            self.project.prime(p)?;
        }
        let view = View::new(self);
        let mut found = (0..view.docs.len()).filter_map(|doc| view.defined(doc, name_id));
        let def = found.next()?;
        found.next().is_none().then(|| json!([view.location(def)]))
    }

    pub(super) fn navigate(&self, method: &str, path: &Path, q: &Value) -> Result<Value, String> {
        let view = View::new(self);
        let Some((place, symbol)) = view.at(path, &q["position"]).and_then(|p| Some((p, view.resolve(p)?))) else {
            return Ok(Value::Null);
        };
        let def = symbol.definition;
        Ok(match method {
            "textDocument/definition" if view.field_targets(place).nth(1).is_some() =>
                view.field_targets(place).map(|p| view.location(p)).collect(),
            "textDocument/definition" => json!([view.location(def)]),
            "textDocument/hover" => {
                let text = view.description(def);
                json!({"range": view.range(place), "contents": {"kind": "markdown", "value": format!("```{NAME}\n{text}\n```")}})
            }
            "textDocument/references" => view.occurrences(symbol, false).into_iter()
                .filter(|&p| p != def || q["context"]["includeDeclaration"] == true)
                .map(|p| view.location(p)).collect(),
            "textDocument/prepareRename" if self.checked => json!({"range": view.range(place), "placeholder": view.spelling(place)}),
            _ => Value::Null,
        })
    }
}

/// Use a fresh snapshot. A closed file can change without a notification,
/// and an imported file can be open in a different program.
impl Server {
    pub(super) fn rename(&mut self, path: &Path, q: &Value) -> Result<Value, String> {
        let root = self.program(path).ok_or("Open the program folder first")?.project.dir.clone();
        let top = self.top.as_deref().filter(|t| path.starts_with(t)).ok_or("Open the workspace folder before renaming")?;
        let mut p = Program::new(&root, false);
        for program in self.programs.values() {
            p.project.open.extend(program.project.open.clone());
        }
        let mut links = Vec::new();
        let mut dirs = vec![top.to_owned()];
        while let Some(dir) = dirs.pop() {
            let unread = |e| format!("Can't read {}: {e}", dir.display());
            for entry in std::fs::read_dir(&dir).map_err(unread)? {
                let entry = entry.map_err(unread)?;
                let file = entry.path();
                if matches!(entry.file_name().to_str(), Some(".git" | ".hg" | ".svn" | "node_modules" | "target" | "dist" | "out")) {
                    continue;
                }
                let meta = entry.metadata().map_err(unread)?;
                let source = file.extension().is_some_and(|x| x == NAME || x == "play");
                let meta = if meta.is_symlink() {
                    // Never walk a directory twice. A link to a source file
                    // can itself be a caller, so read it under its own name.
                    links.push(file.clone());
                    if !source { continue; }
                    match std::fs::metadata(&file) {
                        Ok(m) if m.is_dir() => continue,
                        Ok(m) => m,
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                        Err(e) => return Err(format!("Can't read link {}: {e}", file.display())),
                    }
                } else { meta };
                if meta.is_dir() {
                    dirs.push(file);
                } else if source {
                    #[cfg(unix)]
                    if std::os::unix::fs::MetadataExt::nlink(&meta) > 1 {
                        links.push(file.clone());
                    }
                    if !meta.is_file() || file.to_str().is_none() {
                        return Err(format!("Can't read {} as a source file", file.display()));
                    }
                    if !p.project.open.contains_key(&file) {
                        let text = std::fs::read_to_string(&file).map_err(|e| format!("Can't read {}: {e}", file.display()))?;
                        p.project.open.insert(file, text);
                    }
                }
            }
        }
        let mut paths: Vec<_> = p.project.open.keys().filter(|f| f.starts_with(&root) && f.extension().is_some_and(|x| x == NAME)).cloned().collect();
        paths.sort();
        p.project.refresh_files(paths.clone()).map_err(|e| format!("Can't read the program: {e}"))?;
        if let Some((file, _)) = p.project.source_hashes().find(|(f, _)| !f.starts_with(top)) {
            return Err(format!("{} is outside the workspace. Open a folder containing both programs", file.display()));
        }
        p.project.checked(|checked| record_fields(checked, &p.project.names, &mut p.fields))
            .map_err(|e| format!("Fix the program before renaming: {e}"))?;
        p.checked = true;
        let view = View::new(&p);
        let symbol = view.at(path, &q["position"]).and_then(|at| view.resolve(at)).ok_or("Can't find the definition here")?;
        let mut preview = HashMap::new();
        let edits = view.rename(symbol, q["newName"].as_str().unwrap_or(""), &mut preview)?;
        // Check both the path being edited and any other name for it.
        // A directory link may be part of an explicit import.
        if !links.is_empty() {
            let real: Vec<_> = preview.keys().filter_map(|p| p.canonicalize().ok()).collect();
            for link in links {
                if preview.keys().any(|p| p.starts_with(&link))
                    || link.canonicalize().is_ok_and(|to| real.iter().any(|p| p.starts_with(&to))) {
                    return Err(format!("{} is a link to code that would change. Rename by hand to cover every path", link.display()));
                }
            }
        }
        p.project.open.extend(preview);
        p.project.refresh_files(paths).map_err(|e| format!("Can't check the rename: {e}"))?;
        p.project.checked(|_| {}).map_err(|e| format!("This rename would break the program: {e}"))?;
        Ok(edits)
    }
}

impl View<'_> {
    fn check_callers(&self, symbol: Symbol) -> Result<(), String> {
        let def = symbol.definition;
        let site = self.site(def);
        let home = &self.docs[def.doc];
        if symbol.alias.is_some() { return Ok(()); }
        let name = self.spelling(def);
        if site.role == Role::Definition && (matches!(name, "main" | "start" | "update" | "draw" | "step" | "view" | "result")
            || home.file.funcs.iter().any(|f| f.name == site.name && f.declared)) {
            return Err(format!("Other code can call `{name}` by name. Rename it by hand"));
        }
        // A component's parameter can also occur as an attribute in a caller.
        if matches!(site.role, Role::Local(_)) && !home.file.funcs.iter().any(|f|
            self.names.get(f.name).starts_with(|c: char| c.is_ascii_uppercase()) && f.params.iter().any(|p| p.name == site.name)
        ) { return Ok(()); }
        let files: HashSet<_> = self.docs.iter().map(|d| d.path).collect();
        for (path, text) in &self.program.project.open {
            if files.contains(path.as_path()) { continue; }
            if path.extension().is_some_and(|x| x == "play") {
                if text.lines().filter(|l| !l.trim_start().starts_with('#')).any(|l| syntax::sites::mentions(l, name) != Some(false)) {
                    return Err(format!("The replay {} may use `{name}`. Rename it by hand", path.display()));
                }
                continue;
            }
            let mut names = Names::default();
            let (_, file) = syntax::parse(text, &mut names, &Default::default());
            let file = file.map_err(|e| format!("Can't read {} at line {}: {}", path.display(), e.line, e.msg))?;
            let imported = file.imports.iter().any(|i| {
                let to = modules::target(path, &i.from);
                if site.role != Role::Definition || self.names.get(site.name).contains('.') {
                    files.contains(to.as_path())
                } else {
                    to == home.path && i.names.iter().any(|&(n, _)| names.get(n) == name)
                }
            });
            if imported || file.imports.is_empty() && path.starts_with(home.path.parent().unwrap())
                && syntax::sites::mentions(text, name) != Some(false) {
                return Err(format!("{} belongs to another program that may use `{name}`. Rename it by hand", path.display()));
            }
        }
        Ok(())
    }
}
