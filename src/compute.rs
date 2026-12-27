//! Experimental Vulkan compute output for independent, bounded integer matches.
//! Only walk the checked functions reachable from runMatch. Nothing here reads source text.
use crate::check::{Global, Program, Special, Ty};
use crate::project::{roomy, Project};
use crate::syntax::{Block, Cast, Expr, Kind, Op, StmtKind, Sym};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

type Output = Result<String, String>;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Single,
    Tournament,
    Tables,
}

/// GLSL and the 128 bytes to push for a batch after a score table edit.
pub struct Tables {
    pub source: String,
    pub values: [i64; 16],
}

/// Emit a GLSL compute shader for the runMatch(seed: int): int entry point.
/// The caller supplies one 16-byte output record per match. Seeds start at one.
pub fn shader(path: &str) -> Output {
    generate(path, Mode::Single).map(|s| s.source)
}

/// Emit runMatch(seed, ticks, units, bonus) for a series of bounded batches.
/// Push five u32 words in order: seed offset, count, ticks, units and bonus.
pub fn tournament(path: &str) -> Output {
    generate(path, Mode::Tournament).map(|s| s.source)
}

/// Move up to sixteen literal list items into push constants. Reuse a
/// pipeline only when the complete returned shader is unchanged.
pub fn tables(path: &str) -> Result<Tables, String> {
    generate(path, Mode::Tables)
}

fn generate(path: &str, mode: Mode) -> Result<Tables, String> {
    roomy(|| {
        let mut p = Project::open(path, false);
        p.refresh().map_err(|e| format!("{path}: {e}"))?;
        checked(&p, mode)
    })
}

fn checked(p: &Project, mode: Mode) -> Result<Tables, String> {
    let mut result = Err("compute needs a runMatch(seed: int): int function".into());
    p.checked(|program| {
        if let Some(entry) = (0..program.funcs.len()).find(|&i| program.entry_name(i) == Some("runMatch")) {
            result = Shader::new(program, entry, mode).emit();
        }
    })?;
    result
}

struct Shader<'p, 'a> {
    p: &'p Program<'a>,
    entry: usize,
    types: HashSet<u32>,
    // Function and longest path starting at it, including that function.
    active: Vec<(usize, usize)>,
    done: HashMap<usize, usize>,
    source: String,
    mode: Mode,
    values: [i64; 16],
    used: usize,
    loops: usize,
    depth: usize,
}

// A list exists only as a local literal whose length never changes.
// Local slot numbers keep shadowing and GLSL keywords out of generated names.
#[derive(Default)]
struct Scope(Vec<(Sym, Option<usize>)>);

impl Scope {
    fn bind(&mut self, name: Sym, length: Option<usize>) -> String {
        let i = self.0.len();
        self.0.push((name, length));
        format!("v{i}")
    }
    fn find(&self, name: Sym) -> Option<(String, Option<usize>)> {
        let i = self.0.iter().rposition(|v| v.0 == name)?;
        Some((format!("v{i}"), self.0[i].1))
    }
}

fn error(line: u32, why: &str) -> String {
    format!("compute line {line}: {why}")
}

impl<'p, 'a> Shader<'p, 'a> {
    fn new(p: &'p Program<'a>, entry: usize, mode: Mode) -> Self {
        Self {
            p,
            entry,
            types: HashSet::new(),
            active: vec![],
            done: HashMap::new(),
            source: include_str!("compute.glsl").into(),
            mode,
            values: [0; 16],
            used: 0,
            loops: 0,
            depth: 0,
        }
    }

    fn emit(mut self) -> Result<Tables, String> {
        let i = self.entry;
        let sig = &self.p.signatures[i];
        if self.mode == Mode::Tournament {
            if sig.ret != Ty::Int || sig.params.len() != 4 || sig.params.iter().any(|p| p.1 != Ty::Int) {
                return Err(error(
                    self.p.funcs[i].1.line,
                    "expected runMatch(seed, ticks, units, bonus) with four ints and an int result",
                ));
            }
            for &(name, _, _) in &sig.params[1..=2] {
                if self.p.funcs[i].1.body.changes(name) {
                    return Err(error(self.p.funcs[i].1.line, "cannot change a match bound"));
                }
            }
            self.function(i)?;
            writeln!(
                self.source,
                "
layout(push_constant) uniform Batch {{ uint base, count, ticks, units, bonus; }} batch;
void main() {{
    uint i = gl_GlobalInvocationID.x;
    if (i >= batch.count || i >= uint(scores.length())) return;
    if (batch.ticks > 20000u || batch.units > 200u) {{
        scores[i] = Outcome(0L, 5u, 0u);
        return;
    }}
    int64_t seed = int64_t(batch.base) + int64_t(i) + 1L;
    int64_t value = f{i}(seed, int64_t(batch.ticks), int64_t(batch.units), int64_t(batch.bonus));
    scores[i] = Outcome(value, problem, where);
}}"
            )
            .unwrap();
            return Ok(Tables {
                source: self.source,
                values: self.values,
            });
        }
        if !matches!(&sig.params[..], [(_, Ty::Int, _)]) || sig.ret != Ty::Int {
            return Err(error(self.p.funcs[i].1.line, "expected runMatch(seed: int): int"));
        }
        if self.mode == Mode::Tables {
            self.source += "layout(push_constant) uniform ScoresIn { int64_t items[16]; } inputScores;\n";
        }
        self.function(i)?;
        writeln!(
            self.source,
            "
void main() {{
    uint i = gl_GlobalInvocationID.x;
    if (i >= uint(scores.length())) return;
    int64_t value = f{i}(int64_t(i) + 1L);
    scores[i] = Outcome(value, problem, where);
}}"
        )
        .unwrap();
        Ok(Tables {
            source: self.source,
            values: self.values,
        })
    }

    fn ty(&mut self, ty: Ty, line: u32) -> Output {
        match ty {
            Ty::Int => Ok("int64_t".into()),
            Ty::Bool => Ok("bool".into()),
            Ty::Struct(s) => {
                let fields = &self.p.types.structs[s as usize].fields;
                if fields.is_empty() || fields.iter().any(|f| f.1 != Ty::Int) {
                    return Err(error(line, "compute structs need one or more int fields"));
                }
                if self.types.insert(s) {
                    write!(self.source, "struct S{s} {{").unwrap();
                    for &(n, _, _) in fields {
                        write!(self.source, " int64_t m{n};").unwrap();
                    }
                    self.source += " };\n";
                }
                Ok(format!("S{s}"))
            }
            Ty::Float => Err(error(
                line,
                "decimals cannot guarantee identical results; use scaled ints",
            )),
            _ => Err(error(
                line,
                &format!(
                    "{} is unsupported; use ints, booleans, int structs or local fixed int lists",
                    self.p.show(ty)
                ),
            )),
        }
    }

    fn function(&mut self, i: usize) -> Result<(), String> {
        let p = self.p;
        let (_, f) = &p.funcs[i];
        let sig = &p.signatures[i];
        let line = f.line;
        let depth = self.done.get(&i).copied();
        if self.active.iter().any(|&(n, _)| n == i) || self.active.len() + depth.unwrap_or(1) > 16 {
            return Err(error(line, "recursion or calls more than 16 deep"));
        }
        if let Some(depth) = depth {
            self.record_call(depth);
            return Ok(());
        }
        if f.uses != 0 || f.declared || !sig.refs.is_empty() {
            return Err(error(
                line,
                "only pure functions without ref or host calls can run here; pass a seed explicitly",
            ));
        }
        self.active.push((i, 1));
        let ret = self.ty(sig.ret, line)?;
        let mut scope = Scope::default();
        let mut params = Vec::new();
        for &(n, t, _) in &sig.params {
            params.push(format!("{} {}", self.ty(t, line)?, scope.bind(n, None)));
        }
        let body = self
            .block(&f.body, &mut scope)
            .map_err(|e| format!("{e} (in {})", p.names.plain(f.name)))?;
        writeln!(self.source, "{ret} f{i}({}) {{\n{body}}}", params.join(", ")).unwrap();
        let (_, depth) = self.active.pop().unwrap();
        self.done.insert(i, depth);
        self.record_call(depth);
        Ok(())
    }

    fn record_call(&mut self, depth: usize) {
        if let Some((_, parent)) = self.active.last_mut() {
            *parent = (*parent).max(1 + depth);
        }
    }

    fn block(&mut self, b: &Block, scope: &mut Scope) -> Output {
        let start = scope.0.len();
        let mut code = String::new();
        for s in &b.stmts {
            let line = s.line;
            match &s.kind {
                StmtKind::Let {
                    name, value, mutable, ..
                } => {
                    if let Kind::List(items) = &value.kind {
                        let valid = matches!(value.ty.get(), Ty::List(l) if self.p.types.item(l) == Ty::Int);
                        if *mutable || !valid || !(1..=64).contains(&items.len()) {
                            return Err(error(line, "use a const list literal of 1 to 64 ints"));
                        }
                        let mut values = Vec::new();
                        for item in items {
                            if let Kind::Int(value) = item.kind {
                                if self.mode == Mode::Tables && self.used < self.values.len() {
                                    values.push(format!("inputScores.items[{}]", self.used));
                                    self.values[self.used] = value;
                                    self.used += 1;
                                    continue;
                                }
                            }
                            values.push(self.expr(item, scope)?);
                        }
                        let values = values.join(", ");
                        let n = items.len();
                        let v = scope.bind(*name, Some(n));
                        writeln!(code, "int64_t {v}[{n}] = int64_t[{n}]({values});").unwrap();
                    } else {
                        let ty = self.ty(value.ty.get(), line)?;
                        let rhs = self.expr(value, scope)?;
                        let v = scope.bind(*name, None);
                        writeln!(code, "{ty} {v} = {rhs};").unwrap();
                    }
                }
                StmtKind::Assign(place, op, value) => {
                    let dst = self.expr(place, scope)?;
                    let rhs = self.expr(value, scope)?;
                    let rhs = if let Some(op) = op {
                        binary(*op, &dst, &rhs, line)?
                    } else {
                        rhs
                    };
                    writeln!(code, "{dst} = {rhs};").unwrap();
                }
                StmtKind::Return(Some(x)) => writeln!(code, "return {};", self.expr(x, scope)?).unwrap(),
                StmtKind::Expr(e) => match &e.kind {
                    Kind::If(c, yes, no) => {
                        writeln!(code, "if ({}) {{\n{}}}", self.expr(c, scope)?, self.block(yes, scope)?).unwrap();
                        if let Some(no) = no {
                            writeln!(code, "else {{\n{}}}", self.block(no, scope)?).unwrap();
                        }
                    }
                    Kind::Block(inner) => code += &self.counted(inner, scope, line)?,
                    _ => {
                        return Err(error(
                            line,
                            "only assignments, branches and counted loops are supported here",
                        ))
                    }
                },
                StmtKind::While(..) | StmtKind::For(..) => return Err(error(line, LOOP)),
                _ => {
                    return Err(error(
                        line,
                        "unsupported statement; lists must stay fixed and functions must return values",
                    ))
                }
            }
        }
        if let Some(tail) = &b.tail {
            return Err(error(tail.line, "use an explicit return"));
        }
        scope.0.truncate(start);
        Ok(code)
    }

    // The parser lowers a for loop to a scoped initializer followed by a while.
    fn counted(&mut self, block: &Block, scope: &mut Scope, line: u32) -> Output {
        let why = if self.mode == Mode::Tournament {
            "use one tick loop with one unit loop inside it, both starting at zero and increasing by one"
        } else {
            LOOP
        };
        let bad = || error(line, why);
        let [init, loop_] = &block.stmts[..] else {
            return Err(bad());
        };
        let StmtKind::Let { name, value, .. } = &init.kind else {
            return Err(bad());
        };
        let StmtKind::While(test, body, Some(step)) = &loop_.kind else {
            return Err(bad());
        };
        let Kind::Bin(Op::Lt, var, limit) = &test.kind else {
            return Err(bad());
        };
        let end = match limit.kind {
            Kind::Int(end @ 1..=4096) if self.mode != Mode::Tournament && self.loops == 0 => format!("{end}L"),
            Kind::Var(n) if self.mode == Mode::Tournament && self.depth < 2 && self.depth == self.loops => {
                // Only the original parameter slot is bounded by the dispatch guard.
                let slot = scope.0.iter().rposition(|v| v.0 == n).ok_or_else(bad)?;
                if n == *name || slot != self.depth + 1 {
                    return Err(bad());
                }
                format!("v{slot}")
            }
            _ => return Err(bad()),
        };
        let StmtKind::Assign(place, Some(Op::Add), by) = &step.kind else {
            return Err(bad());
        };
        if self.active.len() != 1
            || block.tail.is_some()
            || body.changes(*name)
            || !matches!(value.kind, Kind::Int(0))
            || value.ty.get() != Ty::Int
            || !matches!(var.kind, Kind::Var(n) if n == *name)
            || !matches!(place.kind, Kind::Var(n) if n == *name)
            || !matches!(by.kind, Kind::Int(1))
        {
            return Err(bad());
        }
        self.loops += 1;
        self.depth += 1;
        let v = scope.bind(*name, None);
        let body = self.block(body, scope)?;
        self.depth -= 1;
        scope.0.pop();
        Ok(format!("for (int64_t {v} = 0L; {v} < {end}; ++{v}) {{\n{body}}}\n"))
    }

    fn args(&mut self, args: &[Expr], scope: &Scope) -> Output {
        let args = args
            .iter()
            .map(|x| self.expr(x, scope))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(args.join(", "))
    }

    fn expr(&mut self, e: &Expr, scope: &Scope) -> Output {
        let p = self.p;
        let line = e.line;
        if e.cast.get() != Cast::None || e.ty.get() == Ty::Float {
            return Err(error(line, "decimals and conversions are unsupported; use scaled ints"));
        }
        match &e.kind {
            Kind::Int(n) => Ok(format!("int64_t(0x{:x}UL)", *n as u64)),
            Kind::Bool(b) => Ok(b.to_string()),
            Kind::Var(n) => match scope.find(*n) {
                Some((v, None)) => Ok(v),
                Some(_) => Err(error(line, "index the fixed list instead of copying it")),
                None => Err(error(line, "only local values and arguments are supported")),
            },
            Kind::Field(x, n) => Ok(format!("{}.m{n}", self.expr(x, scope)?)),
            Kind::Index(x, index, false) => {
                if let Kind::Var(n) = x.kind {
                    if let Some((v, Some(len))) = scope.find(n) {
                        return Ok(format!(
                            "{v}[checkedIndex({}, {len}, {line}u)]",
                            self.expr(index, scope)?
                        ));
                    }
                }
                Err(error(line, "index a local const int list"))
            }
            Kind::Object(None, entries) => {
                let Ty::Struct(s) = e.ty.get() else {
                    return Err(error(line, "only int structs are supported"));
                };
                let ty = self.ty(Ty::Struct(s), line)?;
                let mut fields = Vec::new();
                for &(n, _, _) in &p.types.structs[s as usize].fields {
                    let entry = entries
                        .iter()
                        .find(|v| v.name == Some(n))
                        .ok_or_else(|| error(line, "supply each struct field by name"))?;
                    fields.push(self.expr(&entry.value, scope)?);
                }
                Ok(format!("{ty}({})", fields.join(", ")))
            }
            Kind::Neg(x) => Ok(format!("sub(0L, {}, {line}u)", self.expr(x, scope)?)),
            Kind::Not(x) => Ok(format!("(!{})", self.expr(x, scope)?)),
            Kind::Bin(op, a, b) => binary(*op, &self.expr(a, scope)?, &self.expr(b, scope)?, line),
            Kind::Call(name, args) => {
                // Only this checked form divides two ints without going through number.
                if let (Some(Global::Special(Special::Trunc)), [arg]) = (p.by_name.get(name), &args[..]) {
                    if let (Ty::Int, Kind::Bin(Op::Div, a, b)) = (arg.ty.get(), &arg.kind) {
                        return Ok(format!(
                            "quotient({}, {}, {}u)",
                            self.expr(a, scope)?,
                            self.expr(b, scope)?,
                            arg.line
                        ));
                    }
                    return Err(error(line, "use Math.trunc(int / int) for integer division"));
                }
                let Some(&Global::Func(i)) = p.by_name.get(name) else {
                    return Err(error(
                        line,
                        &format!("{} is not a plain Koob function", p.names.plain(*name)),
                    ));
                };
                if args.len() != p.signatures[i].params.len() {
                    return Err(error(line, "supply every argument explicitly"));
                }
                self.function(i)?;
                Ok(format!("f{i}({})", self.args(args, scope)?))
            }
            _ => Err(error(
                line,
                "unsupported expression; use int arithmetic, fields, indexed lists and plain function calls",
            )),
        }
    }
}

const LOOP: &str =
    "use one for (let i = 0; i < N; i++) in runMatch, with a literal N from 1 to 4096 and no other writes to i";

fn binary(op: Op, a: &str, b: &str, line: u32) -> Output {
    use Op::*;
    let symbol = match op {
        Add => "add",
        Sub => "sub",
        Mul => "mul",
        Rem => "rem",
        Eq => "==",
        Ne => "!=",
        Lt => "<",
        Le => "<=",
        Gt => ">",
        Ge => ">=",
        And => "&&",
        Or => "||",
        BitAnd => "&",
        BitOr => "|",
        BitXor => "^",
        Left => "<<",
        Right => ">>",
        Div => return Err(error(line, "division gives a decimal; use scaled ints")),
    };
    Ok(match op {
        Add | Sub | Mul | Rem => format!("{symbol}({a}, {b}, {line}u)"),
        Left | Right => format!("({a} {symbol} (uint({b}) & 63u))"),
        _ => format!("({a} {symbol} {b})"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compile(text: &str) -> Output {
        compile_mode(text, Mode::Single).map(|s| s.source)
    }

    fn compile_mode(text: &str, mode: Mode) -> Result<Tables, String> {
        roomy(|| {
            let mut p = Project::open(".", false);
            p.add("example.koob", text);
            checked(&p, mode)
        })
    }

    #[test]
    fn only_reachable_code_is_on_the_card() {
        let source = compile(
            "
            function printScore(x: int) uses Console { console.log(x) }
            type Pair = { first: int, last: int }
            function runMatch(x: int): int {
              let p: Pair = { last: 8, first: x }
              const table = [p.first, p.last]
              return table[x & 1]
            }
        ",
        )
        .unwrap();
        assert!(source.contains("(v0, int64_t(0x8UL))"));
        assert!(source.contains("v2[checkedIndex("));
        assert!(!source.contains("printScore"));
    }

    #[test]
    fn previous_calls_cannot_hide_depth() {
        // The shallow calls emit every helper before the longest call is seen.
        let mut text = String::from("function f0(x: int): int { return x }\n");
        let mut entry = String::from("function runMatch(x: int): int {\n");
        for i in 1..=16 {
            writeln!(text, "function f{i}(x: int): int {{ return f{}(x) }}", i - 1).unwrap();
            writeln!(entry, "x = f{i}(x)").unwrap();
        }
        text += &entry;
        text += "return x }";
        let error = compile(&text).err().expect("a chain over 16 calls must be refused");
        assert!(error.contains("16 deep"), "{error}");
    }

    #[test]
    fn fixed_point_uses_integer_division_only() {
        let code = compile("function runMatch(x: int): int { return Math.trunc(x / 1000) }").unwrap();
        assert!(code.contains("return quotient("));
        assert!(compile("function runMatch(x: int): int { return Math.trunc(x / 1.5) }").is_err());
    }

    #[test]
    fn bounded_match_parameters() {
        let source = "function runMatch(seed: int, ticks: int, units: int, bonus: int): int {
            for (let t = 0; t < ticks; t++) {
                for (let u = 0; u < units; u++) seed += bonus
            }
            return seed
        }";
        assert!(compile(source).is_err());
        let code = compile_mode(source, Mode::Tournament).unwrap().source;
        assert!(code.contains("push_constant"));
        assert!(code.contains("20000u") && code.contains("200u"));
        for bad in [
            source.replace("t = 0; t < ticks; t++", "ticks = 0; ticks < ticks; ticks++"),
            source.replace("u < units", "u < ticks"),
            source.replace("seed += bonus", "t++"),
            source.replace("seed += bonus", "units++"),
            source.replace("t < ticks", "t < bonus"),
            source.replace("for (let u", "const units = 99999; for (let u"),
            source.replace("return seed", "for (let x = 0; x < units; x++) seed++; return seed"),
        ] {
            assert!(compile_mode(&bad, Mode::Tournament).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_score_table_data_may_change_without_recompiling() {
        let emit = |points: i64, cost: i64| {
            let text = format!(
                "function runMatch(x: int): int {{
                const scores = [0, {points}, x]
                return scores[x & 1] - {cost}
            }}"
            );
            compile_mode(&text, Mode::Tables).unwrap()
        };
        let old = emit(4, 3);
        let new = emit(5, 3);
        assert_eq!(old.source, new.source);
        assert_eq!(&old.values[..2], &[0, 4]);
        assert_eq!(&new.values[..2], &[0, 5]);
        assert_ne!(old.source, emit(4, 2).source);

        let extra = |last| {
            let text = format!(
                "function runMatch(x: int): int {{
                const a = [1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,{last}]
                return a[x & 15]
            }}"
            );
            compile_mode(&text, Mode::Tables).unwrap()
        };
        assert_ne!(extra(17).source, extra(18).source);
    }

    #[test]
    fn refuse_before_dispatch() {
        for (body, why) in [
            ("uses Random { return randomInt(x) }", "pure"),
            ("{ return runMatch(x) }", "recursion"),
            ("{ let a = [1, 2]; a.push(x); return a[0] }", "const list"),
            ("{ const n = x / 2; return x }", "decimals"),
            ("{ while (x > 0) x--; return x }", "one for"),
            ("{ for (let i = 0; i < 10; i++) i--; return x }", "one for"),
            ("{ for (let i = 0; i < 4097; i++) x++; return x }", "one for"),
        ] {
            let error = compile(&format!("function runMatch(x: int): int {body}")).unwrap_err();
            assert!(error.contains("compute line 1") && error.contains(why), "{error}");
        }
    }
}
