//! The checker resolves calls, including aliases and methods. Keep each
//! specialization separate when following the edges back to tests.
use crate::check::{Caller, Generic, Global, Program};
use crate::syntax::Print;

pub(super) struct Node {
    pub file: usize,
    pub line: u32,
    pub name: String,
    // Caller and line of use.
    pub users: Vec<(usize, u32)>,
}

pub(super) struct Graph {
    pub nodes: Vec<Node>,
    pub tests: std::ops::Range<usize>,
}

impl Graph {
    pub fn new(p: &Program) -> Graph {
        let mut nodes = Vec::new();
        let mut prints: Vec<&Print> = Vec::new();
        let mut add = |file, line, name, print| {
            nodes.push(Node { file, line, name, users: vec![] });
            prints.push(print);
        };
        for (file, f) in p.funcs.iter() {
            add(*file, f.line, p.names.plain(f.name), &f.print);
        }
        let tests = p.funcs.len()..p.funcs.len() + p.tests.len();
        for &(file, t) in &p.tests {
            add(file, t.line, t.name.clone(), &t.print);
        }
        let constants = tests.end;
        for &(file, c) in &p.consts {
            add(file, c.line, p.names.plain(c.name), &c.print);
        }
        let structs = constants + p.consts.len();
        for (file, s) in p.structs.iter() {
            add(*file, s.line, p.names.plain(s.name), &s.print);
        }
        let enums = structs + p.structs.len();
        for (file, e) in p.enums.iter() {
            add(*file, e.line, p.names.plain(e.name), &e.print);
        }
        let generics = enums + p.enums.len();
        for (file, g) in &p.generics {
            add(*file, g.line(), p.names.plain(g.name()), g.print());
        }
        let caller = |test, i| if test { tests.start + i } else { i };
        for &(ref source, line, target) in p.references.as_ref().unwrap().borrow().iter() {
            let from = match *source {
                Caller::Test(i) => tests.start + i,
                Caller::Function(i) => i,
                Caller::Generic(g) => generics + g,
            };
            let to = match target {
                Global::Generic(g) => generics + g,
                Global::Func(f) => f,
                Global::Const(c) => p.tables.init[c].unwrap_or(constants + c),
                _ => continue,
            };
            nodes[to].users.push((from, line));
        }
        // Functions passed as arguments also have edges, including closures
        // with no name in the program. Generic calls have precise lines above.
        for &(test, i, f) in p.calls.borrow().iter() {
            if p.names.get(p.funcs[f].1.name) == "function" {
                let from = caller(test, i);
                let line = nodes[from].line;
                nodes[f].users.push((from, line));
            }
        }
        // Calls in a table belong to its initializer. The constant can
        // depend on the inferred type even without a name in its source.
        for &f in p.tables.init.iter().flatten() {
            let line = nodes[f].line;
            crate::hash::type_deps(p, vec![p.signatures[f].ret], structs, enums, |t| nodes[t].users.push((f, line)));
        }
        // An inferred object can depend on a type without spelling it.
        for &(test, i, s) in p.inferred.borrow().iter() {
            let from = caller(test, i);
            let line = nodes[from].line;
            nodes[structs + s as usize].users.push((from, line));
        }
        // Type names in the linked definition. These are conservative, so
        // point to the enclosing declaration, never guess a use line.
        for (i, print) in prints.iter().enumerate() {
            let line = nodes[i].line;
            for n in &print.names {
                let to = match p.by_name.get(n) {
                    Some(&Global::Struct(s)) => structs + s as usize,
                    Some(&Global::Enum(e)) => enums + e as usize,
                    Some(&Global::Generic(g)) if !matches!(p.generics[g].1, Generic::Func(_)) => generics + g,
                    _ => continue,
                };
                if i != to {
                    nodes[to].users.push((i, line));
                }
            }
        }
        Graph { nodes, tests }
    }

    pub fn definitions<'a>(&'a self, file: usize, name: &'a str) -> impl Iterator<Item = usize> + 'a {
        self.nodes.iter().enumerate().filter_map(move |(i, n)|
            (n.file == file && n.name == name && !self.tests.contains(&i)).then_some(i))
    }

    pub fn reaches(&self, file: usize, name: &str) -> Vec<bool> {
        let mut seen = vec![false; self.nodes.len()];
        let mut work: Vec<_> = self.definitions(file, name).collect();
        while let Some(i) = work.pop() {
            if !std::mem::replace(&mut seen[i], true) {
                work.extend(self.nodes[i].users.iter().map(|u| u.0));
            }
        }
        seen
    }
}
