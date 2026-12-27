//! Changes the types and names in a tree.
use super::*;
use std::collections::HashSet;

pub trait Rewrite {
    fn ty(&mut self, _: &mut TypeExpr) {}
    /// A variable, a function, or what a type is called. Not a field, nor a case of an enum.
    fn name(&mut self, _: &mut Sym) {}
    /// Whether `f` in `x.f(y)` belongs to `x`: a case of an enum, or a function with a dot.
    fn is_part(&self, _: &Expr, _: Sym) -> bool {
        false
    }

    /// Comes before what else happens to an expression.
    fn whole(&mut self, _: &mut Expr) {}

    fn func(&mut self, f: &mut Func) {
        self.name(&mut f.name);
        for q in &mut f.params {
            self.name(&mut q.name);
            self.ty(&mut q.ty);
            q.default.iter_mut().for_each(|e| self.expr(e));
        }
        f.ret.iter_mut().for_each(|t| self.ty(t));
        self.limits(&mut f.types);
        self.block(&mut f.body);
    }
    fn limits(&mut self, all: &mut [TypeParam]) {
        for t in all {
            self.name(&mut t.name);
            match &mut t.limit {
                Limit::Any => {}
                Limit::Fields(v) => v.iter_mut().for_each(|f| self.ty(&mut f.1)),
                Limit::Types(v) => v.iter_mut().for_each(|t| self.ty(t)),
            }
        }
    }
    fn block(&mut self, b: &mut Block) {
        b.stmts.iter_mut().for_each(|s| self.stmt(s));
        b.tail.iter_mut().for_each(|e| self.expr(e));
    }
    fn stmt(&mut self, s: &mut Stmt) {
        match &mut s.kind {
            StmtKind::Let { name, ty, value, .. } => {
                self.name(name);
                ty.iter_mut().for_each(|t| self.ty(t));
                self.expr(value);
            }
            StmtKind::Expect(e) | StmtKind::Expr(e) | StmtKind::Return(Some(e)) => self.expr(e),
            StmtKind::Assign(a, _, b) => {
                self.expr(a);
                self.expr(b);
            }
            StmtKind::Mutate(a, _, b) => {
                self.expr(a);
                b.iter_mut().for_each(|b| self.expr(b));
            }
            StmtKind::While(c, b, step) => {
                self.expr(c);
                self.block(b);
                step.iter_mut().for_each(|s| self.stmt(s));
            }
            StmtKind::For(n, list, b) => {
                self.name(n);
                self.expr(list);
                self.block(b);
            }
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
        }
    }
    fn expr(&mut self, e: &mut Expr) {
        self.whole(e);
        match &mut e.kind {
            Kind::Int(_) | Kind::Float(_) | Kind::Bool(_) | Kind::Text(_) => {}
            Kind::Var(n) => self.name(n),
            Kind::Method(n, v) => {
                if !self.is_part(&v[0], *n) {
                    self.name(n);
                }
                v.iter_mut().for_each(|e| self.expr(e));
            }
            Kind::Call(n, v) => {
                self.name(n);
                v.iter_mut().for_each(|e| self.expr(e));
            }
            Kind::With(e, types) => {
                self.expr(e);
                types.iter_mut().for_each(|t| self.ty(t));
            }
            Kind::List(v) => v.iter_mut().for_each(|e| self.expr(e)),
            Kind::Component(n, v) => {
                // The attributes are the names of its parameters, which can be in another file.
                self.name(n);
                v.iter_mut().for_each(|a| self.expr(&mut a.1));
            }
            Kind::Handler(h) => {
                h.event.iter_mut().for_each(|n| self.name(n));
                for (n, e) in &mut h.captures {
                    self.name(n);
                    self.expr(e);
                }
                self.block(&mut h.body);
                h.print.names.iter_mut().for_each(|n| self.name(n));
            }
            Kind::Object(x, v) => {
                x.iter_mut().for_each(|x| self.expr(x));
                for x in v {
                    self.expr(&mut x.key);
                    self.expr(&mut x.value);
                }
            }
            Kind::Each(names, body) => {
                names.iter_mut().for_each(|n| self.name(n));
                self.expr(body);
            }
            Kind::Field(e, _) | Kind::Neg(e) | Kind::Not(e) | Kind::Spread(e) | Kind::Part(_, e) => self.expr(e),
            Kind::Index(a, b, _) | Kind::Bin(_, a, b) => {
                self.expr(a);
                self.expr(b);
            }
            Kind::If(c, a, b) => {
                self.expr(c);
                self.block(a);
                b.iter_mut().for_each(|b| self.block(b));
            }
            Kind::Block(b) => self.block(b),
            Kind::Match(x, arms) => {
                self.expr(x);
                for a in arms {
                    for p in &mut a.patterns {
                        match p {
                            Pattern::Any(Some(n)) => self.name(n),
                            Pattern::Case(_, names, of) => names.iter_mut().flatten().flatten().chain(of).for_each(|n| self.name(n)),
                            _ => {}
                        }
                    }
                    self.block(&mut a.body);
                }
            }
        }
    }
}

/// Puts types in the place of type parameters.
pub struct Put<'a>(pub &'a [(Sym, Ty)]);

impl Rewrite for Put<'_> {
    fn ty(&mut self, t: &mut TypeExpr) {
        match t {
            TypeExpr::Name(n) => {
                if let Some(p) = self.0.iter().find(|p| p.0 == *n) {
                    *t = TypeExpr::Known(p.1);
                }
            }
            TypeExpr::List(t) | TypeExpr::Array(t, _) => self.ty(t),
            TypeExpr::Map(k, v) => {
                self.ty(k);
                self.ty(v);
            }
            TypeExpr::With(_, v) => v.iter_mut().for_each(|t| self.ty(t)),
            TypeExpr::Func(v, ret) => {
                v.iter_mut().for_each(|t| self.ty(&mut t.1));
                ret.iter_mut().for_each(|t| self.ty(t));
            }
            TypeExpr::Known(_) => {}
        }
    }
}
impl Put<'_> {
    pub fn of(&mut self, t: &TypeExpr) -> TypeExpr {
        let mut t = t.clone();
        self.ty(&mut t);
        t
    }
}

/// A part of the library with other names for some functions and types.
pub fn renamed(f: &File, to: &HashMap<Sym, Sym>, types: &HashMap<Sym, Sym>, names: &Names) -> File {
    struct Renamed<'a> {
        to: &'a HashMap<Sym, Sym>,
        types: &'a HashMap<Sym, Sym>,
        /// `Text` and `space` for `Text.space`.
        parts: HashMap<(Sym, Sym), Sym>,
    }
    impl Rewrite for Renamed<'_> {
        fn name(&mut self, n: &mut Sym) {
            *n = self.to.get(n).copied().unwrap_or(*n);
        }
        fn ty(&mut self, t: &mut TypeExpr) {
            match t {
                TypeExpr::Name(n) => self.type_name(n),
                TypeExpr::With(n, v) => {
                    self.type_name(n);
                    v.iter_mut().for_each(|t| self.ty(t));
                }
                TypeExpr::List(t) => self.ty(t),
                TypeExpr::Array(t, size) => {
                    self.ty(t);
                    if let crate::syntax::Size::Name(n) = size { self.name(n); }
                }
                TypeExpr::Map(k, v) => {
                    self.ty(k);
                    self.ty(v);
                }
                TypeExpr::Func(v, ret) => {
                    v.iter_mut().for_each(|t| self.ty(&mut t.1));
                    ret.iter_mut().for_each(|t| self.ty(t));
                }
                TypeExpr::Known(_) => {}
            }
        }
        fn whole(&mut self, e: &mut Expr) {
            if let Kind::Method(n, args) = &mut e.kind {
                if let Some(&new) = if let Kind::Var(x) = args[0].kind { self.parts.get(&(x, *n)) } else { None } {
                    e.kind = Kind::Call(new, args.drain(1..).collect());
                }
            }
        }
    }
    impl Renamed<'_> {
        fn type_name(&self, n: &mut Sym) {
            *n = self.types.get(n).copied().unwrap_or(*n);
        }
        fn print(&mut self, p: &mut Print) {
            p.names.iter_mut().for_each(|n| {
                self.name(n);
                self.type_name(n);
            });
        }
    }
    let part = |(n, new): (&Sym, &Sym)| {
        let (x, n) = names.get(*n).split_once('.')?;
        Some(((names.find(x)?, names.find(n)?), *new))
    };
    let mut to = Renamed { to, types, parts: to.iter().filter_map(part).collect() };
    let mut f = f.clone();
    for f in &mut f.funcs {
        to.func(f);
        to.print(&mut f.print);
    }
    for s in &mut f.structs {
        to.type_name(&mut s.name);
        s.fields.iter_mut().for_each(|f| to.ty(&mut f.1));
        to.print(&mut s.print);
    }
    for e in &mut f.enums {
        to.type_name(&mut e.name);
        e.cases.iter_mut().flat_map(|c| &mut c.1).for_each(|t| to.ty(t));
        to.print(&mut e.print);
    }
    f
}
/// The names of the language's own functions, for a part of the library.
pub fn builtins(names: &mut Names) -> HashMap<Sym, Sym> {
    crate::check::replaceable().map(|(n, _)| (names.intern(n), names.builtin(n))).collect()
}
/// A program can have its own function in place of one in the library. These are the names that the
/// library's own then get, so that the library still calls that one.
pub fn replaced(files: &[&File], names: &mut Names) -> HashMap<Sym, Sym> {
    let all: Vec<Sym> = in_place(files).collect();
    all.into_iter().map(|n| (n, names.builtin(&names.get(n).to_string()))).collect()
}
pub fn replaces(files: &[&File]) -> bool {
    in_place(files).next().is_some()
}
fn in_place<'a>(files: &'a [&File]) -> impl Iterator<Item = Sym> + 'a {
    let library: HashSet<Sym> = files[0].funcs.iter().map(|f| f.name).collect();
    files[1..].iter().flat_map(|f| &f.funcs).map(|f| f.name).filter(move |n| library.contains(n))
}

/// Gives each parameter that is a function a name that nothing else has. So a call of it can't be
/// taken for a call of something else, and what it changes is known by its name alone.
pub fn own_names(files: &[&File], names: &mut Names) -> Vec<Option<File>> {
    struct Own(Vec<(Sym, Sym)>);
    impl Rewrite for Own {
        fn name(&mut self, n: &mut Sym) {
            if let Some(new) = self.0.iter().find(|x| x.0 == *n) {
                *n = new.1;
            }
        }
    }
    // Far from the numbers of files.
    let mut count = 1_000_000;
    files.iter().map(|f| {
        if !f.funcs.iter().any(Func::takes_functions) {
            return None;
        }
        let mut f = File::clone(f);
        for f in f.funcs.iter_mut().filter(|f| f.takes_functions()) {
            let own = f.params.iter().filter(|q| matches!(q.ty, TypeExpr::Func(..))).map(|q| {
                count += 1;
                (q.name, names.tagged(q.name, count))
            }).collect();
            let name = f.name;
            Own(own).func(f);
            f.name = name;
        }
        Some(f)
    }).collect()
}
