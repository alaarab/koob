"""Random programs with enums, `match` and loops, in each other's conditions, indices, arguments and assignments, and with
`break`, `continue` and `return` in the middle of them. An interpreter in here, whose values never change, says what is right:
for the optimizer, without it, and sometimes as an executable. A program that goes wrong is made smaller first.

usage: fuzz_match.py COMPILER SEED SECONDS"""
import copy, json, os, pathlib, random, re, subprocess, sys, tempfile
from collections import Counter
from enough import Enough

compiler, seed, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
rnd = random.Random(seed)
ext = pathlib.Path(compiler).name
CASES = {"No": [], "Num": ["int"], "Pair": ["int", "string"], "Many": ["int[]"], "Two": ["E", "E"], "Kids": ["E[]"]}
FIELDS = {"a": "int", "e": "E", "xs": "int[]", "s": "string"}
TYPES = ["int", "int", "boolean", "string", "E", "E", "int[]", "E[]", "S", "S[]"]
PARAMS = [("n", "int"), ("s", "string"), ("e", "E"), ("xs", "int[]")]
HEAD = """
type World = { h: int, fuel: int }
type S = { a: int, e: E, xs: int[], s: string }
enum E { No, Num(int), Pair(int, string), Many(int[]), Two(E, E), Kids(E[]) }
function go(ref w: World): boolean { w.fuel -= 1; return w.fuel > 0 }
function say(ref w: World, k: int): int { w.h = (w.h * 31 + k) % 1000003; return k }
function bump(ref x: int): int { x = (x + 1) % 1000; return x }
function turn(ref e: E): int { const old = e; e = match (e) { Num(n) => E.Pair(n, "t"), Two(a, b) => b, _ => E.Num(7) }; return size(old) }
function cut(s: string): string { return s.slice(0, 12) }
function size(e: E): int { return match (e) { Two(a, b) => 1 + size(a) + size(b), Kids(all) => 1 + all.sum(x => size(x)), _ => 1 } }
function small(e: E): E { return size(e) > 9 ? E.No : e }
"""


class X(list):
    """An expression: its kind, its type, and its parts."""
class T(list):
    """A statement: its kind, and its parts."""
class B(list):
    """Statements."""
class En:
    def __init__(self, case, args=()):
        self.case, self.args = case, tuple(args)
    def __eq__(self, o):
        return (self.case, self.args) == (o.case, o.args)
class St:
    def __init__(self, fields):
        self.fields = fields
    def __eq__(self, o):
        return self.fields == o.fields
class Alias:
    """The name of an item that a loop changes stands for its place in the list."""
    def __init__(self, at):
        self.at = at
class Break(Exception): pass
class Continue(Exception): pass
class Long(Exception): pass
class Return(Exception):
    def __init__(self, v):
        self.v = v


def text(v, inside=False):
    if isinstance(v, bool):
        return "true" if v else "false"
    if isinstance(v, str):
        return json.dumps(v, ensure_ascii=False) if inside else v
    if isinstance(v, tuple):
        return "[" + ", ".join(text(x, True) for x in v) + "]"
    if isinstance(v, En):
        return f"E.{v.case}" + ("(" + ", ".join(text(x, True) for x in v.args) + ")" if v.args else "")
    if isinstance(v, St):
        return "{ " + ", ".join(f"{k}: {text(x, True)}" for k, x in v.fields.items()) + " }"
    return str(v)

def cut(s):
    # A slice includes every character that starts in the first twelve bytes.
    data = s.encode()
    end = 12
    while end < len(data) and data[end] & 0xc0 == 0x80:
        end += 1
    return data[:end].decode()

def size(e):
    return 1 + sum(size(x) for a in e.args for x in (a if isinstance(a, tuple) else [a]) if isinstance(x, En))
def rest(a, b):
    return abs(a) % b * (-1 if a < 0 else 1)


# ---- What a program does ----

class Run:
    """Every value stays as it is, so there is nothing that two variables could share."""
    def __init__(self, funcs):
        self.funcs, self.out, self.h, self.fuel, self.steps = funcs, [], 0, 0, 0

    def call(self, k, args):
        old, self.vars = getattr(self, "vars", None), [dict(zip([p[0] for p in PARAMS], args))]
        try:
            self.block(self.funcs[k][1], False)
            raise AssertionError("a function without a result")
        except Return as r:
            return r.v
        finally:
            self.vars = old
    def go(self):
        self.fuel -= 1
        return self.fuel > 0
    def say(self, k):
        self.h = rest(self.h * 31 + k, 1000003)
        return k
    def scope(self, name):
        return next(s for s in reversed(self.vars) if name in s)
    def inside(self, names, f):
        self.vars.append(names)
        depth = len(self.vars)
        try:
            return f()
        finally:
            del self.vars[depth - 1:]

    # A place is a variable, in its scope, and how to go on from there.
    def var(self, name):
        s = self.scope(name)
        return s[name].at if isinstance(s[name], Alias) else (s, name, [])
    def place(self, p):
        if p[0] == "var":
            return self.var(p[2])
        s, name, path = self.place(p[2])
        return s, name, path + [p[3] if p[0] == "field" else rest(rest(self.x(p[3]), 3) + 3, 3)]
    def read(self, at):
        v = at[0][at[1]]
        for k in at[2]:
            v = v.fields[k] if isinstance(k, str) else v[k]
        return v
    def write(self, at, new):
        def put(v, path):
            if not path:
                return new
            k = path[0]
            if isinstance(k, str):
                return St({**v.fields, k: put(v.fields[k], path[1:])})
            return v[:k] + (put(v[k], path[1:]),) + v[k + 1:]
        at[0][at[1]] = put(at[0][at[1]], at[2])

    def x(self, e):
        self.steps += 1
        if self.steps > 30000:
            raise Long()
        k = e[0]
        if k == "lit":
            return e[2]
        if k == "var":
            return self.read(self.place(e))
        if k == "field":
            return self.x(e[2]).fields[e[3]]
        if k == "item":
            # The list comes first, also if the index changes the variable that it is in.
            v, i = self.x(e[2]), rest(rest(self.x(e[3]), 3) + 3, 3)
            return v[i]
        if k == "arith":
            a, b = self.x(e[3]), self.x(e[4])
            return rest(a + b if e[2] == "+" else a - b if e[2] == "-" else a * b, 1000)
        if k == "say":
            return self.say(self.x(e[2]))
        if k in ("bump", "turn"):
            at = self.place(e[2])
            old = self.read(at)
            if k == "bump":
                self.write(at, rest(old + 1, 1000))
                return self.read(at)
            self.write(at, En("Pair", (old.args[0], "t")) if old.case == "Num" else old.args[1] if old.case == "Two" else En("Num", (7,)))
            return size(old)
        if k == "cond":
            return self.x(e[3] if self.x(e[2]) else e[4])
        if k == "and":
            return self.x(e[2]) and self.x(e[3])
        if k == "or":
            return self.x(e[2]) or self.x(e[3])
        if k == "not":
            return not self.x(e[2])
        if k == "cmp":
            a, b = self.x(e[3]), self.x(e[4])
            return {"==": lambda: a == b, "!=": lambda: not a == b, "<": lambda: a < b, "<=": lambda: a <= b, ">": lambda: a > b, ">=": lambda: a >= b}[e[2]]()
        if k == "case":
            v = En(e[2], [self.x(a) for a in e[3]])
            return En("No") if size(v) > 9 else v
        if k == "list":
            return tuple([self.x(a) for a in e[2]])
        if k == "object":
            return St({f: self.x(a) for f, a in zip(FIELDS, e[2])})
        if k == "length":
            return len(self.x(e[2]))
        if k in ("map", "sum"):
            got = [self.inside({e[3]: v}, lambda: self.x(e[4])) for v in self.x(e[2])]
            return tuple(got) if k == "map" else rest(sum(got), 1000)
        if k == "cat":
            return cut(self.x(e[2]) + self.x(e[3]))
        if k == "text":
            return cut(text(self.x(e[2])))
        if k == "call":
            return self.call(e[2], [self.x(a) for a in e[3]])
        if k == "match":
            return self.match(e[2], e[3])
        raise AssertionError(k)
    def match(self, x, arms):
        v = self.x(x)
        for patterns, body, last in arms:
            for p in patterns:
                names = None
                if p[0] == "is" and p[1] == v:
                    names = {}
                elif p[0] == "any":
                    names = {p[1]: v} if p[1] else {}
                elif p[0] == "case" and p[1] == v.case:
                    names = {n: a for n, a in zip(p[2] or [], v.args) if n != "_"}
                if names is not None:
                    def arm():
                        self.block(body, False)
                        return self.x(last) if last else None
                    return self.inside(names, lambda: self.inside({}, arm))
        raise AssertionError("no arm")

    def block(self, b, own=True):
        if own:
            return self.inside({}, lambda: self.block(b, False))
        for s in b:
            self.s(s)
    def rounds(self, more, body, step=lambda: None):
        while more():
            try:
                self.block(body)
            except Break:
                return
            except Continue:
                pass
            step()
    def s(self, s):
        self.steps += 1
        k = s[0]
        if k == "let":
            v = self.x(s[2])
            self.vars[-1][s[1]] = v
        elif k == "set":
            at = self.place(s[1])
            self.write(at, self.x(s[2]))
        elif k == "add":
            at = self.place(s[1])
            old = self.read(at)
            self.write(at, old + self.x(s[2]))
        elif k == "push":
            # The condition only reads, so the list comes first there too. The push works out its place again.
            if len(self.x(s[1])) < 7:
                at = self.place(s[1])
                v = self.x(s[2])
                self.write(at, self.read(at) + (v,))
        elif k == "if":
            self.block(s[2] if self.x(s[1]) else s[3])
        elif k == "match":
            self.match(s[1], s[2])
        elif k == "while":
            self.rounds(lambda: self.go() and self.x(s[1]), s[2])
        elif k == "for":
            def loop():
                def step():
                    at = self.var(s[1])
                    self.write(at, self.read(at) + (self.x(s[3]) if s[3] else 1))
                self.vars[-1][s[1]] = 0
                self.rounds(lambda: self.read(self.var(s[1])) < self.x(s[2]) and self.go(), s[4], step)
            self.inside({}, loop)
        elif k == "of":
            items = list(self.x(s[2]))
            def loop():
                def more():
                    if items:
                        self.vars[-1][s[1]] = items.pop(0)
                        return True
                self.rounds(more, s[3])
            self.inside({}, loop)
        elif k == "items":
            # Here the name is that of a place in the list.
            at = self.place(s[2])
            i, end = 0, len(self.read(at))
            def one():
                nonlocal i
                i += 1
                self.vars[-1][s[1]] = Alias((*at[:2], at[2] + [i - 1]))
                return True
            self.inside({}, lambda: self.rounds(lambda: i < end and one(), s[4]))
        elif k == "each":
            for v in self.x(s[2]):
                try:
                    self.inside({s[1]: v}, lambda: self.block(s[3]))
                except Return:
                    pass
        elif k == "break":
            raise Break()
        elif k == "continue":
            raise Continue()
        elif k == "return":
            raise Return(self.x(s[1]) if s[1] else None)
        elif k == "log":
            self.out.append(text(self.x(s[1])))
        elif k == "do":
            self.x(s[1])
        elif k == "block":
            self.block(s[1])
        else:
            raise AssertionError(k)


# ---- How it is written ----

def write(e):
    k = e[0]
    if k == "lit":
        return text(e[2], True)
    if k == "var":
        return e[2]
    if k == "field":
        return f"{write(e[2])}.{e[3]}"
    if k == "item":
        return f"{write(e[2])}[remainder({write(e[3])}, 3)]"
    if k == "arith":
        return f"(({write(e[3])} {e[2]} {write(e[4])}) % 1000)"
    if k == "say":
        return f"say(w, {write(e[2])})"
    if k in ("bump", "turn"):
        return f"{k}({write(e[2])})"
    if k == "cond":
        return f"({write(e[2])} ? {write(e[3])} : {write(e[4])})"
    if k in ("and", "or"):
        return f"({write(e[2])} {'&&' if k == 'and' else '||'} {write(e[3])})"
    if k == "not":
        return f"!({write(e[2])})"
    if k == "cmp":
        return f"({write(e[3])} {e[2]} {write(e[4])})"
    if k == "case":
        v = f"E.{e[2]}" + ("(" + ", ".join(map(write, e[3])) + ")" if e[3] else "")
        return f"small({v})" if e[2] in ("Two", "Kids") else v
    if k == "list":
        return "[" + ", ".join(map(write, e[2])) + "]"
    if k == "object":
        # Without parentheses it would be a block where statements can be.
        return "({ " + ", ".join(f"{f}: {write(a)}" for f, a in zip(FIELDS, e[2])) + " })"
    if k == "length":
        return f"{write(e[2])}.length"
    if k == "map":
        return f"{write(e[2])}.map({e[3]} => {write(e[4])})"
    if k == "sum":
        return f"({write(e[2])}.sum({e[3]} => {write(e[4])}) % 1000)"
    if k == "cat":
        return f"cut({write(e[2])} + {write(e[3])})"
    if k == "text":
        return f"cut(`${{{write(e[2])}}}`)"
    if k == "call":
        return f"f{e[2]}({', '.join(['w', *map(write, e[3])])})"
    if k == "match":
        return "(" + matching(e[2], e[3]) + ")"
    raise AssertionError(k)
def matching(x, arms):
    out = []
    for patterns, body, last in arms:
        ps = " | ".join(text(p[1], True) if p[0] == "is" else p[1] or "_" if p[0] == "any" else p[1] + (f"({', '.join(p[2])})" if p[2] else "") for p in patterns)
        out.append(f"{ps} => " + (write(last) if last and not body else "{ " + "; ".join([*lines(body), *([write(last)] if last else [])]) + " }"))
    return f"match ({write(x)}) {{ {', '.join(out)} }}"
def lines(b):
    return [line(s) for s in b]
def block(b):
    return "{ " + "; ".join(lines(b)) + " }"
def line(s):
    k = s[0]
    if k == "let":
        return f"let {s[1]}: {s[3]} = {write(s[2])}"
    if k in ("set", "add"):
        return f"{write(s[1])} {'=' if k == 'set' else '+='} {write(s[2])}"
    if k == "push":
        return f"if ({write(s[1])}.length < 7) {{ {write(s[1])}.push({write(s[2])}) }}"
    if k == "if":
        return f"if ({write(s[1])}) {block(s[2])}" + (f" else {block(s[3])}" if s[3] else "")
    if k == "match":
        return matching(s[1], s[2])
    if k == "while":
        return f"while (go(w) && {write(s[1])}) {block(s[2])}"
    if k == "for":
        step = f"{s[1]} += {write(s[3])}" if s[3] else f"{s[1]}++"
        return f"for (let {s[1]} = 0; {s[1]} < {write(s[2])} && go(w); {step}) {block(s[4])}"
    if k == "of":
        return f"for (const {s[1]} of {write(s[2])}) {block(s[3])}"
    if k == "items":
        return f"for (const {s[1]} of {write(s[2])}) {block(s[4])}"
    if k == "each":
        return f"{write(s[2])}.forEach({s[1]} => {block(s[3])})"
    if k in ("break", "continue"):
        return k
    if k == "return":
        return f"return {write(s[1])}" if s[1] else "return"
    if k == "log":
        return f"console.log({write(s[1])})"
    if k == "do":
        return write(s[1])
    return block(s[1])
def source(funcs, calls):
    out = [HEAD]
    for k, (ty, body) in enumerate(funcs):
        params = ", ".join(f"{n}: {t}" for n, t in PARAMS)
        out.append(f"function f{k}(ref w: World, {params}): {ty} uses Console {{\n  " + "\n  ".join(lines(body)) + "\n}")
    out.append("function main() uses Console {\n  const n = parseInt(args()[0])\n  let w: World = { h: 0, fuel: 0 }")
    for k, args in calls:
        out.append(f"  w.fuel = 60\n  console.log(f{k}({', '.join(['w', *map(write, args)])}))\n  console.log(w.h)")
    return "\n".join(out) + "\n}\n"
def result(funcs, calls):
    run = Run(funcs)
    for k, args in calls:
        run.fuel, run.vars = 60, [{"n": 3}]
        v = run.call(k, [run.x(a) for a in args])
        run.out += [text(v), str(run.h)]
    return "\n".join(run.out) + "\n"


def leaves(b):
    """Whether these statements never get to their end."""
    def one(s):
        return s[0] in ("break", "continue", "return") or s[0] == "if" and leaves(s[2]) and leaves(s[3]) or s[0] == "match" and all(leaves(a[1]) for a in s[2])
    return any(one(s) for s in b)


# ---- Making one up ----

NAMES = ["a", "b", "c", "d", "xs", "e", "n", "s"]


class Maker:
    def __init__(self):
        self.funcs, self.used, self.vars = [], Counter(), []

    def simple(self, ty):
        if ty == "int":
            return X(["lit", ty, rnd.choice([0, 1, 1, 2, 3, 5, 40])])
        if ty == "boolean":
            return X(["lit", ty, rnd.random() < 0.5])
        if ty == "string":
            return X(["lit", ty, rnd.choice(["", "a", "b", "ab", "t", "é𝄞a"])])
        if ty == "E":
            return X(["case", ty, "No", B()]) if rnd.random() < 0.3 else X(["case", ty, "Num", B([self.simple("int")])])
        if ty == "S":
            return X(["object", ty, B([self.simple(t) for t in FIELDS.values()])])
        return X(["list", ty, B([self.simple(ty[:-2]) for _ in range(3)])])

    def seen(self, ty, change=False):
        last = {v[0]: v for v in self.vars}
        return [v for v in last.values() if v[1] == ty and (v[2] or not change)]
    def place(self, ty, change=True, depth=1):
        """A variable or a part of one. Every list has three items or more."""
        some = [X(["var", ty, v[0]]) for v in self.seen(ty, change)]
        if depth >= 0:
            for f, t in FIELDS.items():
                if t == ty and (rnd.random() < 0.5 or not some):
                    p = self.place("S", change, depth - 1)
                    if p:
                        some.append(X(["field", ty, p, f]))
            if ty in ("int", "E", "S") and (rnd.random() < 0.5 or not some):
                p = self.place(ty + "[]", change, depth - 1)
                if p:
                    some.append(X(["item", ty, p, self.x("int", 1 if rnd.random() < 0.3 else 0)]))
        return rnd.choice(some) if some else None

    def x(self, ty, d):
        r = rnd.random()
        if d <= 0 or r < 0.25:
            p = self.place(ty, False, 1 if d > 0 else -1) if rnd.random() < 0.75 else None
            return p or self.simple(ty)
        if r < 0.5 and ty != "S[]":
            return self.match(ty, d)
        if r < 0.6:
            return X(["cond", ty, self.x("boolean", d - 1), self.x(ty, d - 1), self.x(ty, d - 1)])
        if r < 0.66:
            some = [k for k, f in enumerate(self.funcs) if f[0] == ty]
            if some:
                return X(["call", ty, rnd.choice(some), B([self.x(t, d - 2) for _, t in PARAMS])])
        i = lambda t="int": self.x(t, d - 1)
        if ty == "int":
            k = rnd.randrange(9)
            if k == 0:
                return X(["say", ty, i()])
            if k in (1, 2):
                p = self.place("int")
                if p:
                    return X(["bump", ty, p])
            if k == 3:
                p = self.place("E")
                if p:
                    return X(["turn", ty, p])
            if k == 4:
                return X(["length", ty, self.place(rnd.choice(["int[]", "E[]"]), False) or self.simple("int[]")])
            if k == 5:
                return self.over("sum", ty, "int", d)
            return X(["arith", ty, rnd.choice("+-*"), i(), i()])
        if ty == "boolean":
            k = rnd.randrange(8)
            if k < 4:
                return X([rnd.choice(["and", "or"]), ty, i(ty), i(ty)])
            if k == 4:
                return X(["not", ty, i(ty)])
            t = rnd.choice(["int", "int", "string", "E", "int[]", "E[]", "S"])
            return X(["cmp", ty, rnd.choice(["==", "!=", "<", "<=", ">", ">="] if t in ("int", "string") else ["==", "!="]), i(t), i(t)])
        if ty == "string":
            return X(["cat", ty, i(ty), i(ty)]) if rnd.random() < 0.5 else X(["text", ty, i(rnd.choice(["int", "E", "int[]", "S"]))])
        if ty == "E":
            c = rnd.choice(list(CASES))
            return X(["case", ty, c, B([i(t) for t in CASES[c]])])
        if ty == "S":
            return X(["object", ty, B([i(t) for t in FIELDS.values()])])
        if ty in ("int[]", "E[]") and rnd.random() < 0.5:
            return self.over("map", ty, ty[:-2], d)
        return X(["list", ty, B([i(ty[:-2]) for _ in range(rnd.randrange(3, 5))])])
    def over(self, kind, ty, gives, d):
        t = rnd.choice(["int", "E"])
        xs, name = self.place(t + "[]", False) or self.simple(t + "[]"), rnd.choice(NAMES)
        self.vars.append((name, t, False))
        old, self.jumps = self.jumps, []
        body = self.x(gives, d - 1)
        self.jumps = old
        self.vars.pop()
        return X([kind, ty, xs, name, body])

    def match(self, ty, d):
        """With a type each arm has a value, except some that leave. Without one, the arms are statements."""
        t = rnd.choice(["E", "E", "E", "int", "string", "boolean"])
        x, arms, self.used["match"] = self.x(t, d - 1), [], self.used["match"] + 1
        if t == "E":
            cases = list(CASES)
            rnd.shuffle(cases)
            left = rnd.randrange(0, 4)
            patterns = []
            while len(cases) > left:
                k = rnd.choice([1, 1, 1, 2, 3])
                group, cases = cases[:k], cases[k:]
                if k == 1 and CASES[group[0]] and rnd.random() < 0.9:
                    names = rnd.sample(NAMES, len(CASES[group[0]]))
                    patterns.append([["case", group[0], [n if rnd.random() < 0.85 else "_" for n in names]]])
                else:
                    patterns.append([["case", c, ["_"] * len(CASES[c])] for c in group])
            if cases:
                patterns.append([["any", rnd.choice(NAMES + [None] * 3)]])
        elif t == "boolean":
            patterns = [[["is", True]], [["is", False]]]
            rnd.shuffle(patterns)
        else:
            values = [-1, 0, 1, 2, 3, 5, 40] if t == "int" else ["", "a", "b", "ab", "t", "ta", "E.No"]
            rnd.shuffle(values)
            patterns = []
            for _ in range(rnd.randrange(1, 4)):
                k = rnd.choice([1, 1, 2])
                patterns.append([["is", v] for v in values[:k]])
                values = values[k:]
            patterns.append([["any", rnd.choice(NAMES + [None] * 3)]])
        must = rnd.randrange(len(patterns))
        for k, ps in enumerate(patterns):
            depth = len(self.vars)
            if ps[0][0] == "any" and ps[0][1]:
                self.vars.append((ps[0][1], t, False))
            if ps[0][0] == "case":
                self.vars += [(n, u, False) for n, u in zip(ps[0][2], CASES[ps[0][1]]) if n != "_"]
            if ty and rnd.random() < 0.55:
                body, last = B(), self.x(ty, d - 1)
            elif ty and self.jumps and k != must and rnd.random() < 0.5:
                body, last = self.block(d - 1, True, own=False), None
                self.used["leaves a value"] += 1
            else:
                body = self.block(d - 1, not ty and rnd.random() < 0.3, own=False, keep=bool(ty))
                last = self.x(ty, d - 1) if ty else None
            del self.vars[depth:]
            arms.append([ps, body, last])
        return X(["match", ty, x, arms])

    def block(self, d, leave=False, own=True, keep=False):
        """Some statements, which leave a loop or the function at the end if `leave` is set. With `keep` the names stay."""
        depth, b, here = len(self.vars), B(), set()
        for _ in range(rnd.randrange(0 if leave else 1, 4)):
            s = self.s(d, here)
            if not leaves([s]):
                b.append(s)
        if leave and self.jumps:
            b.append(self.jump())
        if not keep:
            del self.vars[depth:]
        return b
    def jump(self):
        k = rnd.choice(self.jumps)
        self.used[k] += 1
        if k != "return":
            return T([k])
        return T([k, self.x(self.ret, 1) if self.ret else None])
    def loop(self, name, ty, change, d, ret=None):
        """The body of a loop, which knows one name more."""
        self.vars.append((name, ty, change))
        old, self.jumps = self.jumps, [j for j in self.jumps if j == "return"] + ["break", "continue"]
        b = self.block(d - 1)
        self.jumps = old
        self.vars.pop()
        return b
    def head(self, ty, d):
        """A value that a loop begins with. What leaves a round in there belongs to the loop around it, and `return` to the
        function or the `forEach`. Nothing leaves from between the parentheses of a counting loop, which is an error in its step."""
        old, self.jumps = self.jumps, [] if ty == "int" else self.jumps
        e = self.x(ty, d) if d else self.place(ty)
        self.jumps = old
        return e
    def s(self, d, here):
        r = rnd.random()
        # A changed variable with the name of a parameter would count as a change of that one, which isn't allowed.
        free = [n for n in ["a", "b", "c", "d", "p", "q"] if n not in here]
        if r < 0.14 and free:
            name, ty = rnd.choice(free), rnd.choice(TYPES)
            e = self.x(ty, d)
            self.used["hidden"] += any(v[0] == name for v in self.vars)
            here.add(name)
            self.vars.append((name, ty, True))
            return T(["let", name, e, ty])
        if r < 0.45:
            ty = rnd.choice(["int", "int", "string", "E", "E", "int[]", "S", "E[]"])
            p = self.place(ty)
            if p:
                if ty in ("int", "string") and rnd.random() < 0.4:
                    e = self.x(ty, d)
                    return T(["add", p, X(["arith", ty, "+", e, X(["lit", ty, 0])]) if ty == "int" else X(["cat", ty, e, X(["lit", ty, ""])])])
                if ty in ("int[]", "E[]") and rnd.random() < 0.4:
                    return T(["push", p, self.x(ty[:-2], d)])
                return T(["set", p, self.x(ty, d)])
        if r < 0.52 or d <= 0:
            e = self.x(rnd.choice(["int", "string", "E", "boolean", "S"]), max(d, 0))
            return T(["log", e])
        if r < 0.55:
            p = self.place("int")
            return T(["do", X(["bump", "int", p]) if p else X(["say", "int", self.x("int", d)])])
        if r < 0.68:
            c = self.x("boolean", d)
            return T(["if", c, self.block(d - 1, rnd.random() < 0.4), self.block(d - 1, rnd.random() < 0.2) if rnd.random() < 0.5 else B()])
        if r < 0.78:
            m = self.match(None, d)
            return T(["match", m[2], m[3]])
        if r < 0.84:
            return T(["while", self.head("boolean", d), self.loop("w", "World", False, d)])
        if r < 0.91:
            name = rnd.choice("ij")
            limit = self.head("int", 1) if rnd.random() < 0.3 else X(["lit", "int", rnd.randrange(2, 7)])
            step = X(["arith", "int", "+", self.head("int", 1), X(["lit", "int", 1])]) if rnd.random() < 0.3 else None
            return T(["for", name, limit, step, self.loop(name, "int", False, d)])
        if r < 0.95:
            t = rnd.choice(["int", "E", "S", "string", "string"])
            name = rnd.choice(NAMES)
            self.used["characters"] += t == "string"
            source = self.head(t if t == "string" else t + "[]", d)
            return T(["of", name, source, self.loop(name, t, False, d)])
        t = rnd.choice(["int", "E", "S"])
        xs, name = self.head(t + "[]", 0), rnd.choice("ghk")
        # A list whose place needs a variable with the name of the item can't change in its loop.
        if not xs or f" {name} " in re.sub(r"\W", " ", f" {write(xs)} "):
            return T(["log", self.x("E", d)])
        if rnd.random() < 0.5:
            self.used["each"] += 1
            self.vars.append((name, t, False))
            old, self.jumps, self.ret = (self.jumps, self.ret), ["return"], None
            b = self.block(d - 1)
            self.jumps, self.ret = old
            self.vars.pop()
            return T(["each", name, xs, b])
        # The item is a part of the list, so nothing else in here changes that.
        root = xs
        while root[0] != "var":
            root = root[2]
        old, self.vars = self.vars, [(v[0], v[1], v[2] and v[0] != root[2]) for v in self.vars]
        self.vars.append((name, t, True))
        first = T(["set", X(["var", t, name]), self.x(t, 1)])
        self.vars.pop()
        b = self.loop(name, t, True, d)
        self.vars = old
        self.used["items"] += 1
        return T(["items", name, xs, None, B([first, *b])])

    def program(self):
        for _ in range(rnd.randrange(1, 4)):
            self.ret = rnd.choice(["int", "string", "E", "E", "int[]", "S"])
            self.vars, self.jumps = [(n, t, False) for n, t in PARAMS], ["return"]
            b = B()
            here = {n for n, _ in PARAMS}
            for name, ty in rnd.sample([("a", "int"), ("b", "E"), ("c", "S"), ("d", "E[]"), ("p", "S[]"), ("q", "int[]"), ("r", "string")], 5):
                e = self.x(ty, 1)
                b.append(T(["let", name, e, ty]))
                self.vars.append((name, ty, True))
                here.add(name)
            b += [s for s in [self.s(3, here) for _ in range(rnd.randrange(2, 6))] if not leaves([s])]
            b.append(T(["return", self.x(self.ret, 2)]))
            self.funcs.append((self.ret, b))
        calls = []
        self.vars, self.jumps = [("n", "int", False)], []
        n = X(["var", "int", "n"])
        for k in range(len(self.funcs)):
            for _ in range(2):
                e = rnd.choice([X(["case", "E", "No", B()]), X(["case", "E", "Num", B([n])]), X(["case", "E", "Two", B([self.simple("E"), X(["case", "E", "Pair", B([n, self.simple("string")])])])]),
                                X(["case", "E", "Many", B([self.simple("int[]")])]), X(["case", "E", "Kids", B([self.simple("E[]")])])])
                calls.append((k, B([rnd.choice([n, self.simple("int")]), self.simple("string"), e, X(["list", "int[]", B([n, self.simple("int"), n])])])))
        return self.funcs, calls


# ---- Making one smaller ----

def spots(node):
    """Each list in a program that holds statements or expressions, with the place of each."""
    if isinstance(node, (list, tuple)):
        for k, x in enumerate(node):
            if isinstance(node, list) and isinstance(x, (X, T)):
                yield node, k
            yield from spots(x)
def smaller(program, wrong):
    """Leaves out what the mistake doesn't need."""
    again = True
    while again:
        again, k = False, 0
        while True:
            now = copy.deepcopy(program)
            some = list(spots(now))
            if k >= len(some):
                break
            (at, i), tries = some[k], []
            old = at[i]
            if isinstance(old, T):
                inner = [b for b in old if isinstance(b, B)]
                tries = [[]] + [list(b) for b in inner]
            elif old[0] not in ("lit", "var") and not (old[0] in ("list", "object") and all(x[0] == "lit" for x in old[2])):
                parts = [n[j] for n, j in spots(old) if isinstance(n[j], X) and n[j][1] == old[1]]
                empty = {"int": X(["lit", "int", 0]), "boolean": X(["lit", "boolean", False]), "string": X(["lit", "string", ""]), "E": X(["case", "E", "No", B()])}
                tries = [[x] for x in ([empty[old[1]]] if old[1] in empty and old != empty[old[1]] else []) + parts[:6]]
            for new in tries:
                at[i:i + 1] = new
                if wrong(now):
                    program, again = copy.deepcopy(now), True
                    break
                at[i:i + len(new)] = [old]
            else:
                k += 1
    return program


# ---- Trying them ----

def run(path, *how, **env):
    try:
        r = subprocess.run([*how, path, *(["3"] if how else [])], capture_output=True, text=True, timeout=30, env={**os.environ, **env})
    except subprocess.TimeoutExpired:
        return "it goes on forever"
    return r.stdout + r.stderr
WAYS = {"the optimizer": {}, "no optimizer": {"SKIP_OPTIMIZER": "1"}}


def main():
    enough = Enough(seconds, programs=60)
    count = built = 0
    used = Counter()
    with tempfile.TemporaryDirectory() as d:
        path = pathlib.Path(d) / f"main.{ext}"
        def differs(program, env):
            try:
                want = result(*program)
            except (Long, Break, Continue, Return, StopIteration, AttributeError, TypeError, IndexError, KeyError, AssertionError):
                return None
            path.write_text(source(*program))
            got = run(path, compiler, "run", **env)
            return (want, got) if got != want else None
        while enough.more(programs=count):
            m = Maker()
            program = m.program()
            try:
                want = result(*program)
            except Long:
                continue
            for what, env in WAYS.items():
                found = differs(program, env)
                if not found:
                    continue
                # A program that isn't allowed is a fault of this test. It stays about the same message.
                kind = lambda f: re.sub("`[^`]*`|[0-9]+", "", f[1].split(": ", 1)[-1].split("\n")[0]) if re.search(r"\d errors?\n$", f[1]) else "other"
                program = smaller(program, lambda p: (f := differs(p, env)) and kind(f) == kind(found))
                want, got = differs(program, env) or (found[0], found[1] + "\n(only now and then)")
                keep = pathlib.Path(tempfile.gettempdir()) / f"fuzz_match_{seed}_{count}.{ext}"
                keep.write_text(source(*program))
                sys.exit(f"seed {seed}, program {count}, {what}: it is in {keep}\nwanted {want[-600:]}\ngot    {got[-900:]}\n" + source(*program)[len(HEAD):])
            if count % 30 == 7:
                path.write_text(source(*program))
                out = pathlib.Path(d) / "main"
                subprocess.run([compiler, "build", path, "-o", out], check=True, capture_output=True, timeout=120)
                got = subprocess.run([out, "3"], capture_output=True, text=True, timeout=30)
                if got.stdout + got.stderr != want:
                    keep = pathlib.Path(tempfile.gettempdir()) / f"fuzz_match_{seed}_{count}.{ext}"
                    keep.write_text(path.read_text())
                    sys.exit(f"seed {seed}, program {count}, as an executable: it is in {keep}\nwanted {want[-600:]}\ngot    {(got.stdout + got.stderr)[-600:]}")
                built += 1
            used += m.used
            count += 1
    rare = [k for k in ("match", "leaves a value", "break", "continue", "return", "hidden", "each", "items") if used[k] * 4 < count]
    assert used["characters"], "no loops over characters"
    assert not rare, f"rare: {rare} in {used}"
    print(f"seed {seed}: {count} programs did what they should, {built} also as executables, with {used['match']} times `match`, {used['leaves a value']} arms that leave instead of giving a value, {used['characters']} loops over characters and {used['break'] + used['continue']} times `break` and `continue` {enough}")


if __name__ == "__main__":
    main()
