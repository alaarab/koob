"""Random programs, each written twice: in the language, and in Python, where whole numbers have no
limits and nothing is shared by accident. The Python one says what is right. The compiler has to agree
with its optimizer, without it, and now and then after clang. So a fault that is in all of those shows up too.

It also counts the shapes that the optimizer treats specially, and fails if one of them gets rare.
Usage: python3 tests/fuzz_reference.py COMPILER SEED SECONDS"""
import collections, math, os, pathlib, random, re, struct, subprocess, sys, tempfile, time
from enough import Enough, LONGER

compiler, seed, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
rnd = random.Random(seed)
shapes = collections.Counter()

HEAD = """type S = { a: int, on: boolean, x: number, xs: int[] }
function show(xs: int[]): string { let s = "["; for (const x of xs) s += `${x} `; return s + "]" }
function showS(s: S): string { return `{${s.a} ${s.on ? 1 : 0} ${hash(s.x)} ${show(s.xs)}}` }
function showA(l: S[]): string { let s = ""; for (const x of l) s += showS(x); return s }
function give(ref to: S[], l: S[], n: int) { if (n > 0) give(to, l, n - 1); else to = l.slice(0) }
function part(l: S[], n: int): S[] { return n > 0 ? part(l, n - 1) : l.slice(0) }
"""


# ---- What the Python programs use ----

class Fail(Exception):
    pass


class Slow(Exception):
    pass


single = False
left = 0


def tick():
    global left
    left -= 1
    if left < 0:
        raise Slow


def ck(x, line):
    if not -2**63 <= x < 2**63:
        raise Fail(line, "overflow")
    return x


def div(a, b, line):
    if b == 0:
        raise Fail(line, "overflow")
    q = abs(a) // abs(b)
    return ck(q if (a < 0) == (b < 0) else -q, line)


def rem(a, b, line):
    return a - b * div(a, b, line)


def wrap(x):
    return (x + 2**63) % 2**64 - 2**63


def at(xs, i, line):
    if not 0 <= i < len(xs):
        raise Fail(line, "no item")
    return xs[i]


def put(xs, i, x, line):
    at(xs, i, line)
    xs[i] = x


def cp(x):
    return [cp(y) for y in x] if type(x) is list else {k: cp(y) for k, y in x.items()} if type(x) is dict else x


def fl(x):
    """Rounds a result to the size that numbers have."""
    if not single or x != x or math.isinf(x):
        return float(x)
    try:
        return struct.unpack("f", struct.pack("f", x))[0]
    except OverflowError:
        return math.copysign(math.inf, x)


def fdiv(a, b):
    if b:
        return fl(a / b)
    return math.nan if a == 0 or a != a else math.copysign(math.inf, a) * math.copysign(1, b)


def fhash(x):
    bits = 0 if x == 0 else 0x7ff8000000000000 if x != x else struct.unpack("Q", struct.pack("d", x))[0]
    m = 2**64 - 1
    z = (bits + 0x9e3779b97f4a7c15) & m
    z = (z ^ z >> 30) * 0xbf58476d1ce4e5b9 & m
    z = (z ^ z >> 27) * 0x94d049bb133111eb & m
    return wrap(z ^ z >> 31)


def show(xs):
    return "[" + "".join(f"{x} " for x in xs) + "]"


def showS(s):
    return f"{{{s['a']} {int(s['on'])} {fhash(s['x'])} {show(s['xs'])}}}"


def showA(l):
    return "".join(map(showS, l))


# ---- Making programs ----

class Gen:
    """An expression is a pair of texts, for the language and for Python. `@` stands for the line."""

    def __init__(self):
        self.code, self.py, self.n, self.funcs = HEAD.count("\n") * [""], [], 0, []

    def name(self, p):
        self.n += 1
        return f"{p}{self.n}"

    def line(self, pad, k, p):
        """One line of the language, and those of Python that do the same."""
        self.code.append("  " * pad + k)
        for x in p.split("\n") if p else []:
            self.py.append("  " * pad + x.replace("@", str(len(self.code))))

    # Expressions.
    def pick(self, t, change=False):
        # The newest ones are more likely, so that they depend on each other.
        c = [n for n, vt, m in self.vars if vt == t and (m or not change)]
        return c[-1 - min(int(rnd.expovariate(0.4)), len(c) - 1)] if c else None

    def expr(self, t, d=2):
        v = self.pick(t)
        if v and rnd.random() < (0.55 if d else 0.8):
            return v, v
        return getattr(self, "make_" + t)(d)

    def small(self, d=1):
        k, p = self.expr("int", d)
        return f"({k} % 100)", f"rem({p}, 100, @)"

    def make_int(self, d):
        r = rnd.random()
        if d <= 0 or r < 0.15:
            n = rnd.choice([0, 1, 1, 2, 3, 5, 7, 10, -1, -5] * 8 + [2**31, 2**62, 2**63 - 1])
            return (f"(0 - {-n})" if n < 0 else str(n)), f"({n})"
        a, b = self.expr("int", d - 1), self.expr("int", d - 1)
        if r < 0.5:
            op = rnd.choice("++--*")
            if op == "*":
                a = self.small(d - 1)
            return f"({a[0]} {op} {b[0]})", f"ck({a[1]} {op} {b[1]}, @)"
        if r < 0.6:
            n = rnd.choice([1, 2, 3, 7, 8, 64, 1000])
            return rnd.choice([(f"({a[0]} % {n})", f"rem({a[1]}, {n}, @)"), (f"Math.trunc({a[0]} / {n})", f"div({a[1]}, {n}, @)")])
        if r < 0.63:
            return rnd.choice([(f"({a[0]} % {b[0]})", f"rem({a[1]}, {b[1]}, @)"), (f"Math.trunc({a[0]} / {b[0]})", f"div({a[1]}, {b[1]}, @)")])
        if r < 0.7:
            op, n = rnd.choice("&|^"), rnd.choice([0, 1, 3])
            return rnd.choice([(f"({a[0]} {op} {b[0]})", f"({a[1]} {op} {b[1]})"), (f"({a[0]} << {n})", f"wrap({a[1]} << {n})"), (f"({a[0]} >> {n})", f"({a[1]} >> {n})"),
                               *[(f"({a[0]} {o}% {b[0]})", f"wrap({a[1]} {o} {b[1]})") for o in "+-*"]])
        if r < 0.78:
            c = self.expr("bool", d - 1)
            return f"({c[0]} ? {a[0]} : {b[0]})", f"({a[1]} if {c[1]} else {b[1]})"
        if r < 0.9:
            t = rnd.choice(["ints", "ints", "S", "list"])
            v = self.pick(t)
            if v and t == "S":
                return rnd.choice([(f"{v}.a", f"{v}['a']"), (f"{v}.xs.length", f"len({v}['xs'])")])
            if v and rnd.random() < 0.3:
                return f"{v}.length", f"len({v})"
            if v:
                i = self.index(v)
                return (f"{v}[{i[0]}]", f"at({v}, {i[1]}, @)") if t == "ints" else (f"{v}[{i[0]}].a", f"at({v}, {i[1]}, @)['a']")
        if r < 0.94 and self.pick("ints"):
            v, x = self.pick("ints"), self.name("x")
            return rnd.choice([(f"{v}.reduce((s, {x}) => (s * 3 + {x}) % 1009, 1)", f"fold({v}, @)"), (f"({v}.some({x} => {x} > 3) ? 1 : 0)", f"int(any(x > 3 for x in {v}))")])
        plain = [f for f in self.funcs if f[2] == "int" and not f[3]]
        if plain and self.calls:
            return self.call(rnd.choice(plain), d)
        return self.small(d - 1)

    def index(self, v):
        """Usually one that exists, if the list has any."""
        k, p = self.expr("int", 0)
        if rnd.random() < 0.03:
            return k, p
        # The remainder of a negative number is negative.
        return f"(({k} & 1023) % Math.max({v}.length, 1))", f"(({p} & 1023) % max(len({v}), 1))"

    def make_num(self, d):
        r = rnd.random()
        if d <= 0 or r < 0.2:
            x = rnd.choice([0.0, 0.5, 1.5, 2.25, 0.1, 100.0])
            return str(x), f"fl({x})"
        a, b = self.expr("num", d - 1), self.expr("num", d - 1)
        if r < 0.65:
            op = rnd.choice("+-*")
            return f"({a[0]} {op} {b[0]})", f"fl({a[1]} {op} {b[1]})"
        if r < 0.75:
            return f"({a[0]} / {b[0]})", f"fdiv({a[1]}, {b[1]})"
        if r < 0.8:
            return f"Math.sqrt({a[0]} * {a[0]})", f"root(fl({a[1]} * {a[1]}))"
        if r < 0.9:
            i = self.small(d - 1)
            return f"({i[0]} / 4)", f"fl({i[1]} / 4)"
        c = self.expr("bool", d - 1)
        return f"({c[0]} ? {a[0]} : {b[0]})", f"({a[1]} if {c[1]} else {b[1]})"

    def make_bool(self, d):
        r = rnd.random()
        if d <= 0 and r < 0.3:
            return rnd.choice([("true", "True"), ("false", "False")])
        if d > 0 and r < 0.2:
            a, b = self.expr("bool", d - 1), self.expr("bool", d - 1)
            return rnd.choice([(f"({a[0]} && {b[0]})", f"({a[1]} and {b[1]})"), (f"({a[0]} || {b[0]})", f"({a[1]} or {b[1]})"), (f"!{a[0]}", f"(not {a[1]})")])
        t = rnd.choice(["int"] * 6 + ["num", "ints"])
        a, b = self.expr(t, max(d - 1, 0)), self.expr(t, 0)
        op = rnd.choice(["==", "!="] if t == "ints" else ["<", "<=", ">", ">=", "==", "!="])
        return f"({a[0]} {op} {b[0]})", f"({a[1]} {op} {b[1]})"

    def make_ints(self, d):
        v = self.pick("ints")
        if v and d > 0 and rnd.random() < 0.4:
            x = self.name("x")
            before, self.calls, calls = len(self.vars), False, self.calls
            self.vars.append((x, "int", False))
            e, c = self.small(1), self.expr("bool", 1)
            del self.vars[before:]
            self.calls = calls
            shapes["lists made from others"] += 1
            return rnd.choice([(f"{v}.map({x} => {e[0]})", f"[{e[1]} for {x} in {v}]"), (f"{v}.filter({x} => {c[0]})", f"[{x} for {x} in {v} if {c[1]}]"), (f"{v}.slice(1)", f"{v}[1:]")])
        items = [self.expr("int", d - 1) for _ in range(rnd.randrange(4))]
        # An empty list needs a type, which the place that it goes to has.
        items = items or [self.make_int(0)]
        return tuple("[" + ", ".join(i[k] for i in items) + "]" for k in (0, 1))

    def make_S(self, d):
        l = self.pick("list")
        if l and rnd.random() < 0.4:
            i = self.index(l)
            return f"{l}[{i[0]}]", f"at({l}, {i[1]}, @)"
        a, on, x, xs = self.expr("int", d - 1), self.expr("bool", d - 1), self.expr("num", d - 1), self.expr("ints", d - 1)
        s = self.pick("S")
        if s and rnd.random() < 0.4:
            return f"{{ ...{s}, a: {a[0]} }}", f"{{**{s}, 'a': {a[1]}}}"
        return f"{{ a: {a[0]}, on: {on[0]}, x: {x[0]}, xs: {xs[0]} }}", f"{{'a': {a[1]}, 'on': {on[1]}, 'x': {x[1]}, 'xs': {xs[1]}}}"

    def make_list(self, d):
        items = [self.expr("S", d - 1) for _ in range(rnd.randrange(1, 3))]
        return tuple("[" + ", ".join(i[k] for i in items) + "]" for k in (0, 1))

    def call(self, f, d):
        """Those with a list to change only stand alone, or in a `let`."""
        args = []
        for t, ref in f[1]:
            v = self.pick(t, True) if ref else None
            if ref and not v:
                return None
            e = (v, v) if ref else self.expr(t, max(d - 1, 0))
            args.append(e if ref else (e[0], f"cp({e[1]})"))
        shapes["calls"] += 1
        if self.loops:
            shapes["calls in loops"] += 1
        return f"{f[0]}({', '.join(a[0] for a in args)})", f"{f[0]}({', '.join(a[1] for a in args)})"

    # Statements. Each returns whether it always leaves.
    TYPES = {"int": "int", "num": "number", "bool": "boolean", "ints": "int[]", "S": "S", "list": "S[]"}

    def let(self, pad, t=None, change=False):
        t = t or rnd.choice(["int"] * 5 + ["num", "bool", "ints", "ints", "S", "list"])
        e, v, change = self.expr(t, 2), self.name("v"), change or rnd.random() < 0.75
        self.line(pad, f"{'let' if change else 'const'} {v}: {self.TYPES[t]} = {e[0]}", f"{v} = cp({e[1]})")
        self.vars.append((v, t, change))
        self.born[v] = len(self.loops)
        if re.fullmatch(r"\w+", e[0]):
            shapes["copies"] += 1
            if t in ("ints", "S", "list"):
                shapes["lists shared by a copy"] += 1

    def wrote(self, v):
        """Notes in which way a variable changes."""
        if self.loops and self.born.get(v, 0) < len(self.loops):
            shapes["values carried through loops"] += 1
            if self.born.get(v, 0) + 1 < len(self.loops):
                shapes["values carried through two loops"] += 1
            if self.ifs:
                shapes["values written in some rounds only"] += 1

    def change(self, pad):
        t = rnd.choice(["int"] * 6 + ["num", "bool", "ints", "ints", "ints", "S", "S", "list", "list"])
        v = self.pick(t, True)
        if not v:
            return self.let(pad)
        self.wrote(v)
        r = rnd.random()
        if t in ("ints", "list", "S") and self.loops:
            shapes["lists changed in loops"] += 1
        if t == "ints" and r < 0.8 or t == "S" and r < 0.35:
            # Also a list that is a part of something.
            k, p = (v, v) if t == "ints" else (f"{v}.xs", f"{v}['xs']")
            e = self.expr("int", 1)
            r = rnd.random()
            if r < 0.45:
                return self.line(pad, f"if ({k}.length < 30) {k}.push({e[0]})", f"if len({p}) < 30: {p}.append({e[1]})")
            if r < 0.6:
                return self.line(pad, f"if ({k}.length > 0) {k}.pop()", f"if {p}: {p}.pop()")
            i = self.expr("int", 0)
            return self.line(pad, f"if ({k}.length > 0) {k}[({i[0]} & 1023) % {k}.length] = {e[0]}", f"if {p}: put({p}, ({i[1]} & 1023) % len({p}), {e[1]}, @)")
        if t == "S" and r < 0.8:
            f, ft = rnd.choice([("a", "int"), ("a", "int"), ("on", "bool"), ("x", "num")])
            e = self.expr(ft, 1)
            return self.line(pad, f"{v}.{f} = {e[0]}", f"{v}['{f}'] = {e[1]}")
        if t == "list" and r < 0.8:
            i, e = self.expr("int", 0), self.expr("int", 1)
            if r < 0.4:
                e = self.expr("S", 1)
                return self.line(pad, f"if ({v}.length < 12) {v}.push({e[0]})", f"if len({v}) < 12: {v}.append(cp({e[1]}))")
            return self.line(pad, f"if ({v}.length > 0) {v}[({i[0]} & 1023) % {v}.length].a = {e[0]}", f"if {v}: {v}[({i[1]} & 1023) % len({v})]['a'] = {e[1]}")
        if t == "int" and r < 0.35:
            e, op = self.expr("int", 1), rnd.choice("+-")
            return self.line(pad, f"{v} {op}= {e[0]}", f"{v} = ck({v} {op} {e[1]}, @)")
        e = self.expr(t, 2 if r < 0.7 else 0)
        if t == "int" and r > 0.35 and r < 0.6:
            e = f"{e[0]} % 1000", f"rem({e[1]}, 1000, @)"
        if re.fullmatch(r"\w+", e[0]):
            shapes["copies"] += 1
            if t in ("ints", "S", "list"):
                shapes["lists shared by a copy"] += 1
        # A list that the caller gave has to stay that list.
        whole = f"{v}[:] = cp({e[1]})" if v in self.refs else f"{v} = cp({e[1]})"
        self.line(pad, f"{v} = {e[0]}", whole)

    def block(self, pad, d, n=None):
        k, start = len(self.vars), len(self.py)
        leaves = False
        for _ in range(n or rnd.randrange(1, 5)):
            leaves = self.stmt(pad, d)
            if leaves:
                break
        del self.vars[k:]
        if len(self.py) == start:
            self.py.append("  " * pad + "pass")
        return leaves

    def leave(self, pad):
        """Out of this round, this loop or this function."""
        how = rnd.choice(["break", "continue", "return"]) if self.loops else "return"
        shapes[{"break": "breaks", "continue": "continues", "return": "returns in loops" if self.loops else "early returns"}[how]] += 1
        if how == "return":
            e = self.expr(self.ret, 1)
            self.line(pad, f"return {e[0]}", f"return cp({e[1]})")
        else:
            self.line(pad, how, (self.loops[-1] + "\n" if how == "continue" and self.loops[-1] else "") + how)
        return True

    def stmt(self, pad, d):
        r = rnd.random()
        if r < 0.2 or not self.vars:
            return self.let(pad)
        if r < 0.55 or d <= 0:
            if rnd.random() < 0.15 and d <= 0 and (self.ifs or not self.loops) and pad > 1:
                return self.leave(pad)
            return self.change(pad)
        r2 = rnd.random()
        if r2 < 0.35:
            return self.again(pad) if r2 < 0.2 else self.asks(pad)
        if r < 0.63 and self.calls:
            f = [f for f in self.funcs if f[3]]
            c = f and self.call(rnd.choice(f), 1)
            if c:
                shapes["calls that change a list"] += 1
                return self.line(pad, *c)
        if r < 0.76:
            return self.branch(pad, d)
        self.loop(pad, d)

    def again(self, pad):
        """Reads an item, maybe writes to it or to another one, and reads it again. Two indexes can be the same number
        without the optimizer knowing, and lists inside of a list can be shared by a copy."""
        t = rnd.choice(["ints", "list"])
        for x in (t, "int"):
            if not self.pick(x, True):
                self.let(pad, x, change=True)
        l, total = self.pick(t, True), self.pick("int", True)
        self.wrote(l)
        self.wrote(total)
        shapes["items read again after a write"] += 1
        places = [("0", "0"), ("1", "1")] + [(f"({v} & 1)",) * 2 for v, vt, _ in self.vars if vt == "int"][-3:]
        i, k = rnd.choice(places), rnd.choice(places)
        self.line(pad, f"if ({l}.length > 1) {{", f"if len({l}) > 1:")
        pad += 1
        part, py = ("", "") if t == "ints" else rnd.choice([(".a", "['a']")] + [(".xs.length", "['xs']")] * 4)
        see = lambda x, j: (f"{x}[{j[0]}]{part}", f"len({x}[{j[1]}]{py})" if "length" in part else f"{x}[{j[1]}]{py}")
        add = lambda e: self.line(pad, f"{total} = ({total} % 1000) * 3 + {e[0]} % 1000", f"{total} = rem({total}, 1000, @) * 3 + rem({e[1]}, 1000, @)")
        # Only `push` looks whether a list is shared. Nothing else hides what the optimizer thinks.
        inside = part == ".xs.length" and rnd.random() < 0.6
        if inside:
            for j in dict.fromkeys((i, k)):
                e = self.small(0)
                self.line(pad, f"{l}[{j[0]}].xs = [{e[0]}, 1]", f"{l}[{j[1]}]['xs'] = [{e[1]}, 1]")
            self.line(pad, f"{l}[{i[0]}].xs[1] = 2", f"put({l}[{i[1]}]['xs'], 1, 2, @)")
            see = lambda x, j: (f"{x}[{j[0]}].xs[0]", f"at({x}[{j[1]}]['xs'], 0, @)")
        copy = self.name("v")
        if rnd.random() < 0.6:
            shapes["lists shared by a copy"] += 1
            if t == "list":
                shapes["lists in lists shared by a copy"] += 1
            ways = [l, f"{l}.slice(0)"] + [f"[...{l}]", f"{l}.filter(x => x.a == x.a)", f"part({l}, 2)", "give"] * (t == "list")
            how = rnd.choice(ways)
            if how == "give":
                self.line(pad, f"let {copy}: S[] = []", "")
                self.line(pad, f"give({copy}, {l}, 1)", f"{copy} = cp({l})")
            else:
                self.line(pad, f"const {copy} = {how}", f"{copy} = cp({l})")
        else:
            copy = None
        first = self.name("v")
        if part == ".xs.length" and not inside and rnd.random() < 0.5:
            # A list of its own that goes into the item, and from there into the copy.
            self.line(pad, f"let {first}: int[] = [{total} % 7]", f"{first} = [rem({total}, 7, @)]")
            self.line(pad, f"{first}.push(1)", f"{first}.append(1)")
            self.line(pad, f"{l}[{i[0]}].xs = {first}", f"{l}[{i[1]}]['xs'] = cp({first})")
            if copy:
                self.line(pad, f"const {copy}b = {l}", f"{copy}b = cp({l})")
                copy += "b"
        elif rnd.random() < 0.8:
            add(see(l, i))
        # In the middle, in a branch, or in a loop that also reads it.
        how = rnd.choice(["", "", "if", "for", "for"])
        if how == "if":
            c = self.expr("bool", 1)
            self.line(pad, f"if ({c[0]}) {{", f"if {c[1]}:")
        elif how:
            n = self.name("i")
            self.line(pad, f"for (let {n} = 0; {n} < {rnd.randrange(4)}; {n}++) {{", f"for {n} in range({{}}):")
            self.py[-1] = self.py[-1].format(re.search(r"< (\d+);", self.code[-1])[1])
        pad += bool(how)
        if how == "for":
            add(see(l, i))
        e = self.small(1)
        if inside:
            self.line(pad, f"{l}[{k[0]}].xs[0] = {e[0]}", f"put({l}[{k[1]}]['xs'], 0, {e[1]}, @)")
        elif part == ".xs.length":
            self.line(pad, f"if ({l}[{k[0]}].xs.length < 30) {l}[{k[0]}].xs.push({e[0]})", f"if len({l}[{k[1]}]['xs']) < 30: {l}[{k[1]}]['xs'].append({e[1]})")
        else:
            self.line(pad, f"{l}[{k[0]}]{part} = {e[0]}", f"{l}[{k[1]}]{py} = {e[1]}")
        if how == "for" and rnd.random() < 0.5:
            add(see(l, i))
        pad -= bool(how)
        if how:
            self.line(pad, "}", "")
        add(see(l, i))
        if copy:
            add(see(copy, i))
            add(see(copy, k))
        self.line(pad - 1, "}", "")

    def asks(self, pad):
        """What a condition says about its parts, asked again where it is known, and numbers with a small range."""
        shapes["conditions asked again"] += 1
        ints = [v for v, t, _ in self.vars if t == "int"][-5:]
        if len(ints) < 2 or not self.pick("int", True):
            return self.let(pad, "int", change=True)
        to = self.pick("int", True)
        self.wrote(to)
        n = lambda: rnd.randrange(-3, 6)

        def part(v):
            x, y = v if rnd.random() < 0.7 else f"({v} & {rnd.choice([1, 3])})", rnd.choice([str(n()), str(n()), rnd.choice(ints), f"({rnd.choice(ints)} & 3)"])
            return x, rnd.choice(["<", "<=", ">", ">=", "==", "!="]), y

        text = lambda c, py=False: f"({c[0]} {c[1]} {c[2]})".replace(" -", " 0 - ") if not py else f"({c[0]} {c[1]} {c[2]})"
        a, b = part(rnd.choice(ints)), part(rnd.choice(ints))
        op = rnd.choice([("&&", "and"), ("||", "or")])
        k, p = f"{text(a)} {op[0]} {text(b)}", f"{text(a, True)} {op[1]} {text(b, True)}"
        if rnd.random() < 0.3:
            k, p = f"!({k})", f"not ({p})"
        if rnd.random() < 0.3:
            # The condition can also be a value.
            c = self.name("v")
            self.line(pad, f"const {c} = {k}", f"{c} = {p}")
            k = p = c
            self.vars.append((c, "bool", False))

        def again(pad):
            for x in (a, b):
                y = (x[0], rnd.choice([x[1], "<", "==", ">="]), rnd.choice([x[2], str(n())]))
                add = rnd.randrange(1, 9)
                self.line(pad, f"if {text(y)} {to} = {to} % 1000 * 2 + {add}", f"if {text(y, True)}: {to} = rem({to}, 1000, @) * 2 + {add}")

        self.line(pad, f"if ({k}) {{", f"if {p}:")
        again(pad + 1)
        self.line(pad, "} else {", "else:")
        again(pad + 1)
        self.line(pad, "}", "")

    def branch(self, pad, d):
        c = self.expr("bool", 1)
        shapes["nested ifs" if self.ifs else "ifs"] += 1
        self.ifs += 1
        self.line(pad, f"if ({c[0]}) {{", f"if {c[1]}:")
        # One that leaves makes what the other one learns true afterwards.
        a = self.leave(pad + 1) if rnd.random() < 0.25 else self.block(pad + 1, d - 1)
        b = False
        if rnd.random() < 0.45:
            self.line(pad, "} else {", "else:")
            b = self.block(pad + 1, d - 1)
        self.line(pad, "}", "")
        self.ifs -= 1
        return a and b

    def loop(self, pad, d):
        kind = rnd.random()
        ifs, self.ifs, k = self.ifs, 0, len(self.vars)
        i = self.name("i")
        shapes["loops" if not self.loops else "loops in loops" if len(self.loops) == 1 else "loops in loops in loops"] += 1
        v = self.pick("ints") if kind < 0.3 else self.pick("list") if kind < 0.4 else None
        step = ""
        if v:
            t = "int" if kind < 0.3 else "S"
            part = rnd.choice(["", "", ".slice(20)", ".slice(1)"])
            self.line(pad, f"for (const {i} of {v}{part}) {{", f"for {i} in cp({v}[{part[7:-1]}:]):\n  tick()")
            self.vars.append((i, t, False))
        elif kind < 0.8:
            start, l = rnd.choice(["0", "0", "0", "1", "3"]), self.pick("ints")
            end = rnd.choice([(str(n := rnd.randrange(7)), str(n)), self.small(0), (f"{l}.length", f"len({l})") if l else ("3", "3")])
            step = f"{i} += 1"
            self.line(pad, f"for (let {i} = {start}; {i} < {end[0]}; {i}++) {{", f"{i} = {start}\nwhile {i} < {end[1]}:\n  tick()")
            self.vars.append((i, "int", False))
        else:
            # This one moves on at its start, so that `continue` can't keep it in place.
            c = self.expr("bool", 1)
            shapes["loops with a condition"] += 1
            self.line(pad, f"let {i} = 0", f"{i} = 0")
            n = rnd.randrange(1, 9)
            self.line(pad, f"while ({i} < {n} && {c[0]}) {{", f"while {i} < {n} and {c[1]}:\n  tick()")
            self.vars.append((i, "int", False))
            self.line(pad + 1, f"{i} += 1", f"{i} += 1")
        self.loops.append(step)
        if rnd.random() < 0.3:
            self.relay(pad + 1)
        leaves = self.block(pad + 1, d - 1)
        self.loops.pop()
        if step and not leaves:
            self.py.append("  " * (pad + 1) + step)
        self.line(pad, "}", "")
        self.ifs = ifs
        del self.vars[k:]

    def relay(self, pad):
        """Ints that get their values from each other, in this round or an earlier one, or keep what they had."""
        shapes["values handed from one variable to another"] += 1
        old = self.name("v")
        some = [v for v, t, m in self.vars if t == "int" and m]
        if len(some) < 2:
            return self.change(pad)
        a, b = rnd.sample(some, 2)
        lines = [(f"const {old} = {a}", f"{old} = {a}"), (f"{a} = {b}", f"{a} = {b}")]
        by = rnd.choice(["", " + 1", " - 1"])
        c = self.expr("bool", 1)
        lines.insert(rnd.choice([1, 1, 2]), (f"if ({c[0]}) {b} = {old}{by}", f"if {c[1]}: {b} = ck({old}{by}, @)"))
        for x in (a, b):
            self.wrote(x)
        for x in lines:
            self.line(pad, *x)
        self.vars.append((old, "int", False))

    def function(self):
        name = self.name("f")
        ref = rnd.random() < 0.45
        self.ret = rnd.choice(["int"] * 4 + ["ints", "S"])
        self.vars, self.loops, self.ifs, self.born, self.refs, self.calls = [], [], 0, {}, set(), True
        params = [(rnd.choice(["int", "int", "int", "num", "bool", "ints", "S", "list"]), False) for _ in range(rnd.randrange(1, 4))]
        params += [("ints", True)] * ref
        # A circle of calls ends when this gets to 0.
        deep = rnd.random() < 0.15 and self.ret == "int"
        params = [("int", False)] * deep + params
        names = [self.name("p") for _ in params]
        self.line(0, f"function {name}({', '.join(('ref ' if r else '') + f'{n}: {self.TYPES[t]}' for n, (t, r) in zip(names, params))}): {self.TYPES[self.ret]} {{", f"def {name}({', '.join(names)}):\n  tick()")
        self.vars = [(n, t, r) for n, (t, r) in zip(names, params)]
        self.refs = {n for n, (_, r) in zip(names, params) if r}
        if deep:
            shapes["functions that call themselves"] += 1
            self.line(1, f"if ({names[0]} <= 0 || {names[0]} > 5) return {names[0]}", f"if {names[0]} <= 0 or {names[0]} > 5: return {names[0]}")
            args = [(f"{names[0]} - 1", f"{names[0]} - 1")] + [(n, n if r else f"cp({n})") for n, (t, r) in zip(names[1:], params[1:])]
            v = self.name("v")
            self.line(1, f"let {v} = {name}({', '.join(a[0] for a in args)})", f"{v} = {name}({', '.join(a[1] for a in args)})")
            self.vars.append((v, "int", True))
        for _ in range(2):
            self.let(1, "int")
        leaves = False
        for _ in range(rnd.randrange(3, 8)):
            leaves = leaves or self.stmt(1, 3)
        if not leaves:
            # Comparing shows what the optimizer thinks that it knows about a number.
            seen = [v for v, t, _ in self.vars if t == "int"][-5:]
            for v in seen:
                n = rnd.randrange(-6, 7)
                op = rnd.choice(["<", "==", ">="])
                self.line(1, f"console.log({v}, {v} {op} {n} ? 1 : 0)".replace(f"{op} -", f"{op} 0 - "), f"say({v}, int({v} {op} {n}))")
            for v, t, _ in self.vars[-6:]:
                if t in ("ints", "S", "list"):
                    f = {"ints": "show", "S": "showS", "list": "showA"}[t]
                    self.line(1, f"console.log({f}({v}))", f"say({f}({v}))")
                elif t == "num":
                    self.line(1, f"console.log(hash({v}))", f"say(fhash({v}))")
            e = self.expr(self.ret, 1)
            self.line(1, f"return {e[0]}", f"return cp({e[1]})")
        self.line(0, "}", "")
        # Those that show something are marked, because everything that calls them has to say so.
        self.funcs.append((name, params, self.ret, ref))

    def main(self):
        self.vars, self.loops, self.ifs, self.born, self.refs, self.calls = [], [], 0, {}, set(), False
        self.line(0, "function main() uses Console {", "def main():")
        # The optimizer can't know these.
        given = [rnd.randrange(-6, 12) for _ in range(6)]
        self.line(1, f"let given = [{', '.join(str(g) if g >= 0 else f'0 - {-g}' for g in given)}]", f"given = {given}")
        self.vars.append(("given", "ints", True))
        for name, params, ret, _ in [f for f in self.funcs for _ in range(2)]:
            args = []
            for t, ref in params:
                k = rnd.randrange(6)
                args.append(("given", "given") if ref else (f"given[{k}]", f"at(given, {k}, @)") if t == "int" and rnd.random() < 0.7 else self.make(t))
            f = {"int": "", "ints": "show", "S": "showS"}[ret]
            self.line(1, f"console.log({f}({name}({', '.join(a[0] for a in args)})))", f"say({f}({name}({', '.join(a[1] if r else f'cp({a[1]})' for a, (_, r) in zip(args, params))})))")
            # Some of them can take items away.
            self.line(1, "while (given.length < 6) given.push(given.length)", "while len(given) < 6: given.append(len(given))")
        self.line(0, "}", "")

    def make(self, t):
        return getattr(self, "make_" + t)(1)


def reference(py):
    """What the program shows, and the line and kind of its failure if it has one."""
    global left
    left, out = 60000, []
    fold = lambda xs, line: __import__("functools").reduce(lambda s, x: rem(ck(ck(s * 3, line) + x, line), 1009, line), xs, 1)
    root = lambda x: x if x != x else fl(math.sqrt(x))
    names = {**globals(), "say": lambda *x: out.append(" ".join(map(str, x))), "fold": fold, "root": root}
    exec(compile(py, "reference", "exec"), names)
    try:
        names["main"]()
    except Fail as f:
        return out, f.args
    return out, None


def run(*cmd, **env):
    try:
        r = subprocess.run([str(c) for c in cmd], capture_output=True, text=True, timeout=20, env={**os.environ, **env})
    except subprocess.TimeoutExpired:
        return [], (0, "slow")
    m = re.search(r":(\d+): (.*)", r.stderr)
    if m or r.returncode:
        text = m[2] if m else r.stderr
        kind = "overflow" if "overflow" in text else "no item" if "there is no item" in text else text
        return r.stdout.splitlines(), (int(m[1]) if m else 0, kind)
    return r.stdout.splitlines(), None


def main():
    global single
    enough, count, failed, built, slow = Enough(seconds, programs=100, built=2), 0, 0, 0, 0
    name = pathlib.Path(compiler).name
    with tempfile.TemporaryDirectory() as d:
        path = pathlib.Path(d) / f"p.{name}"
        def rare():
            return [k for k in ALL if shapes[k] < count / 10]
        # A seed can need a few more programs to have every shape often enough.
        while enough.more(programs=count, built=built) or (count >= 50 and rare() and time.time() < enough.end + LONGER):
            g = Gen()
            for _ in range(rnd.randrange(2, 6)):
                g.function()
            g.main()
            single = rnd.random() < 0.3
            first = "const FLOAT_BITS = 32\n" if single else "\n"
            # What shows something has to say so.
            code = first + HEAD + "\n".join(re.sub(r"^(function f\d+\(.*\)(?:: [\w\[\]]+)?) \{$", r"\1 uses Console {", l) for l in g.code[HEAD.count("\n"):]) + "\n"
            py = "\n".join(g.py)
            try:
                want = reference(py)
            except (Slow, RecursionError):
                slow += 1
                continue
            path.write_text(code)
            count += 1
            failed += want[1] is not None
            ways = {"without the optimizer": run(compiler, "run", path, SKIP_OPTIMIZER="1"), "with the optimizer": run(compiler, "run", path)}
            if count % 25 == 1:
                built += 1
                out = subprocess.run([compiler, "build", str(path), "-o", f"{d}/built"], capture_output=True, text=True)
                ways["built with clang"] = run(f"{d}/built") if out.returncode == 0 else ([out.stderr], None)
            # The first line of the program is the one about numbers.
            if want[1]:
                want = want[0], (want[1][0] + 1, want[1][1])
            for how, got in ways.items():
                if got != want:
                    keep = pathlib.Path(tempfile.gettempdir()) / f"fuzz_reference_{seed}_{count}.{name}"
                    keep.write_text(code)
                    keep.with_suffix(".py").write_text(py)
                    k = next((k for k, (a, b) in enumerate(zip(got[0], want[0])) if a != b), min(len(got[0]), len(want[0])))
                    also = ", ".join(h for h, x in ways.items() if x != want)
                    sys.exit(f"{keep} is wrong {also}. Line {k + 1} is\n{got[0][k:k + 1]} {got[1]}\nand should be\n{want[0][k:k + 1]} {want[1]}")
    print(f"seed {seed}: {count} programs did what they do in Python, with and without the optimizer. {failed} stopped with a failure, {built} were also built with clang, and {slow} took too long {enough}")
    print("  " + ", ".join(f"{v} {k}" for k, v in shapes.most_common()))
    assert count < 50 or not rare(), f"these shapes got rare: {rare()}"


ALL = ["copies", "ifs", "nested ifs", "early returns", "returns in loops", "breaks", "continues", "loops", "loops in loops", "loops in loops in loops", "loops with a condition",
    "calls", "calls in loops", "calls that change a list", "functions that call themselves", "values carried through loops", "values carried through two loops",
    "values written in some rounds only", "values handed from one variable to another", "lists changed in loops", "lists shared by a copy", "lists in lists shared by a copy", "items read again after a write", "conditions asked again", "lists made from others"]
main()
