"""Writes random programs in two languages, this one and Python, and checks that they
print the same. The Python version copies every value whenever it is stored or passed, so
it shows what sharing memory must not change. The compiler itself checks that nothing is
left in memory. Every eighth program is also built with clang and compared.

usage: fuzz_values.py COMPILER SEED SECONDS"""
import os, pathlib, random, subprocess, sys, tempfile, time
from enough import Enough

compiler, seed, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
rng = random.Random(seed)

STRUCTS = {"S": [("n", "int"), ("t", "string"), ("xs", "int[]")], "P": [("s", "S"), ("ss", "S[]"), ("names", "string[]"), ("f", "number")]}
CASES = {"Nil": [], "Num": ["int"], "Both": ["string", "S"], "Many": ["S[]", "int[]"], "Part": ["number", "string"], "Deep": ["E[]"]}
TYPES = ["E", "E[]", "int", "string", "int[]", "string[]", "S", "S[]", "P", "int[][]", "number"]
item = lambda t: t[:-2]
is_list = lambda t: t.endswith("[]")

def contains(t, part, seen=()):
    """Whether a `t` can have a `part` in it. A function that changes one has to return it."""
    if t == part or t in seen:
        return t == part
    inside = [item(t)] if is_list(t) else [f for _, f in STRUCTS.get(t, [])] + [f for c in CASES.values() for f in c if t == "E"]
    return any(contains(f, part, (*seen, t)) for f in inside)


PRELUDE_J = """type S = { n: int, t: string, xs: int[] }
enum E { Nil, Num(int), Both(string, S), Many(S[], int[]), Part(number, string), Deep(E[]) }
type P = { s: S, ss: S[], names: string[], f: number }
function at(i: int, n: int): int { const r = i % n; return r < 0 ? r + n : r }
function cut(s: string): string { return s.length > 60 ? s.slice(0, 20) : s }
function show_Int(x: int): string { return String(x) }
function show_Float(x: number): string { return String(x) }
function show_Text(x: string): string { return "'" + x + "'" }
function show_ints(xs: int[]): string { let o = "["; for (const x of xs) { o += String(x); o += "," } return o + "]" }
function show_texts(xs: string[]): string { let o = "["; for (const x of xs) { o += show_Text(x) + "," } return o + "]" }
function show_S(s: S): string { return "S" + s.n + show_Text(s.t) + show_ints(s.xs) }
function show_Ss(xs: S[]): string { let o = "["; for (const x of xs) { o += show_S(x) + "," } return o + "]" }
function show_intss(xs: int[][]): string { let o = "["; for (const x of xs) { o += show_ints(x) + "," } return o + "]" }
function show_P(p: P): string { return "P" + show_S(p.s) + show_Ss(p.ss) + show_texts(p.names) + p.f }
function show_E(e: E): string {
  return cut(match (e) {
    Nil => "Nil"
    Num(n) => "Num" + n
    Both(t, s) => { const o = t + show_S(s); "Both" + o }
    Many(ss, xs) => "Many" + show_Ss(ss) + show_ints(xs)
    Part(f, t) => "Part" + f + t
    Deep(es) => "Deep" + show_Es(es)
  })
}
function show_Es(xs: E[]): string { let o = "["; for (const x of xs) { o += show_E(x) + "," } return o + "]" }
"""
SHOW = {"E": "show_E", "E[]": "show_Es", "int": "show_Int", "number": "show_Float", "string": "show_Text", "int[]": "show_ints", "string[]": "show_texts", "S": "show_S", "S[]": "show_Ss", "P": "show_P", "int[][]": "show_intss"}
PRELUDE_P = '''import copy, decimal, sys
sys.setrecursionlimit(10000)
c = copy.deepcopy
class V:
    def __init__(self, **k): self.__dict__.update(k)
    def __eq__(a, b): return a.__dict__ == b.__dict__
def S(n, t, xs): return V(n=n, t=t, xs=xs)
def P(s, ss, names, f): return V(s=s, ss=ss, names=names, f=f)
def at(i, n): return i % n
def cut(s): return s[:20] if len(s) > 60 else s
def rem(a, b): return a - b * int(a / b)
def show_Int(x): return str(x)
def show_Float(x):
    s = repr(x)
    if "e" not in s: return "0" if s == "-0.0" else s[:-2] if s.endswith(".0") else s
    m, e = s.split("e")
    if -7 < int(e) < 21:
        s = format(decimal.Decimal(s), "f")
        return s
    return m + "e%+d" % int(e)
def show_Text(x): return "'" + x + "'"
def show_ints(xs): return "[" + "".join(str(x) + "," for x in xs) + "]"
def show_texts(xs): return "[" + "".join(show_Text(x) + "," for x in xs) + "]"
def show_S(s): return "S" + str(s.n) + show_Text(s.t) + show_ints(s.xs)
def show_Ss(xs): return "[" + "".join(show_S(x) + "," for x in xs) + "]"
def show_intss(xs): return "[" + "".join(show_ints(x) + "," for x in xs) + "]"
def show_P(p): return "P" + show_S(p.s) + show_Ss(p.ss) + show_texts(p.names) + show_Float(p.f)
def add(xs, start):
    for x in xs: start += x
    return start
def cond(c, a, b): return a() if c else b()
def pick(e, **arms): return arms.get(e[0], arms.get("other"))(*(e[1:] if e[0] in arms else ()))
def show_E(e):
    show = {"Nil": lambda: "", "Num": str, "Both": lambda t, s: t + show_S(s), "Many": lambda a, b: show_Ss(a) + show_ints(b),
            "Part": lambda f, t: show_Float(f) + t, "Deep": show_Es}
    return cut(e[0] + show[e[0]](*e[1:]))
def show_Es(xs): return "[" + "".join(show_E(x) + "," for x in xs) + "]"
# Calls a function whose only `ref` parameter is a field, and stores what that became.
def change(f, of, field, *args):
    result, new = f(*args)
    setattr(of, field, new)
    return result
'''


class Gen:
    """Each expression and statement is a pair: this language, and Python."""

    def __init__(self, funcs):
        self.vars, self.funcs, self.count, self.loops, self.depth = [], funcs, 0, 0, 0
        # The function's own `ref` parameters, and whether calls may change variables here.
        # They may not where Python would look at a place in another order.
        self.refs, self.still = [], 0

    def calm(self, f, *args):
        self.still += 1
        out = f(*args)
        self.still -= 1
        return out

    def result(self, e):
        return f"({', '.join([e, *self.refs])})" if self.refs else e

    def call(self, t, d):
        some = [f for f in self.funcs if f[2] == t and (not f[3] or len(f[3]) == 1 and not self.still)]
        if not some:
            return None
        name, params, _, refs = rng.choice(some)
        if not refs:
            args = [self.expr(p, d + 1) for p in params]
            return f"{name}({', '.join(a[0] for a in args)})", f"{name}({', '.join(a[1] for a in args)})"
        fields = [p for p in self.paths(params[refs[0]], True) if "." in p]
        if not fields:
            return None
        path = rng.choice(fields)
        args = [(path, f"c({path})") if k in refs else self.calm(self.expr, p, d + 1) for k, p in enumerate(params)]
        of, field = path.rsplit(".", 1)
        return f"{name}({', '.join(a[0] for a in args)})", f"change({name}, {of}, {field!r}, {', '.join(a[1] for a in args)})"

    def changing_call(self, ind):
        """A statement that calls a function with `ref` parameters, on any places."""
        some = [f for f in self.funcs if f[3]]
        if not some:
            return None
        name, params, ret, refs = rng.choice(some)
        roots, needs, before, args, after = set(), [], [], [None] * len(params), []
        for k in refs:
            at = self.place(params[k])
            root = at and at[0].split(".")[0].split("[")[0]
            if not at or root in roots:
                return None
            roots.add(root)
            j, p, need = at
            if need:
                needs.append(need)
                start = p.index(need) + len(need)
                end, deep = start, 0
                while deep or end == start:
                    deep += {"[": 1, "]": -1}.get(p[end], 0)
                    end += 1
                end -= 1
                before.append(f"_i{k} = {p[start + 1:end]}")
                p = f"{p[:start]}[_i{k}]{p[end + 1:]}"
            args[k] = (j, f"c({p})")
            after.append(p)
        for k, t in enumerate(params):
            if k not in refs:
                args[k] = self.calm(self.expr, t, 1)
        call, n = f"{name}({', '.join(a[0] for a in args)})", self.new()
        j, p = call, [*before, f"_r = {name}({', '.join(a[1] for a in args)})", *(f"{x} = _r[{i + 1}]" for i, x in enumerate(after))]
        if needs:
            return ([f"{ind}if ({' && '.join(f'{l}.length > 0' for l in needs)}) {{ {j} }}"],
                    [f"{ind}if {' and '.join(f'len({l}) > 0' for l in needs)}:", *(f"{ind}    {x}" for x in p)])
        if rng.random() < 0.5:
            self.vars.append((n, ret, rng.random() < 0.5))
            return [f"{ind}{'let' if self.vars[-1][2] else 'const'} {n} = {j}"], [*(ind + x for x in p), f"{ind}{n} = _r[0]"]
        return [ind + j], [ind + x for x in p]

    def new(self):
        self.count += 1
        return f"v{self.count}"

    def paths(self, want, mutable=False):
        """Everything of type `want` that a variable leads to without an index."""
        out = []
        def go(path, t):
            if t == want:
                out.append(path)
            for f, ft in STRUCTS.get(t, []):
                go(f"{path}.{f}", ft)
        for n, t, m in self.vars:
            if m or not mutable:
                go(n, t)
        return out

    def expr(self, t, d=0):
        r = rng.random()
        paths = self.paths(t)
        if paths and r < (0.45 if d < 3 else 0.9):
            p = rng.choice(paths)
            return p, f"c({p})"
        if d < 3:
            if r < 0.6:
                # An item of a list, if there is one.
                lists = self.paths(f"{t}[]")
                if lists:
                    l = rng.choice(lists)
                    i, z = self.calm(self.expr, "int", d + 2), self.expr(t, d + 1)
                    return (f"({l}.length > 0 ? {l}[at({i[0]}, {l}.length)] : {z[0]})",
                            f"cond(len({l}) > 0, lambda: c({l}[at({i[1]}, len({l}))]), lambda: {z[1]})")
            if r < 0.66:
                made = self.over_list(t, d)
                if made:
                    return made
            if r < 0.72 and self.funcs:
                called = self.call(t, d)
                if called:
                    return called
            if r < 0.78:
                k, a, b = self.bool(d + 1), self.expr(t, d + 1), self.expr(t, d + 1)
                return f"({k[0]} ? {a[0]} : {b[0]})", f"cond({k[1]}, lambda: {a[1]}, lambda: {b[1]})"
            if r < 0.84:
                s, j, p = self.expr("E", d + 1), [], []
                for case, names, head in self.arms():
                    depth = len(self.vars)
                    self.vars += names
                    e = self.expr(t, d + 1)
                    self.vars = self.vars[:depth]
                    j.append(f"{head} => {e[0]}")
                    p.append(f"{case}=lambda {', '.join(n[0] for n in names)}: {e[1]}")
                return f"(match ({s[0]}) {{ {', '.join(j)} }})", f"pick({s[1]}, {', '.join(p)})"
            if t == "int" and r < 0.92:
                a, b, op = self.expr(t, d + 1), self.expr(t, d + 1), rng.choice(["+", "-", "*", "+", "-", "*", "&", "|", "^", "<<", ">>"])
                if op in ("<<", ">>"):
                    return f"(({a[0]} {op} at({b[0]}, 40)) % 1000)", f"rem({a[1]} {op} at({b[1]}, 40), 1000)"
                return f"(({a[0]} {op} {b[0]}) % 1000)", f"rem({a[1]} {op} {b[1]}, 1000)"
            if t == "int":
                ls = self.paths("int[]") + self.paths("S[]") + self.paths("string")
                if ls:
                    l = rng.choice(ls)
                    return f"{l}.length", f"len({l})"
            if t == "number":
                a, b, op = self.expr(t, d + 1), self.expr(t, d + 1), rng.choice("+-*")
                return f"(({a[0]} {op} {b[0]}) * 0.25)", f"(({a[1]} {op} {b[1]}) * 0.25)"
            if t == "string":
                a, b = self.expr(t, d + 1), self.expr(t, d + 1)
                return f"cut({a[0]} + {b[0]})", f"cut({a[1]} + {b[1]})"
        if t == "int":
            n = str(rng.randrange(-9, 30))
            return (f"({n})", f"({n})")
        if t == "number":
            n = repr(rng.randrange(-40, 40) / 8)
            return (f"({n})", f"({n})")
        if t == "string":
            s = '"' + "".join(rng.choice("abc") for _ in range(rng.randrange(4))) + '"'
            return s, s
        if is_list(t):
            v = [self.expr(item(t), d + 1) for _ in range(rng.randrange(1, 4) if d else rng.randrange(1, 5))]
            return f"[{', '.join(x[0] for x in v)}]", f"[{', '.join(x[1] for x in v)}]"
        if t == "E":
            case = rng.choice(list(CASES)[: 5 if d > 2 else 6])
            v = [self.expr(q, d + 1) for q in CASES[case]]
            return (f"E.{case}" + (f"({', '.join(x[0] for x in v)})" if v else ""), f"({', '.join([repr(case), *(x[1] for x in v)])},)")
        v = [(f, self.expr(ft, d + 1)) for f, ft in STRUCTS[t]]
        return f"{{ {', '.join(f'{f}: {x[0]}' for f, x in v)} }}", f"{t}({', '.join(f'{f}={x[1]}' for f, x in v)})"

    def over_list(self, t, d):
        """`map` and the like, over any list, with a random function."""
        kinds = {"int": ["findIndex", "sum"], "number": ["sum"]}.get(t, ["map", "filter", "sortBy"] if is_list(t) else [])
        if not kinds:
            return None
        kind = rng.choice(kinds)
        source = t if kind in ("filter", "sortBy") else rng.choice([q for q in TYPES if is_list(q)])
        xs, x = self.expr(source, d + 2), self.new()
        self.vars.append((x, item(source), False))
        if kind in ("filter", "findIndex"):
            v = self.bool(d + 1)
        else:
            v = self.expr({"map": item(t), "sum": t}.get(kind) or rng.choice(["int", "string", "number"]), d + 1)
        self.vars.pop()
        j, f = f"{xs[0]}.{kind}({x} => {v[0]})", f"lambda {x}: {v[1]}"
        if kind == "map":
            return j, f"list(map({f}, {xs[1]}))"
        if kind == "filter":
            return j, f"list(filter({f}, {xs[1]}))"
        if kind == "sortBy":
            return j, f"sorted({xs[1]}, key={f})"
        if kind == "findIndex":
            return j, f"next((i for i, x in enumerate({xs[1]}) if ({f})(x)), -1)"
        return (f"({j} % 1000)", f"rem(add(map({f}, {xs[1]}), 0), 1000)") if t == "int" else (f"({j} * 0.125)", f"(add(map({f}, {xs[1]}), 0.0) * 0.125)")

    def arms(self):
        """Arms that cover all of E: the case or `other`, the names it gives, and the pattern."""
        some = rng.sample(list(CASES), rng.randrange(1, 7))
        out = []
        for case in some:
            names = [(self.new(), t, False) for t in CASES[case]]
            out.append((case, names, case + (f"({', '.join(n[0] for n in names)})" if names else "")))
        return out if len(some) == 6 else [*out, ("other", [], "_")]

    def bool(self, d=0):
        t = rng.choice(["E", "E[]", "int", "int", "string", "int[]", "S", "P", "S[]"])
        a, b = self.expr(t, d + 1), self.expr(t, d + 1)
        op = rng.choice(["==", "!=", "<", ">="]) if t in ("int", "string") else rng.choice(["==", "!="])
        return f"(({a[0]}) {op} ({b[0]}))", f"({a[1]} {op} {b[1]})"

    def place(self, t):
        """A place to store a `t`: (this language, Python, a condition that it exists)."""
        options = [(p, p, None) for p in self.paths(t, True)]
        for l in self.paths(f"{t}[]", True):
            i = self.calm(self.expr, "int", 2)
            options.append((f"{l}[at({i[0]}, {l}.length)]", f"{l}[at({i[1]}, len({l}))]", l))
        for l in self.paths("S[]", True):
            for f, ft in STRUCTS["S"]:
                if ft == t:
                    k = rng.randrange(5)
                    options.append((f"{l}[at({k}, {l}.length)].{f}", f"{l}[at({k}, len({l}))].{f}", l))
        return rng.choice(options) if options else None

    def block(self, n, ind, ret):
        depth = len(self.vars)
        self.depth += 1
        j, p = [], []
        for _ in range(n):
            a, b = self.stmt(ind, ret)
            j += a
            p += b
        self.vars = self.vars[:depth]
        self.depth -= 1
        return j, p or [ind + "pass"]

    def stmt(self, ind, ret):
        r, inner = rng.random(), ind + "    "
        if rng.random() < 0.12:
            called = self.changing_call(ind)
            if called:
                return called
        if r < 0.25 or not self.vars:
            t, m = rng.choice(TYPES), rng.random() < 0.8
            e, n = self.expr(t), self.new()
            self.vars.append((n, t, m))
            return [f"{ind}{'let' if m else 'const'} {n}: {t} = {e[0]}"], [f"{ind}{n} = {e[1]}"]
        if r < 0.6:
            t = rng.choice(TYPES)
            at = self.place(t)
            if at:
                e = self.calm(self.expr, t) if at[2] or t == "string" else self.expr(t)
                if t == "string" and rng.random() < 0.4:
                    # Growing in place, then a cap so that nothing explodes.
                    j, p = f"{at[0]} += {e[0]}; {at[0]} = cut({at[0]})", f"{at[1]} += {e[1]}; {at[1]} = cut({at[1]})"
                else:
                    j, p = f"{at[0]} = {e[0]}", f"_t = {e[1]}; {at[1]} = _t"
                if at[2]:
                    # The value could change the list's length in neither version.
                    return [f"{ind}if ({at[2]}.length > 0) {{ {j} }}"], [f"{ind}if len({at[2]}) > 0:", f"{inner}{p}"]
                return [ind + j], [ind + p]
        if r < 0.78:
            lists = [(l, t) for t in TYPES if is_list(t) for l in self.paths(t, True)]
            if lists:
                l, t = rng.choice(lists)
                k = rng.random()
                if k < 0.6:
                    e = self.calm(self.expr, item(t))
                    return [f"{ind}if ({l}.length < 12) {l}.push({e[0]})"], [f"{ind}if len({l}) < 12: {l}.append({e[1]})"]
                if k < 0.8:
                    return [f"{ind}if ({l}.length > 0) {l}.pop()"], [f"{ind}if len({l}) > 0: {l}.pop()"]
                i = self.calm(self.expr, "int", 2)
                return [f"{ind}if ({l}.length > 0) {l}.splice(at({i[0]}, {l}.length), 1)"], [f"{ind}if len({l}) > 0: del {l}[at({i[1]}, len({l}))]"]
        if r < 0.86 and self.depth < 3:
            k = self.bool()
            a, b = self.block(rng.randrange(1, 4), inner, ret), self.block(rng.randrange(1, 3), inner, ret)
            return ([f"{ind}if ({k[0]}) {{", *a[0], f"{ind}}} else {{", *b[0], f"{ind}}}"],
                    [f"{ind}if {k[1]}:", *a[1], f"{ind}else:", *b[1]])
        if r < 0.89 and self.depth < 3:
            # The arms often change the variable that is being matched.
            s, v = self.expr("E"), self.new()
            j, p = [f"{ind}match ({s[0]}) {{"], [f"{ind}{v} = {s[1]}"]
            for k, (case, names, head) in enumerate(self.arms()):
                depth = len(self.vars)
                self.vars += names
                a = self.block(rng.randrange(1, 4), inner, ret)
                self.vars = self.vars[:depth]
                j += [f"{ind}{head} => {{", *a[0], f"{ind}}}"]
                p.append(f"{ind}{'elif' if k else 'if'} " + ("True:" if case == "other" else f"{v}[0] == {case!r}:"))
                p += [f"{inner}{n[0]} = {v}[{i + 1}]" for i, n in enumerate(names)]
                p += a[1]
            return [*j, ind + "}"], p
        if r < 0.94 and self.loops < 2 and self.depth < 3:
            lists = [(l, t) for t in TYPES if is_list(t) or t == "string" for l in self.paths(t)]
            if lists:
                l, t = rng.choice(lists)
                n = self.new()
                self.loops += 1
                self.vars.append((n, t if t == "string" else item(t), False))
                a = self.block(rng.randrange(1, 4), inner, ret)
                self.vars.pop()
                self.loops -= 1
                return [f"{ind}for (const {n} of {l}) {{", *a[0], f"{ind}}}"], [f"{ind}for {n} in c({l}):", *a[1]]
        if r < 0.97 and self.loops:
            w, k = rng.choice(["break", "continue"]), self.bool()
            return [f"{ind}if ({k[0]}) {w}"], [f"{ind}if {k[1]}: {w}"]
        if ret:
            k, e = self.bool(), self.expr(ret)
            return [f"{ind}if ({k[0]}) return {e[0]}"], [f"{ind}if {k[1]}: return {self.result(e[1])}"]
        return [], []


def program():
    funcs, j, p = [], [PRELUDE_J], [PRELUDE_P]
    for i in range(rng.randrange(2, 6)):
        g = Gen(list(funcs))
        ret = rng.choice(TYPES)
        params = [(f"a{k}", rng.choice([ret, *TYPES]), rng.random() < 0.6) for k in range(rng.randrange(1, 4))]
        refs = [k for k in range(len(params)) if rng.random() < 0.3]
        for k in refs:
            params[k] = (*params[k][:2], True)
        g.vars, g.refs = list(params), [params[k][0] for k in refs]
        copied = [k for k, (n, t, m) in enumerate(params) if m and k not in refs and not contains(ret, t)]
        body_j = [f"    let {params[k][0]} = given{k}" for k in copied]
        body_p = [f"    {params[k][0]} = given{k}" for k in copied]
        params = [(f"given{k}" if k in copied else n, t, m) for k, (n, t, m) in enumerate(params)]
        for _ in range(rng.randrange(1, 7)):
            a, b = g.stmt("    ", ret)
            body_j += a
            body_p += b
        e = g.expr(ret)
        sig = ", ".join(f"{'ref ' if k in refs else ''}{n}: {t}" for k, (n, t, _) in enumerate(params))
        j += [f"function f{i}({sig}): {ret} {{", *body_j, f"    return {e[0]}", "}"]
        p += [f"def f{i}({', '.join(n for n, _, _ in params)}):", *body_p, f"    return {g.result(e[1])}"]
        funcs.append((f"f{i}", [t for _, t, _ in params], ret, refs))
    g = Gen(funcs)
    j.append("function main() uses Console {")
    p.append("def main():")
    for _ in range(rng.randrange(8, 25)):
        a, b = g.stmt("    ", None)
        # The assignment that lets a value move: x = f(.., x, ..).
        if g.vars and rng.random() < 0.3:
            n, t, m = rng.choice(g.vars)
            fs = [f for f in funcs if f[2] == t and t in f[1] and not f[3]]
            if m and fs:
                name, ps, _, _ = rng.choice(fs)
                k = ps.index(t)
                args = [(n, f"c({n})") if i == k else g.calm(g.expr, q, 2) for i, q in enumerate(ps)]
                a.append(f"    {n} = {name}({', '.join(x[0] for x in args)})")
                b.append(f"    {n} = {name}({', '.join(x[1] for x in args)})")
        j += a
        p += b
        if rng.random() < 0.4 and g.vars:
            for n, t, _ in g.vars:
                j.append(f"    console.log({SHOW[t]}({n}))")
                p.append(f"    print({SHOW[t]}({n}))")
    for n, t, _ in g.vars:
        j.append(f"    console.log({SHOW[t]}({n}))")
        p.append(f"    print({SHOW[t]}({n}))")
    return "\n".join([*j, "}", ""]), "\n".join([*p, "main()", ""])


def run(*cmd):
    r = subprocess.run(cmd, capture_output=True, text=True, timeout=60)
    return r.stdout if r.returncode == 0 else f"exit {r.returncode}\n{r.stdout[-300:]}{r.stderr[-600:]}"


count = built = output = 0
enough = Enough(seconds, programs=10, built=2)
with tempfile.TemporaryDirectory() as d:
    source, python, exe = pathlib.Path(d, "p." + pathlib.Path(compiler).name), pathlib.Path(d, "p.py"), pathlib.Path(d, "p.out")
    while enough.more(programs=count, built=built):
        j, p = program()
        source.write_text(j)
        python.write_text(p)
        want = run(sys.executable, python)
        assert not want.startswith("exit"), want
        results = {"run": run(compiler, "run", source)}
        # clang takes most of the time, and far longer on a big program.
        if count % 4 == 0 and len(j) < 40_000:
            made = run(compiler, "build", source, "-o", exe)
            results["build"] = made or run(exe)
            built += 1
        for name, got in results.items():
            if got != want:
                keep = pathlib.Path(tempfile.mkdtemp(prefix="lang-fuzz-"))
                (keep / source.name).write_text(j)
                (keep / "p.py").write_text(p)
                (keep / "got.txt").write_text(got)
                (keep / "want.txt").write_text(want)
                sys.exit(f"seed {seed}, program {count}: `{name}` differs from Python. Kept in {keep}")
        count += 1
        output += want.count("\n")
print(f"seed {seed}: {count} programs printed {output} lines, all as expected. {built} were also built with clang {enough}")
