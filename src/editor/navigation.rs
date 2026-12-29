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
            // In {x}, select the value. The field can be renamed at its definition.
            !(s.shorthand && s.role == Role::Field) && s.line == line && s.column <= col && col - s.column <= self.spelling(Place { doc, index }).len() as u32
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

    /// Whether a name is local. A component's parameter can be named as an attribute in another
    /// file, even through an import alias, so this comes with the name to look for there.
    fn local(&self, at: Place) -> Option<Option<String>> {
        let Role::Local(index) = self.site(at).role else { return None };
        let doc = &self.docs[at.doc];
        let def = &doc.sites.all[index];
        let shared = doc.sites.annotations.contains_key(&index) && doc.file.exports.iter().any(|n| {
            doc.sites.definitions.get(n).is_some_and(|&i| doc.sites.all[i].owner == def.owner)
        });
        Some(shared.then(|| self.names.get(def.name).to_owned()))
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
        let home = &self.docs[symbol.definition.doc];
        let name = self.spelling(symbol.definition);
        if symbol.alias.is_none() && def.role == Role::Definition {
            if matches!(name, "main" | "start" | "update" | "draw" | "step" | "view" | "result")
                || home.file.funcs.iter().any(|f| f.name == def.name && f.declared) {
                return Err(format!("{}:{}: other code can call `{name}` by name. Rename it by hand", home.path.display(), def.line));
            }
            if let Some(line) = self.program.project.library_line(new) {
                for doc in &self.docs {
                    if let Some(at) = syntax::sites::name_line(doc.text, new) {
                        return Err(format!("{}:{at} already uses `{new}`", doc.path.display()));
                    }
                }
                return Err(format!("prelude:{line} defines the library function `{new}`"));
            }
            if check::builtin_type(new) || check::BUILTINS.iter().any(|b| b.0 == new)
                || check::SPECIALS.iter().any(|&(n, s)| n == new && !s.replaceable()) {
                return Err(format!("{}:{}: {}", home.path.display(), def.line, check::belongs(new)));
            }
        }
        if symbol.alias.is_none() && !matches!(def.role, Role::Local(_)) {
            for (path, text) in &self.program.project.open {
                if path.extension().is_some_and(|x| x == "play") {
                    if let Some(i) = text.lines().position(|l| !l.trim_start().starts_with('#') && syntax::sites::mentions(l, name) != Some(false)) {
                        return Err(format!("The replay {}:{} may use `{name}`. Rename it by hand", path.display(), i + 1));
                    }
                }
            }
        }
        let mut changes = json!({});
        let mut replacements = Vec::new();
        for place in self.occurrences(symbol, true) {
            let doc = &self.docs[place.doc];
            if matches!(def.role, Role::FieldDefinition(_)) && self.field_targets(place).nth(1).is_some() {
                return Err(format!("{}:{}: this field is shared by several types in generic code. Renaming only one would break the others",
                    doc.path.display(), self.site(place).line));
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

// A rename can move columns, but the files and the order of their name
// sites stay the same. Even {x} already has two sites, one for each role.
#[derive(PartialEq, Eq)]
enum Binding {
    Defined(Place),
    Fields(Vec<Place>),
    Other(String),
}

impl View<'_> {
    fn binding(&self, place: Place) -> Binding {
        let site = self.site(place);
        if matches!(site.role, Role::Field | Role::Method(_) | Role::Pattern(_) | Role::Constraint(_)) {
            let fields: Vec<_> = self.field_targets(place).collect();
            if !fields.is_empty() { return Binding::Fields(fields); }
        }
        match self.resolve(place) {
            Some(s) => Binding::Defined(s.definition),
            None => Binding::Other(self.names.plain(site.name)),
        }
    }
    fn bindings(&self) -> Vec<(PathBuf, Vec<Binding>)> {
        self.docs.iter().enumerate().map(|(doc, d)| {
            let sites = (0..d.sites.all.len()).map(|index| self.binding(Place { doc, index })).collect();
            (d.path.to_owned(), sites)
        }).collect()
    }
}

impl Program {
    fn check_names(&mut self) -> Result<(), String> {
        self.fields.clear();
        self.project.checked(|checked| record_fields(checked, &self.project.names, &mut self.fields))?;
        self.checked = true;
        Ok(())
    }
    fn prove_rename(&mut self, paths: &[PathBuf], edits: &HashMap<PathBuf, String>) -> Result<(), String> {
        let before = View::new(self).bindings();
        let mut original = Vec::new();
        for (path, text) in edits {
            let old = self.project.open.insert(path.clone(), text.clone()).ok_or_else(|| format!("Can't check {}", path.display()))?;
            original.push((path.clone(), old));
        }
        self.project.refresh_files(paths.to_vec()).map_err(|e| e.to_string())?;
        self.check_names()?;
        let after = View::new(self);
        if before.len() != after.docs.len() { return Err("The set of files changed".into()); }
        for (doc, (path, sites)) in before.iter().enumerate() {
            let d = &after.docs[doc];
            if path != d.path || sites.len() != d.sites.all.len() {
                return Err(format!("The names in {} no longer line up", path.display()));
            }
            for (index, old) in sites.iter().enumerate() {
                if old != &after.binding(Place { doc, index }) {
                    let s = &d.sites.all[index];
                    return Err(format!("{}:{}: `{}` would refer to a different definition", path.display(), s.line, after.names.plain(s.name)));
                }
            }
        }
        self.project.open.extend(original);
        Ok(())
    }
}

/// Whether an open file or one in the folder could name the parameter `name` in a component's tag. Its
/// tokens tell, so an unfinished program is no obstacle. A file that can't be read or has no
/// tokens could.
fn tagged(top: &Path, open: &HashMap<PathBuf, String>, name: &str) -> bool {
    let (mut pending, mut seen, mut sources) = (vec![top.to_owned()], HashSet::new(), vec![]);
    while let Some(dir) = pending.pop() {
        let Ok(target) = dir.canonicalize() else { return true };
        if !seen.insert(target) { continue; }
        let found = crate::project::find_with(&dir, &mut sources, &mut |file, kind| {
            if kind.is_symlink() && file.is_dir() { pending.push(file.to_owned()); }
            Ok(())
        });
        if found.is_err() { return true; }
    }
    // A file can be open in the editor before it is on disk.
    let names = |text: &str| syntax::sites::tag_names(text, name);
    open.values().any(|text| names(text)) || sources.iter().filter(|file| !open.contains_key(*file))
        .any(|file| std::fs::read_to_string(file).map_or(true, |text| names(&text)))
}

impl Server {
    pub(super) fn rename(&mut self, path: &Path, q: &Value) -> Result<Value, String> {
        let workspace = self.top.clone().filter(|t| path.starts_with(t)).ok_or("Open the workspace folder before renaming")?;
        let mut files = HashMap::new();
        for program in self.programs.values() {
            files.extend(program.project.open.clone());
        }
        // Check a local in its own program. A broken file or a link in
        // another program cannot affect the names in this scope.
        let mut probe = Program::new(path, false);
        probe.project.open = files;
        probe.project.refresh_files(vec![path.to_owned()]).map_err(|e| format!("Can't read {}: {e}", path.display()))?;
        let view = View::new(&probe);
        let scope = view.at(path, &q["position"]).and_then(|at| view.local(at));
        let local = scope.as_ref().is_some_and(|name| !name.as_ref().is_some_and(|n| tagged(&workspace, &probe.project.open, n)));
        let mut files = probe.project.open;
        let top = if local {
            &self.program(path).ok_or("Can't find this program")?.project.dir
        } else { &workspace };
        // Keep logical paths for relative imports. Discover linked folders
        // separately, since opening a parent program does not include them.
        let mut pending = vec![top.to_owned()];
        let mut visited = HashMap::new();
        let mut links = Vec::new();
        let mut sources = Vec::new();
        let mut replays = Vec::new();
        while let Some(dir) = pending.pop() {
            let unread = |e| format!("Can't read {}: {e}", dir.display());
            let target = dir.canonicalize().map_err(unread)?;
            // The same relative import can mean different things through
            // two directory links. Never silently skip the second caller.
            match visited.get(&target) {
                Some(true) => return Err(format!("{} is another link to a source folder. Check its imports by hand", dir.display())),
                Some(false) => continue,
                None => {}
            }
            let before = (sources.len(), pending.len(), replays.len());
            crate::project::find_with(&dir, &mut sources, &mut |file, kind| {
                if local { return Ok(()); }
                if kind.is_symlink() {
                    links.push(file.to_owned());
                    match std::fs::metadata(file) {
                        Ok(m) if m.is_dir() => pending.push(file.to_owned()),
                        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                            return Err(std::io::Error::new(e.kind(), format!("{}: {e}", file.display())));
                        }
                        _ => {}
                    }
                }
                if file.extension().is_some_and(|x| x == "play") { replays.push(file.to_owned()); }
                Ok(())
            }).map_err(unread)?;
            visited.insert(target, before != (sources.len(), pending.len(), replays.len()));
        }
        for file in sources.into_iter().chain(replays) {
            let unread = |e| format!("Can't read {}: {e}", file.display());
            let meta = std::fs::metadata(&file).map_err(unread)?;
            if !meta.is_file() || file.to_str().is_none() {
                return Err(format!("Can't read {} as a source file", file.display()));
            }
            #[cfg(unix)]
            if std::os::unix::fs::MetadataExt::nlink(&meta) > 1 { links.push(file.clone()); }
            if !files.contains_key(&file) {
                let text = std::fs::read_to_string(&file).map_err(unread)?;
                files.insert(file, text);
            }
        }

        // As when opening a file, the highest folder holding code is the
        // program root. A directory link starts a separate search.
        let code = || files.keys().filter(|f| f.starts_with(top) && f.extension().is_some_and(|x| x == NAME));
        let dirs: HashSet<_> = code().filter_map(|f| f.parent()).collect();
        let roots: HashSet<_> = links.iter().map(|p| p.as_path()).collect();
        let mut programs: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
        for file in code() {
            let mut root = file.parent().unwrap();
            for dir in root.ancestors() {
                if dirs.contains(dir) { root = dir; }
                if dir == top || roots.contains(dir) { break; }
            }
            programs.entry(root.to_owned()).or_default().push(file.clone());
        }
        let root = programs.iter().find(|(_, files)| files.iter().any(|p| p == path))
            .map(|(dir, _)| dir.clone()).ok_or_else(|| format!("Can't find {}", path.display()))?;
        let mut paths = programs.remove(&root).unwrap();
        paths.sort();
        let mut p = Program::new(&root, false);
        p.project.open = files;
        p.project.refresh_files(paths.clone()).map_err(|e| format!("Can't read {}: {e}", root.display()))?;
        if let Some((file, _)) = p.project.source_hashes().find(|(f, _)| !f.starts_with(&workspace)) {
            return Err(format!("{} is outside the workspace. Open a folder containing both programs", file.display()));
        }
        p.check_names().map_err(|e| format!("Fix the program before renaming: {e}"))?;
        let view = View::new(&p);
        let at = view.at(path, &q["position"]).ok_or("Can't find the name here")?;
        if local && view.local(at) != scope { return Err("The file changed. Try again".into()); }
        let symbol = view.resolve(at).ok_or("Can't find the definition here")?;
        let mut preview = HashMap::new();
        let edits = view.rename(symbol, q["newName"].as_str().unwrap_or(""), &mut preview)?;
        if !links.is_empty() {
            let real: Vec<_> = preview.keys().filter_map(|p| p.canonicalize().ok()).collect();
            for link in links {
                if preview.keys().any(|p| p.starts_with(&link))
                    || link.canonicalize().is_ok_and(|to| real.iter().any(|p| p.starts_with(&to))) {
                    return Err(format!("{} is a link to code that would change. Rename by hand to cover every path", link.display()));
                }
            }
        }
        p.prove_rename(&paths, &preview).map_err(|e| format!("This rename would change the program: {e}"))?;
        // Imports can reach the edited files indirectly. Let the compiler
        // load them before deciding which other programs need both checks.
        let mut files = p.project.open;
        for (dir, mut paths) in programs {
            paths.sort();
            let mut other = Program::new(&dir, false);
            other.project.open = files;
            other.project.refresh_files(paths.clone()).map_err(|e| format!("Can't read {}: {e}", dir.display()))?;
            if other.project.source_hashes().any(|(f, _)| preview.contains_key(&f))
                || other.project.documents().count() != other.project.source_hashes().count() {
                other.check_names().and_then(|_| other.prove_rename(&paths, &preview))
                    .map_err(|e| format!("Can't rename safely in another program at {}: {e}", dir.display()))?;
            }
            files = other.project.open;
        }
        Ok(edits)
    }
}
