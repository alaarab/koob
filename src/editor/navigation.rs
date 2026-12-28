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
    fn rename(&self, symbol: Symbol, new: &str) -> Result<Value, String> {
        if !valid_name(new) {
            return Err(format!("`{new}` isn't a valid name"));
        }
        let def = self.site(symbol.definition);
        let local = matches!(def.role, Role::Local(_));
        // Module linking allows a file to give a library function a private
        // meaning. Without imports the whole program has one namespace.
        if def.role == Role::Definition && !self.names.get(def.name).contains('.')
            && (check::builtin_type(new) || !self.modules && (
                check::BUILTINS.iter().any(|b| b.0 == new) ||
                check::SPECIALS.iter().any(|&(n, s)| n == new && !s.replaceable())
            )) {
            return Err(check::belongs(new));
        }
        let mut changes = json!({});
        let mut visited = HashSet::new();
        for place in self.occurrences(symbol, true) {
            let doc = &self.docs[place.doc];
            if matches!(def.role, Role::FieldDefinition(_)) && self.field_targets(place).nth(1).is_some() {
                return Err("This field is shared by several types in generic code. Renaming only one would break the others".into());
            }
            let old = self.spelling(place);
            if old != new && visited.insert(place.doc) {
                if let Some(n) = self.names.find(new) {
                    let conflict = doc.sites.named.get(&n).into_iter().flatten().any(|&i| {
                        let s = &doc.sites.all[i];
                        !local || s.owner == def.owner
                    });
                    if conflict || !local && self.global(place.doc, n).is_some() {
                        return Err(format!("`{new}` is already used here"));
                    }
                }
            }
            let site = self.site(place);
            if matches!(site.role, Role::Component | Role::Pattern(_)) && !new.starts_with(|c: char| c.is_ascii_uppercase()) {
                return Err("This name needs to start with an uppercase letter here".into());
            }
            let replacement = match (site.shorthand, site.role) {
                (true, Role::Field) => format!("{new}: {old}"),
                (true, _) => format!("{old}: {new}"),
                _ => new.into(),
            };
            let edits = &mut changes[uri_of(doc.path)];
            if edits.is_null() { *edits = json!([]); }
            edits.as_array_mut().unwrap().push(json!({"range": self.range(place), "newText": replacement}));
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
            "textDocument/rename" if self.checked => return view.rename(symbol, q["newName"].as_str().unwrap_or("")),
            _ => Value::Null,
        })
    }
}
