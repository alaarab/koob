//! HTML in code, as in `<button class="big" onClick={() => app.count++}>Add {name}</button>`.
//!
//! Each piece becomes a value of type `Html`. It has a template, which is the part that is
//! always the same, and a list of the parts that can change:
//!
//! ```text
//! { template: "<button class=\"big\" {click}>Add {}</>", key: ..., parts: [On(...), Words(name)] }
//! ```
//!
//! So a page that changes only has to compare the parts.
use super::*;

/// Whether the last of these, which is `of`, is the one in `for (const x of`.
fn after_loop_name(out: &[(Tok, u32)]) -> bool {
    matches!(out, [.., (Tok::Ident("for"), _), (Tok::P("("), _), (Tok::Ident("const" | "let"), _), (Tok::Ident(_), _), _])
}

/// Whether a value can start here, so that `<` isn't a comparison.
pub(super) fn can_start(out: &[(Tok, u32)], line: u32) -> bool {
    match out.last() {
        None => false,
        Some((Tok::Ident("of"), _)) if after_loop_name(out) => true,
        Some(&(Tok::Ident(s), l)) => l != line || KEYWORDS.contains(&s) && !matches!(s, "true" | "false"),
        Some(&(Tok::Int(_) | Tok::Float(_) | Tok::Str(_) | Tok::Tock | Tok::P(")" | "]" | "}") | Tok::Close(_), l)) => l != line,
        _ => true,
    }
}

impl<'a> Lexer<'a> {
    fn space(&mut self) {
        self.take(|c| c.is_ascii_whitespace());
    }
    /// The name of a tag or an attribute.
    fn word(&mut self) -> &'a str {
        self.take(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b':' | b'_'))
    }
    /// Reads a tag and all that it holds, from its `<` on.
    pub(super) fn tag(&mut self) -> Res<()> {
        let first = self.line;
        self.next();
        let name = self.word();
        self.out.push((Tok::Open(name), first));
        loop {
            self.space();
            if self.eat("/>") {
                self.push(Tok::P("/>"));
                return Ok(());
            }
            if self.eat(">") {
                self.push(Tok::P(">"));
                break;
            }
            match self.peek() {
                Some(c) if c.is_ascii_alphabetic() => self.attribute()?,
                Some(b'{') => return self.fail(self.line, "write each attribute out, as in `name={value}`"),
                _ => return self.fail(self.line, format!("the tag `<{name}` isn't closed")),
            }
        }
        loop {
            let line = self.line;
            let words = self.take(|c| !matches!(c, b'<' | b'{' | b'}' | b'>'));
            if !words.is_empty() {
                self.out.push((Tok::Words(words), line));
            }
            let line = self.line;
            match self.peek() {
                None => return self.fail(first, format!("`<{name}>` has no closing `</{name}>`")),
                Some(b'{') => self.deeper(Self::hole)?,
                Some(b'<') if self.eat("</") => {
                    let closes = self.word();
                    if closes != name {
                        return self.fail(line, format!("`</{closes}>` closes `<{name}>` from line {first}, so it has to be `</{name}>`"));
                    }
                    self.space();
                    if !self.eat(">") {
                        return self.fail(self.line, format!("`</{name}` needs a `>`"));
                    }
                    self.out.push((Tok::Close(closes), line));
                    return Ok(());
                }
                Some(b'<') => self.deeper(Self::tag)?,
                Some(c) => return self.fail(line, format!("write `{{\"{0}\"}}` for a `{0}` in the text", c as char)),
            }
        }
    }
    /// `name`, `name="text"` or `name={value}`.
    fn attribute(&mut self) -> Res<()> {
        let line = self.line;
        let name = self.word();
        self.out.push((Tok::Attr(name), line));
        self.space();
        if !self.eat("=") {
            return Ok(());
        }
        self.space();
        let line = self.line;
        match self.peek() {
            Some(q @ (b'"' | b'\'')) => {
                self.next();
                let text = self.take(|c| c != q);
                if self.next().is_none() {
                    return self.fail(line, "this text has no closing quote");
                }
                self.out.push((Tok::Words(text), line));
                Ok(())
            }
            Some(b'{') => self.deeper(Self::hole),
            _ => self.fail(line, format!("`{name}` needs a value, as in `{name}=\"text\"` or `{name}={{value}}`")),
        }
    }
}

const ENTITIES: [(&str, &str); 13] = [
    ("lt", "<"), ("gt", ">"), ("amp", "&"), ("quot", "\""), ("apos", "'"), ("nbsp", "\u{a0}"), ("copy", "©"), ("times", "×"),
    ("hellip", "…"), ("mdash", "\u{2014}"), ("ndash", "\u{2013}"), ("middot", "·"), ("bull", "•"),
];

/// `&amp;` and the like as what they stand for.
fn decode(s: &str, line: u32) -> Res<String> {
    let mut out = String::new();
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out += &rest[..at];
        rest = &rest[at + 1..];
        let name = rest.split_once(';').map(|x| x.0).filter(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'#'));
        let Some(name) = name else {
            out.push('&');
            continue;
        };
        let number = name.strip_prefix("#x").map(|n| u32::from_str_radix(n, 16)).or(name.strip_prefix('#').map(|n| n.parse()));
        match (ENTITIES.iter().find(|e| e.0 == name), number.and_then(|n| n.ok()).and_then(char::from_u32)) {
            (Some(e), _) => out += e.1,
            (_, Some(c)) => out.push(c),
            _ => return Err(Error { line, msg: format!("`&{name};` isn't known here. Write the character itself") }),
        }
        rest = &rest[name.len() + 1..];
    }
    Ok(out + rest)
}
/// Text the way that templates hold it.
fn encode(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('{', "&#123;")
}
/// Line breaks in HTML are only there to lay out the code. `None` if nothing else is left.
fn trim_lines(s: &str) -> Option<String> {
    let lines: Vec<&str> = s.split('\n').collect();
    let last = lines.len() - 1;
    let kept = lines.iter().enumerate().filter_map(|(i, l)| {
        let l = if i > 0 { l.trim_start_matches([' ', '\t', '\r']) } else { l };
        let l = if i < last { l.trim_end_matches([' ', '\t', '\r']) } else { l };
        (!l.is_empty()).then_some(l)
    });
    let s = kept.collect::<Vec<_>>().join(" ");
    (!s.is_empty()).then_some(s)
}

/// What `onClick` and the like listen to in the browser. All of these go up through the page.
pub const EVENTS: [(&str, &str); 13] = [
    ("onClick", "click"), ("onDoubleClick", "dblclick"), ("onInput", "input"), ("onChange", "input"), ("onSubmit", "submit"),
    ("onKeyDown", "keydown"), ("onKeyUp", "keyup"), ("onFocus", "focusin"), ("onBlur", "focusout"), ("onPointerDown", "pointerdown"),
    ("onPointerMove", "pointermove"), ("onPointerUp", "pointerup"), ("onContextMenu", "contextmenu"),
];
/// Names that React changes, and the ones that HTML has.
const RENAMED: [(&str, &str); 4] = [("className", "class"), ("htmlFor", "for"), ("defaultValue", "value"), ("defaultChecked", "checked")];
/// Parts of SVG that are written with a dash.
const DASHED: [&str; 11] = [
    "strokeWidth", "strokeLinecap", "strokeLinejoin", "strokeDasharray", "strokeDashoffset", "strokeOpacity", "fillOpacity", "fillRule",
    "fontSize", "fontWeight", "textAnchor",
];

fn is_event(name: &str) -> bool {
    name.strip_prefix("on").is_some_and(|r| r.starts_with(|c: char| c.is_ascii_uppercase()))
}
fn attribute_name(name: &str) -> String {
    if DASHED.contains(&name) {
        return name.chars().flat_map(|c| if c.is_ascii_uppercase() { vec!['-', c.to_ascii_lowercase()] } else { vec![c] }).collect();
    }
    RENAMED.iter().find(|r| r.0 == name).map_or(name, |r| r.1).into()
}
pub(super) fn is_component(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase())
}

/// What is known so far about a piece of HTML.
#[derive(Default)]
struct Piece {
    template: String,
    parts: Vec<Expr>,
    key: Option<Expr>,
}

impl Parser<'_, '_> {
    /// A tag, with all that it holds.
    pub fn element(&mut self) -> Res<Expr> {
        self.page = true;
        self.deeper()?;
        let line = self.line();
        let Tok::Open(name) = self.peek() else { unreachable!() };
        let e = if is_component(name) {
            self.component()?
        } else {
            let mut p = Piece::default();
            self.tag(&mut p, true)?;
            self.html(p, line)
        };
        self.depth -= 1;
        Ok(e)
    }
    fn entry(&mut self, name: &str, value: Expr) -> Entry {
        Entry { name: Some(self.names.intern(name)), key: Expr::new(value.line, Kind::Text(name.into())), value }
    }
    fn html(&mut self, p: Piece, line: u32) -> Expr {
        let new = |k| Expr::new(line, k);
        let key = p.key.unwrap_or(new(Kind::Int(i64::MIN)));
        let entries = vec![
            self.entry("template", new(Kind::Text(p.template.into()))),
            self.entry("key", key),
            self.entry("parts", new(Kind::List(p.parts))),
        ];
        new(Kind::Object(None, entries))
    }
    /// The value of an attribute, after its name. Alone, it is `true`. `event` says what an arrow is.
    fn attribute(&mut self, line: u32, event: bool) -> Res<Expr> {
        match self.peek() {
            Tok::Words(s) => {
                self.pos += 1;
                Ok(Expr::new(line, Kind::Text(decode(s, line)?.into())))
            }
            Tok::P("{") => {
                self.pos += 1;
                let e = if event && matches!(self.peek(), Tok::P("(") | Tok::Ident(_)) && self.arrow_next() { self.handler()? } else { self.argument()? };
                self.need("}")?;
                Ok(e)
            }
            _ => Ok(Expr::new(line, Kind::Bool(true))),
        }
    }
    /// Adds an element that belongs to the template around it.
    fn tag(&mut self, p: &mut Piece, first: bool) -> Res<()> {
        let Tok::Open(name) = self.peek() else { unreachable!() };
        self.pos += 1;
        // Several things without an element around them get one that nobody sees.
        p.template += &if name.is_empty() { "<div style=\"display:contents\"".into() } else { format!("<{name}") };
        while let Tok::Attr(name) = self.peek() {
            let line = self.line();
            self.pos += 1;
            let braces = self.at("{");
            let value = self.attribute(line, true)?;
            if name == "key" {
                if !first {
                    return Err(Error { line, msg: "`key` belongs on the outermost element".into() });
                }
                p.key = Some(Expr::new(line, Kind::Part(Place::Key, Box::new(value))));
                continue;
            }
            if is_event(name) {
                let Some(e) = EVENTS.iter().find(|e| e.0 == name) else {
                    let all: Vec<_> = EVENTS.iter().map(|e| e.0).collect();
                    return Err(Error { line, msg: format!("there is no `{name}` here. There is {}", all.join(", ")) });
                };
                p.template += &format!(" {{{}}}", e.1);
                p.parts.push(self.part(Place::Event, value));
                continue;
            }
            if matches!(value.kind, Kind::Handler(_)) {
                return Err(Error { line, msg: format!("`{name}` can't be a function. Events have names such as `onClick`") });
            }
            if name == "style" && braces && matches!(value.kind, Kind::Object(..)) {
                return Err(Error { line, msg: "a style is a text here, as in `style=\"color: red\"` or style={`width: ${x}px`}".into() });
            }
            let name = attribute_name(name);
            match &value.kind {
                Kind::Text(s) => p.template += &format!(" {name}=\"{}\"", encode(s)),
                Kind::Int(n) => p.template += &format!(" {name}=\"{n}\""),
                // `aria-pressed="false"` says something else than no `aria-pressed`.
                Kind::Bool(b) if name.starts_with("aria-") => p.template += &format!(" {name}=\"{b}\""),
                Kind::Bool(true) => p.template += &format!(" {name}=\"\""),
                Kind::Bool(false) => {}
                _ => {
                    p.template += &format!(" {{{name}}}");
                    p.parts.push(self.part(Place::Attribute, value));
                }
            }
        }
        p.template.push('>');
        if !self.eat("/>") {
            self.need(">")?;
            while !matches!(self.peek(), Tok::Close(_)) {
                self.child(p)?;
            }
            self.pos += 1;
        }
        p.template += "</>";
        Ok(())
    }
    fn child(&mut self, p: &mut Piece) -> Res<()> {
        let line = self.line();
        match self.peek() {
            Tok::Words(s) => {
                self.pos += 1;
                if let Some(s) = trim_lines(s) {
                    p.template += &encode(&decode(&s, line)?);
                }
            }
            Tok::Open(name) if !is_component(name) => {
                self.deeper()?;
                self.tag(p, false)?;
                self.depth -= 1;
            }
            Tok::Open(_) => {
                let e = self.element()?;
                p.template += "{}";
                p.parts.push(self.part(Place::Child, e));
            }
            _ => {
                self.need("{")?;
                // Only a comment.
                if self.eat("}") {
                    return Ok(());
                }
                let e = self.expr()?;
                self.need("}")?;
                if let Kind::Text(s) = &e.kind {
                    p.template += &encode(s);
                    return Ok(());
                }
                p.template += "{}";
                p.parts.push(self.part(Place::Child, e));
            }
        }
        Ok(())
    }
    /// `c && x` shows `x` or nothing, and each side of `c ? x : y` can be of another type.
    fn part(&mut self, place: Place, e: Expr) -> Expr {
        let line = e.line;
        let new = |k| Expr::new(line, k);
        let kind = match e.kind {
            Kind::Bin(Op::And, c, x) if matches!(place, Place::Child | Place::Event) || matches!(x.kind, Kind::Text(_) | Kind::Bin(Op::Add, ..)) => {
                let none = Kind::Part(place, Box::new(new(Kind::List(vec![]))));
                Kind::If(c, value_block(self.part(place, *x)), Some(value_block(new(none))))
            }
            Kind::If(c, mut a, Some(mut b)) if a.tail.is_some() && b.tail.is_some() => {
                for b in [&mut a, &mut b] {
                    let e = b.tail.take().unwrap();
                    b.tail = Some(Box::new(self.part(place, *e)));
                }
                Kind::If(c, a, Some(b))
            }
            k => Kind::Part(place, Box::new(Expr { kind: k, ..e })),
        };
        new(kind)
    }
    /// `<Name a={x}>...</Name>`, which calls a function.
    fn component(&mut self) -> Res<Expr> {
        let line = self.line();
        let Tok::Open(name) = self.peek() else { unreachable!() };
        let component = self.names.intern(name);
        self.component_name(component);
        self.pos += 1;
        let (mut args, mut key): (Vec<(Sym, Expr)>, _) = (vec![], None);
        while let Tok::Attr(a) = self.peek() {
            let line = self.line();
            let sym = self.names.intern(a);
            if a != "key" { self.attribute_name(component, sym); }
            self.pos += 1;
            // `row={x => <li>{x}</li>}` is a function for the component, and not something that a page does later.
            let value = self.attribute(line, a.starts_with("on"))?;
            if a == "key" {
                key = Some(Expr::new(line, Kind::Part(Place::Key, Box::new(value))));
            } else if args.iter().any(|x| x.0 == sym) {
                return Err(Error { line, msg: format!("`{a}` is given twice") });
            } else {
                args.push((sym, value));
            }
        }
        if !self.eat("/>") {
            self.need(">")?;
            let mut p = Piece { template: "<div style=\"display:contents\">".into(), ..Piece::default() };
            while !matches!(self.peek(), Tok::Close(_)) {
                self.child(&mut p)?;
            }
            self.component_name(component);
            self.pos += 1;
            p.template += "</>";
            let children = self.html(p, line);
            let name = self.names.intern("children");
            if args.iter().any(|x| x.0 == name) {
                return Err(Error { line, msg: "`children` is given twice: as an attribute, and between the tags".into() });
            }
            args.push((name, children));
        }
        let call = Expr::new(line, Kind::Component(component, args));
        let Some(key) = key else { return Ok(call) };
        let key = self.entry("key", key);
        Ok(Expr::new(line, Kind::Object(Some(Box::new(call)), vec![key])))
    }
    /// `() => app.count++` or `e => { ... }`.
    pub(super) fn handler(&mut self) -> Res<Expr> {
        let (line, start) = (self.line(), self.pos);
        let outside = self.enter();
        let parameter = |p: &mut Self| {
            let n = p.name()?;
            p.local(n, false);
            Ok(n)
        };
        let mut names = if self.eat("(") { self.list(")", parameter)? } else { vec![parameter(self)?] };
        if names.len() > 1 {
            return Err(Error { line, msg: "a handler gets one value, the event, as in `e => app.text = e.value`".into() });
        }
        self.need("=>")?;
        let mut body = if self.at("{") {
            self.action()?
        } else {
            let line = self.line();
            let (kind, _) = self.simple(line)?;
            let kind = if let StmtKind::Expr(e) = kind { self.discard_expr(e) } else { kind };
            Block { stmts: vec![Stmt { line, kind }], tail: None }
        };
        self.leave(outside);
        let event = names.pop();
        let mut captures: Vec<(Sym, Expr)> = vec![];
        let names = &mut *self.names;
        free(&mut body, &mut event.into_iter().collect(), &mut |e| {
            let name = names.intern(&path(e, names).unwrap());
            if !captures.iter().any(|c| c.0 == name) {
                captures.push((name, e.clone()));
            }
            e.kind = Kind::Var(name);
        });
        let print = self.print(start);
        Ok(Expr::new(line, Kind::Handler(Box::new(Handler { name: self.names.handler(), event, captures, body, print }))))
    }
}

/// `a.b.c` as a text.
fn path(e: &Expr, names: &Names) -> Option<String> {
    match &e.kind {
        Kind::Var(n) => Some(names.get(*n).into()),
        Kind::Field(x, f) => Some(format!("{}.{}", path(x, names)?, names.get(*f))),
        _ => None,
    }
}

/// Calls `f` with each variable from outside of the block, along with the fields after it.
fn free(b: &mut Block, bound: &mut Vec<Sym>, f: &mut impl FnMut(&mut Expr)) {
    let depth = bound.len();
    for s in &mut b.stmts {
        free_stmt(s, bound, f);
    }
    if let Some(e) = &mut b.tail {
        free_expr(e, bound, f);
    }
    bound.truncate(depth);
}
fn free_stmt(s: &mut Stmt, bound: &mut Vec<Sym>, f: &mut impl FnMut(&mut Expr)) {
    match &mut s.kind {
        StmtKind::Let { name, value, .. } => {
            free_expr(value, bound, f);
            bound.push(*name);
        }
        StmtKind::Assign(a, _, b) => {
            free_expr(a, bound, f);
            free_expr(b, bound, f);
        }
        StmtKind::Mutate(a, _, b) => {
            free_expr(a, bound, f);
            b.iter_mut().for_each(|b| free_expr(b, bound, f));
        }
        StmtKind::While(c, b, step) => {
            free_expr(c, bound, f);
            free(b, bound, f);
            step.iter_mut().for_each(|s| free_stmt(s, bound, f));
        }
        StmtKind::For(n, list, b) => {
            free_expr(list, bound, f);
            bound.push(*n);
            free(b, bound, f);
            bound.pop();
        }
        StmtKind::Return(Some(e)) | StmtKind::Expect(e) | StmtKind::Expr(e) => free_expr(e, bound, f),
        StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
    }
}
fn free_expr(e: &mut Expr, bound: &mut Vec<Sym>, f: &mut impl FnMut(&mut Expr)) {
    fn start(e: &Expr) -> Option<Sym> {
        match &e.kind {
            Kind::Var(n) => Some(*n),
            Kind::Field(x, _) => start(x),
            _ => None,
        }
    }
    if let Some(n) = start(e) {
        if !bound.contains(&n) {
            f(e);
        }
        return;
    }
    let depth = bound.len();
    match &mut e.kind {
        Kind::Int(_) | Kind::Float(_) | Kind::Bool(_) | Kind::Text(_) | Kind::Var(_) => {}
        Kind::Call(_, v) | Kind::Method(_, v) | Kind::List(v) => v.iter_mut().for_each(|e| free_expr(e, bound, f)),
        Kind::Component(_, v) => v.iter_mut().for_each(|e| free_expr(&mut e.1, bound, f)),
        Kind::Handler(h) => h.captures.iter_mut().for_each(|c| free_expr(&mut c.1, bound, f)),
        Kind::Object(x, v) => {
            x.iter_mut().for_each(|x| free_expr(x, bound, f));
            for x in v {
                if x.name.is_none() {
                    free_expr(&mut x.key, bound, f);
                }
                free_expr(&mut x.value, bound, f);
            }
        }
        Kind::Each(names, body) => {
            bound.extend(names.iter());
            free_expr(body, bound, f);
        }
        Kind::Field(e, _) | Kind::Neg(e) | Kind::SortKey(_, e) | Kind::Not(e) | Kind::Spread(e) | Kind::Part(_, e) | Kind::With(e, _) | Kind::EmptyLike(e) => free_expr(e, bound, f),
        Kind::Index(a, b, _) | Kind::FromEnd(a, b) | Kind::Bin(_, a, b) => {
            free_expr(a, bound, f);
            free_expr(b, bound, f);
        }
        Kind::If(c, a, b) => {
            free_expr(c, bound, f);
            free(a, bound, f);
            b.iter_mut().for_each(|b| free(b, bound, f));
        }
        Kind::Block(b) => free(b, bound, f),
        Kind::Match(x, arms) => {
            free_expr(x, bound, f);
            for a in arms {
                for p in &a.patterns {
                    match p {
                        Pattern::Any(n) => bound.extend(n),
                        Pattern::Case(_, Some(names), _) => bound.extend(names.iter().flatten()),
                        _ => {}
                    }
                }
                free(&mut a.body, bound, f);
                bound.truncate(depth);
            }
        }
    }
    bound.truncate(depth);
}

impl Handler {
    /// The body as a function's, where `state` is a variable, and names that don't stand for a
    /// captured value are what they were. `return` gives back the state.
    pub fn function(&self, state: Sym, captured: &[Sym]) -> Block {
        let mut body = self.body.clone();
        for (n, e) in &self.captures {
            if !captured.contains(n) {
                replace(&mut body, *n, &e.kind);
            }
        }
        returns(&mut body, state);
        let line = body.stmts.last().map_or(0, |s| s.line);
        body.tail = Some(Box::new(Expr::new(line, Kind::Var(state))));
        body
    }
}
fn returns(b: &mut Block, state: Sym) {
    fn expr(e: &mut Expr, state: Sym) {
        match &mut e.kind {
            Kind::If(_, a, b) => {
                returns(a, state);
                b.iter_mut().for_each(|b| returns(b, state));
            }
            Kind::Block(b) => returns(b, state),
            Kind::Match(_, arms) => arms.iter_mut().for_each(|a| returns(&mut a.body, state)),
            _ => {}
        }
    }
    for s in &mut b.stmts {
        let line = s.line;
        match &mut s.kind {
            StmtKind::Return(e @ None) => *e = Some(Expr::new(line, Kind::Var(state))),
            StmtKind::While(_, b, _) | StmtKind::For(_, _, b) => returns(b, state),
            StmtKind::Expr(e) => expr(e, state),
            _ => {}
        }
    }
    b.tail.iter_mut().for_each(|e| expr(e, state));
}
/// Calls `f` with each handler in a block.
pub fn handlers(b: &Block, f: &mut impl FnMut(&Handler)) {
    crate::ir::walk_block(b, &mut |k| {
        if let Kind::Handler(h) = k {
            f(h);
        }
    });
}
/// Calls `f` with the name of each function that a block calls.
pub fn calls(b: &Block, f: &mut impl FnMut(Sym)) {
    crate::ir::walk_block(b, &mut |k| {
        if let Kind::Call(n, _) | Kind::Method(n, _) = k {
            f(*n);
        }
    });
}
