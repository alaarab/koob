//! Positions for the editor. Resolve lexical bindings as the parser enters
//! and leaves scopes, before lowering loops, functions and object shorthand.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Definition,
    FieldDefinition(Sym),
    Constraint(usize),
    /// All case names in an arm are matched against the same enum.
    Pattern(usize),
    Component,
    Attribute(Sym),
    Field,
    /// Index into the file's imports, before any local alias.
    Import(usize),
    Global,
    /// Index of the binding in this file, including on the binding itself.
    Local(usize),
    /// A call written with a dot. The receiver may name a namespace.
    Method(Option<Sym>),
}

pub struct Site {
    pub name: Sym,
    pub owner: usize,
    pub line: u32,
    pub column: u32,
    pub byte: usize,
    pub role: Role,
    /// Renaming the value in {x} must preserve the key.
    pub shorthand: bool,
}

/// Kept with the parsed file so unrelated edits don't rebuild it.
#[derive(Default)]
pub struct Sites {
    pub all: Vec<Site>,
    pub definitions: HashMap<Sym, usize>,
    pub annotations: HashMap<usize, TypeExpr>,
    /// Line and column of a local const and the end of a function signature.
    pub constants: HashMap<usize, (u32, u32)>,
    pub signatures: HashMap<Sym, (u32, u32)>,
    pub named: HashMap<Sym, Vec<usize>>,
    /// Only used while parsing.
    pub(super) owner: usize,
    columns: Vec<(u32, usize)>,
    locals: Vec<(Sym, usize, bool)>,
}

impl Sites {
    pub(super) fn new(src: &str, toks: &[(Tok, u32)]) -> Self {
        Self { columns: lexer::columns(src, toks), ..Self::default() }
    }
    pub(super) fn finish(&mut self) {
        self.columns = vec![];
        self.locals = vec![];
        for (i, site) in self.all.iter().enumerate() {
            self.named.entry(site.name).or_default().push(i);
            if site.role == Role::Definition {
                self.definitions.insert(site.name, i);
            }
        }
    }
}

impl Parser<'_, '_> {
    /// The token at `pos` is a name just recognized by the parser.
    fn record(&mut self, pos: usize, name: Sym, role: Role, shorthand: bool) {
        if let Some(sites) = &mut self.sites {
            sites.all.push(Site { name, owner: sites.owner, line: self.toks[pos].1, column: sites.columns[pos].0, byte: sites.columns[pos].1, role, shorthand });
        }
    }
    pub(super) fn top(&mut self, name: Sym, dotted: bool) {
        let role = if dotted { Role::Global } else { Role::Definition };
        self.record(self.pos - 1, name, role, false);
    }
    pub(super) fn imported(&mut self, name: Sym, index: usize) {
        self.record(self.pos - 1, name, Role::Import(index), false);
    }
    pub(super) fn constant(&mut self, id: usize) {
        if let Some(s) = &mut self.sites {
            let pos = self.pos - 2;
            s.constants.insert(id, (self.toks[pos].1, s.columns[pos].0));
        }
    }
    pub(super) fn signature(&mut self, name: Sym) {
        if let Some(s) = &mut self.sites {
            let pos = self.pos - 1;
            let (Tok::P(token) | Tok::Ident(token), line) = self.toks[pos] else { return };
            s.signatures.insert(name, (line, s.columns[pos].0 + token.len() as u32));
        }
    }
    pub(super) fn component_name(&mut self, name: Sym) {
        self.record(self.pos, name, Role::Component, false);
    }
    pub(super) fn attribute_name(&mut self, component: Sym, name: Sym) {
        self.record(self.pos, name, Role::Attribute(component), false);
    }
    pub(super) fn variant(&mut self, owner: Sym, name: Sym) {
        self.record(self.pos - 1, name, Role::FieldDefinition(owner), false);
    }
    pub(super) fn case_pattern(&mut self, first: usize, name: Sym) {
        self.record(self.pos - 1, name, Role::Pattern(first), false);
    }
    pub(super) fn field(&mut self, pos: usize, name: Sym, shorthand: bool) -> u32 {
        self.record(pos, name, Role::Field, shorthand);
        self.count() as u32
    }
    pub(super) fn field_definition(&mut self, role: Role, name: Sym, ty: &TypeExpr, pos: usize) {
        let id = self.count();
        self.record(pos, name, role, false);
        if let Some(s) = &mut self.sites { s.annotations.insert(id, ty.clone()); }
    }
    pub(super) fn method(&mut self, pos: usize, name: Sym, receiver: Option<Sym>) {
        self.record(pos, name, Role::Method(receiver), false);
    }
    pub(super) fn used(&mut self, name: Sym, ty: bool, shorthand: bool) {
        let Some(sites) = &self.sites else { return };
        let local = sites.locals.iter().rev().find(|t| t.0 == name && t.2 == ty);
        let role = local.map_or(Role::Global, |t| Role::Local(t.1));
        self.record(self.pos - 1, name, role, shorthand);
    }
    pub(super) fn count(&self) -> usize {
        self.sites.as_ref().map_or(0, |s| s.all.len())
    }
    pub(super) fn rewind(&mut self, count: usize) {
        if let Some(s) = &mut self.sites {
            s.all.truncate(count);
        }
    }
    pub(super) fn binding(&mut self, name: Sym, shorthand: bool) -> usize {
        let id = self.count();
        self.record(self.pos - 1, name, Role::Local(id), shorthand);
        id
    }
    pub(super) fn bind(&mut self, id: usize, ty: bool) {
        if let Some(s) = &mut self.sites {
            s.locals.push((s.all[id].name, id, ty));
        }
    }
    pub(super) fn local(&mut self, name: Sym, ty: bool) -> usize {
        let id = self.binding(name, false);
        self.bind(id, ty);
        id
    }
    pub(super) fn enter(&self) -> usize {
        self.sites.as_ref().map_or(0, |s| s.locals.len())
    }
    pub(super) fn leave(&mut self, outer: usize) {
        if let Some(s) = &mut self.sites {
            s.locals.truncate(outer);
        }
    }
}


#[cfg(live)]
pub fn valid_name(name: &str) -> bool {
    !KEYWORDS.contains(&name) && !INSTEAD.iter().any(|i| i.0 == name)
        && !name.contains(Names::TAG)
        && matches!(lex(name).as_deref(), Ok([(Tok::Ident(s), _), (Tok::End, _)]) if *s == name)
}

/// Include uses in templates and tags, but skip comments and ordinary text.
#[cfg(live)]
pub fn name_line(src: &str, name: &str) -> Option<u32> {
    lex(src).ok()?.into_iter().find_map(|(tok, line)| match tok {
        Tok::Ident(n) | Tok::Open(n) | Tok::Attr(n) | Tok::Close(n) if n == name => Some(line),
        _ => None,
    })
}

/// Whether a component's tag could give a value to the parameter `name`.
#[cfg(live)]
pub fn tag_names(src: &str, name: &str) -> bool {
    let Ok(tokens) = lex(src) else { return true };
    let component = |t: &Tok| matches!(t, Tok::Open(n) if super::html::is_component(n));
    // What stands between the tags of a component is its `children`.
    tokens.iter().any(|t| component(&t.0)) && (name == "children" || tokens.iter().any(|t| matches!(t.0, Tok::Attr(n) if n == name)))
}

/// Before the first full check, a plain top-level definition can only be
/// in a file with this identifier. Imports can change that, even in a third
/// file, so defer those projects to the ordinary check.
#[cfg(live)]
pub fn mentions(src: &str, name: &str) -> Option<bool> {
    let mut found = false;
    for (tok, _) in lex(src).ok()? {
        if let Tok::Ident(word) = tok {
            if word == "import" { return None; }
            found |= word == name;
        }
    }
    Some(found)
}
