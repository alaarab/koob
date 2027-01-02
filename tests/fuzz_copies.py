"""Every value is its own copy: after `b = a`, no change to one of them can be seen in the other. The compiler shares
the memory until one of them changes, so this test shares values in every way that the language has, and then
changes one side in every way that it has. The values are lists, maps and objects inside of each other, at least three
deep, and texts. A second program in Python copies everything at once, and says what is right.

Programs run with the optimizer, without it, with every loop on several cores, and some of them after clang with checks for
memory that is used after it was given back, or never given back. It counts the ways, and fails if one gets rare.
Usage: python3 tests/fuzz_copies.py COMPILER SEED SECONDS"""
import collections, copy, os, pathlib, random, re, subprocess, sys, tempfile, time
from enough import Enough, LONGER

shapes = collections.Counter()
FLAGS = "-fsanitize=address,undefined -fno-sanitize-recover=undefined -fno-sanitize=alignment,shift,signed-integer-overflow,function -DCHECK_MEMORY -g -O0"

# Types are tuples: ("int",), ("text",), ("list", item), ("map", value), ("struct", name, ((field, type), ...)).
INT, TEXT = ("int",), ("text",)


class Types:
    """The types of a program, and a set of functions for each."""

    def __init__(self):
        self.code, self.names, self.count = [], {}, 0
        self.code += [
            "function pass<T>(x: T): T { return x }",
            "function gives<T>(f: () => T): T { return f() }",
            "function pick<T>(ref to: T, from: T, n: int) { if (n > 0) pick(to, from, n - 1); else to = from }",
            "enum Maybe<T> { None, Some(T), Two(int, T) }",
        ]

    def deep(self, n):
        """At least `n` lists or maps inside of each other."""
        if n == 0:
            return rnd.choice([INT, INT, TEXT])
        r = rnd.random()
        if r < 0.5:
            return ("list", self.deep(n - 1))
        if r < 0.7:
            return ("map", self.deep(n - 1))
        self.count += 1
        name = f"S{self.count}"
        fields = [("n", INT), ("in", self.deep(n))] if r < 0.95 else [("in", self.deep(n)), ("also", self.deep(1)), ("s", TEXT)]
        fields = [(f if f != "in" else "part", t) for f, t in fields]
        t = ("struct", name, tuple(fields))
        self.code.append(f"type {t[1]} = {{ {', '.join(f'{f}: {self.text(x)}' for f, x in fields)} }}")
        return t

    def text(self, t):
        return {"int": lambda: "int", "text": lambda: "string", "list": lambda: self.text(t[1]) + "[]", "map": lambda: f"Record<string, {self.text(t[1])}>", "struct": lambda: t[1]}[t[0]]()

    def functions(self, t):
        """The number that the functions of this type have in their names."""
        if t in self.names:
            return self.names[t]
        n = self.names[t] = len(self.names)
        name, kind = self.text(t), t[0]
        if kind in ("list", "map"):
            k = self.functions(t[1])
        body = {
            "int": lambda: "return String(x)",
            "text": lambda: "return x",
            "list": lambda: f'let s = "["; for (const y of x) s += show{k}(y) + " "; return s + "]"',
            "map": lambda: f'let s = "{{"; for (const y of Object.keys(x)) s += y + ":" + show{k}(x[y]) + " "; return s + "}}"',
            "struct": lambda: 'return "(" + ' + ' + "," + '.join(f"show{self.functions(f)}(x.{a})" for a, f in t[2]) + ' + ")"',
        }[kind]()
        self.code.append(f"function show{n}(x: {name}): string {{ {body} }}")
        self.code.append(f"function edit{n}(ref x: {name}, n: int) {{ {self.edit(t, 'x')} }}")
        self.code.append(f"function own{n}(x: {name}, n: int): string {{ let own = x; {self.edit(t, 'own')}; return show{n}(own) }}")
        self.code.append(f"function both{n}(x: {name}, y: {name}, n: int): {name} {{ let own = x; {self.edit(t, 'own')}; return n % 2 == 0 ? y : own }}")
        self.code.append(f"function matched{n}(x: {name}, two: boolean): {name} {{ const m: Maybe<{name}> = two ? Maybe.Two(1, x) : Maybe.Some(x); const o = m; return match (o) {{ Two(_, y) => y, Some(y) => y, None => x }} }}")
        self.code.append(f"function valued{n}(x: {name}): {name} {{ const m: Record<string, {name}> = {{ k: x, l: x }}; return Object.values(m)[1] }}")
        self.code.append(f"function looked{n}(x: {name}): {name} {{ let m: Record<string, {name}> = {{}}; m[\"k\"] = x; return m[\"k\"] ?? x }}")
        self.code.append(f"function beside{n}(ref to: {name}, from: {name}, n: int): string {{ {self.edit(t, 'to')}; return show{n}(from) + show{n}(to) }}")
        self.code.append(f"function changed{n}(ref x: {name}, n: int): {name} {{ {self.edit(t, 'x')}; return x }}")
        self.code.append(f"function arm{n}(x: {name}, n: int): string {{ let m = Maybe.Some(both{n}(x, x, 1)); return match (m) {{ Some(y) => {{ m = Maybe.Two(1, both{n}(y, y, 1)); let own = y; {self.edit(t, 'own')}; show{n}(y) + show{n}(own) }}, _ => \"\" }} }}")
        self.code.append(f"function pair{n}(x: {name}, n: int): {name}[] {{ let own = x; {self.edit(t, 'own')}; return [own, own] }}")
        self.code.append(f"function two{n}(x: {name}, n: int): string {{ let t = pair{n}(x, n); edit{n}(t[n % 2], n); return show{n}(t[0]) + show{n}(t[1]) }}")
        if kind == "list":
            self.code.append(f"function built{n}(x: {name}): {name} {{ let out: {name} = []; for (const y of x) out.push(y); return out }}")
            # These make something new out of a list, and then show the list as well.
            self.code.append(f"function turned{n}(x: {name}): string {{ const y = x.reverse(); return show{n}(y) + show{n}(x) }}")
            if t[1] in (INT, TEXT):
                self.code.append(f"function sorted{n}(x: {name}): string {{ const y = x.sort(); return show{n}(y) + show{n}(x) }}")
            if t[1] == INT:
                self.code.append(f"function longer{n}(x: {name}, n: int): string {{ let y = x; for (let i = 0; i < n; i++) y.push(i * 2); return show{n}(y) + show{n}(x) }}")
                self.code.append(f"function fewer{n}(x: {name}): {name} {{ let y = x; for (let i = 0; i < 100; i++) y.push(i); return y.filter(z => z == 7) }}")
                self.code.append(f"function doubled{n}(x: {name}): string {{ const own = x; const y = own.map(z => z * 2); return show{n}(y) + show{n}(own) + show{n}(x) }}")
        return n

    def edit(self, t, x):
        """Changes the first of everything, all the way down."""
        kind = t[0]
        if kind == "int":
            return f"{x} += n"
        if kind == "text":
            return f'{x} += "e"'
        if kind == "list":
            return f"if ({x}.length > 0) {{ {self.edit(t[1], x + '[0]')} }}"
        if kind == "map":
            return f'if ("a" in {x}) {{ {self.edit(t[1], x + chr(91) + chr(34) + "a" + chr(34) + chr(93))} }}'
        return "; ".join(self.edit(f, f"{x}.{a}") for a, f in t[2])


def edited(t, v, n):
    kind = t[0]
    if kind == "int":
        return v + n
    if kind == "text":
        return v + "e"
    if kind == "list" and v:
        v[0] = edited(t[1], v[0], n)
    if kind == "map" and "a" in v:
        v["a"] = edited(t[1], v["a"], n)
    if kind == "struct":
        for a, f in t[2]:
            v[a] = edited(f, v[a], n)
    return v


def show(t, v):
    kind = t[0]
    if kind == "list":
        return "[" + "".join(show(t[1], x) + " " for x in v) + "]"
    if kind == "map":
        return "{" + "".join(f"{k}:{show(t[1], v[k])} " for k in sorted(v)) + "}"
    if kind == "struct":
        return "(" + ",".join(show(f, v[a]) for a, f in t[2]) + ")"
    return str(v)


def value(t, d=0):
    kind = t[0]
    if kind == "int":
        return rnd.randrange(10)
    if kind == "text":
        return rnd.choice(["", "x", "yz"])
    if kind == "list":
        return [value(t[1], d + 1) for _ in range(rnd.choice([1, 1, 2, 2, 3] if d < 4 else [1]))]
    if kind == "map":
        return {k: value(t[1], d + 1) for k in rnd.choice([["a"], ["a", "b"], ["b"], ["a", "c"]])}
    return {a: value(f, d) for a, f in t[2]}


def literal(t, v):
    kind = t[0]
    if kind == "int":
        return str(v)
    if kind == "text":
        # One that is made while the program runs has a count, unlike a literal.
        return f'"{v}"' if rnd.random() < 0.3 else f'("{v}" + given[0].toFixed(0).slice(1))'
    if kind == "list":
        return "[" + ", ".join(literal(t[1], x) for x in v) + "]"
    if kind == "map":
        return "{ " + ", ".join(f'"{k}": {literal(t[1], x)}' for k, x in v.items()) + " }"
    return "{ " + ", ".join(f"{a}: {literal(f, v[a])}" for a, f in t[2]) + " }"


def walk(t, v):
    """The values right inside of one: what to write behind it, its key, its type and itself."""
    if t[0] == "list":
        return [(f"[{i}]", i, t[1], x) for i, x in enumerate(v)]
    if t[0] == "map":
        return [(f'["{k}"]', k, t[1], x) for k, x in v.items()]
    if t[0] == "struct":
        return [(f".{a}", a, f, v[a]) for a, f in t[2]]
    return []


class Place:
    """A variable, or a part of one."""

    def __init__(self, code, path, t, levels=0):
        self.code, self.path, self.t, self.levels = code, path, t, levels

    def get(self, env):
        v = env[self.path[0]]
        for k in self.path[1:]:
            v = v[k]
        return v

    def set(self, env, to):
        v = env
        for k in self.path[:-1]:
            v = v[k]
        assert not isinstance(v, list) or self.path[-1] < len(v)
        v[self.path[-1]] = to

    def inside(self, env):
        return [Place(self.code + c, self.path + (k,), t, self.levels + (self.t[0] != "struct")) for c, k, t, _ in walk(self.t, self.get(env))]

    def all(self, env):
        return [self] + [q for p in self.inside(env) for q in p.all(env)]


class Body:
    """The statements of one function. Each is run in Python as soon as it is made, so all its places exist."""

    def __init__(self, types, env, vars):
        self.types, self.env, self.vars, self.lines, self.pad = types, env, vars, [], 1
        self.kept = [v for v in vars]

    def name(self):
        self.types.count += 1
        return f"v{self.types.count}"

    def line(self, s):
        self.lines.append("  " * self.pad + s)

    def do(self, code, f):
        """A statement, and the same in Python."""
        self.line(code)
        f(self.env)
        self.done.append(f)

    done = []

    def number(self):
        n = rnd.randrange(1, 9)
        return (str(n), n) if rnd.random() < 0.7 else (f"given[{n}]", n)

    def share(self, x):
        """The value of a place `x`, in one of the many ways to get it. All of them give a copy."""
        t, n, c = x.t, self.types.functions(x.t), x.code
        ways = {
            "assigned": c, "returned": f"pass({c})", "matched": f"matched{n}({c}, {rnd.choice(['true', 'false'])})",
            "chosen": f"(given[1] > 5 ? {c} : {c})", "through a function that changes the other one": f"both{n}({c}, {c}, 2)",
            "among a map's values": f"valued{n}({c})", "looked up": f"looked{n}({c})", "from a function in a call": f"gives(() => {c})", "in a list and out": f"[{c}, {c}][given[1]]", "from the end": f"[{c}, {c}].at(given[1] - 2)", "reduced": f"[{c}].reduce((s, y) => y, {c})",
        }
        if t[0] == "list":
            ways.update({
                "whole slice": rnd.choice([f"{c}.slice()", f"{c}.slice(0, {c}.length)"]),
                "slice": f"{c}.slice(0)", "spread": f"[...{c}]", "filter": f"{c}.filter(y => true)", "map": f"{c}.map(y => y)", "sort": f"{c}.sort((a, b) => 0)",
                "sortBy": f"{c}.sortBy(y => 1)", "pushed one by one": f"built{n}({c})", "appended to nothing": f"[...[], ...{c}]", "joined": f"[...{c}, ...{c}].slice(0, {c}.length)",
            })
        if t[0] == "text":
            ways = {k: ways[k] for k in ("assigned", "returned", "chosen", "matched")}
        if t[0] == "struct":
            ways["object spread"] = f"{{ ...{c}, {t[2][0][0]}: {c}.{t[2][0][0]} }}"
        how = "object spread" if t[0] == "struct" and rnd.random() < 0.3 else rnd.choice(sorted(ways))
        if t[0] == "list" and rnd.random() < 0.5:
            how = rnd.choice(["slice", "whole slice", "spread", "filter", "map", "sort", "sortBy", "pushed one by one", "appended to nothing", "joined"])
        shapes["shared: " + how] += 1
        return ways[how]

    def places(self, want=lambda p: True):
        return [p for v in self.vars for p in v.all(self.env) if want(p)]

    def change(self, p, how=None):
        """One change right at a place."""
        kind, (nc, n) = p.t[0], self.number()
        k = self.types.functions(p.t)
        if kind == "int":
            how = how or rnd.choice(["=", "=", "+=", "ref"])
        elif kind == "text":
            how = how or rnd.choice(["=", "+=", "+=", "ref"])
        elif kind == "list":
            if not how and p.t[1] == INT and rnd.random() < 0.2:
                how = "filter"
            how = how or rnd.choice(["push", "pop", "splice", "insert", "insert", "whole", "ref", "each", "each"])
        elif kind == "map":
            how = how or rnd.choice(["key", "key", "delete", "delete", "whole", "ref"])
        else:
            how = how or rnd.choice(["whole", "ref"])
        if how in ("pop", "splice") and not p.get(self.env):
            how = "push"
        c, t = p.code, p.t
        if p.levels >= 3:
            shapes["changed three deep or more"] += 1
        if how == "=":
            new = n if kind == "int" else f"w{n}"
            shapes["changed: in place"] += 1
            return self.do(f"{c} = {nc}" if kind == "int" else f'{c} = "w" + String({nc})', lambda e: p.set(e, new))
        if how == "+=":
            shapes["changed: in place"] += 1
            return self.do(f"{c} += {nc}" if kind == "int" else f'{c} += String({nc})', lambda e: p.set(e, p.get(e) + (n if kind == "int" else str(n))))
        if how == "ref":
            shapes["changed: through ref"] += 1
            return self.do(f"edit{k}({c}, {nc})", lambda e: p.set(e, edited(t, p.get(e), n)))
        if how == "whole":
            others = self.places(lambda q: q.t == t)
            if rnd.random() < 0.5:
                q = rnd.choice(others)
                shapes["changed: to another part"] += 1
                return self.do(f"{c} = {self.share(q)}", lambda e: p.set(e, copy.deepcopy(q.get(e))))
            new = value(t, 2)
            shapes["changed: to something new"] += 1
            return self.do(f"{c} = {literal(t, new)}", lambda e: p.set(e, copy.deepcopy(new)))
        if how == "filter":
            shapes["changed: filter"] += 1
            return self.do(f"{c} = {c}.filter(x => x > {nc})", lambda e: p.set(e, [x for x in p.get(e) if x > n]))
        if how == "each":
            y = self.name()
            shapes["changed: in a loop over it"] += 1
            i = self.types.functions(t[1])

            def each(e):
                l = p.get(e)
                for j in range(len(l)):
                    l[j] = edited(t[1], l[j], n)
            return self.do(f"for (const {y} of {c}) {rnd.choice([f'edit{i}({y}, {nc})', '{ ' + self.types.edit(t[1], y).replace('+= n', '+= ' + nc) + ' }'])}", each)
        if how in ("push", "insert"):
            q = self.places(lambda q: q.t == t[1])
            q = rnd.choice(q) if q and rnd.random() < 0.7 else None
            new = None if q else value(t[1], 2)
            code = self.share(q) if q else literal(t[1], new)
            shapes["changed: " + how] += 1

            def grow(e):
                x = copy.deepcopy(q.get(e) if q else new)
                l = p.get(e)
                if len(l) > 40:
                    raise IndexError
                l.append(x) if how == "push" else l.insert(0, x)
            return self.do(f"{c}.push({code})" if how == "push" else f"{c}.splice(0, 0, {code})", grow)
        if how in ("pop", "splice"):
            shapes["changed: pop or splice"] += 1
            return self.do(f"{c}.pop()" if how == "pop" else f"{c}.splice(0, 1)", lambda e: p.get(e).pop() if how == "pop" else p.get(e).pop(0))
        key = rnd.choice("abcd")
        # One that is made while the program runs has a count.
        named = f'"{key}"' if rnd.random() < 0.5 else f'"{key}" + given[0].toFixed(0).slice(1)'
        if how == "delete":
            shapes["changed: key deleted"] += 1
            return self.do(f"delete {c}[{named}]", lambda e: p.get(e).pop(key, None))
        q = self.places(lambda q: q.t == t[1])
        q = rnd.choice(q) if q and rnd.random() < 0.7 else None
        new = None if q else value(t[1], 2)
        shapes["changed: key set"] += 1

        def put(e):
            x = copy.deepcopy(q.get(e) if q else new)
            p.get(e)[key] = x
        self.do(f'{c}[{named}] = {self.share(q) if q else literal(t[1], new)}', put)

    def say(self, p):
        self.do(f"console.log(show{self.types.functions(p.t)}({p.code}))", lambda e: e["say"].append(show(p.t, p.get(e))))

    def probe(self):
        """Changes a part, shares something around it, changes the part again on one side, and shows both. The first change makes
        the optimizer sure that the part isn't shared. That has to end with the copy."""
        leaves = self.places(lambda p: not walk(p.t, p.get(self.env)) and p.levels > 0) or self.places()
        leaf = rnd.choice(leaves)
        root = next(v for v in self.vars if v.path[0] == leaf.path[0])
        way = [q for q in root.all(self.env) if q.path == leaf.path[:len(q.path)]]
        whole = rnd.choice(way[:-1] or way)
        if rnd.random() < 0.85:
            self.change(leaf)
        if rnd.random() < 0.25:
            # A list of its own that goes into the middle.
            some = [q for q in way[1:-1] if q.t[0] == "list"]
            if some:
                q, v = rnd.choice(some), self.name()
                shapes["a list of its own that goes into another one"] += 1
                new = value(q.t, 2) + value(q.t, 2)
                self.do(f"let {v}: {self.types.text(q.t)} = {literal(q.t, new)}", lambda e, v=v: e.__setitem__(v, copy.deepcopy(new)))
                self.change(Place(v, (v,), q.t), "push")
                self.do(f"{q.code} = {v}", lambda e, q=q, v=v: q.set(e, copy.deepcopy(e[v])))
                self.say(Place(v, (v,), q.t)) if rnd.random() < 0.3 else None
                if len(whole.path) > len(q.path):
                    # What was there is gone.
                    whole = q
        # The copy goes into a new variable, or to where something of its type is.
        t, there = whole.t, self.places(lambda q: q.t == whole.t and q.path[:len(whole.path)] != whole.path[:len(q.path)])
        into = rnd.choice(["new", "new", "ref", "place", "place", "own"])
        if into == "place" and there:
            to = rnd.choice(there)
            shapes["shared: into a part of something"] += 1
            self.do(f"{to.code} = {self.share(whole)}", lambda e: to.set(e, copy.deepcopy(whole.get(e))))
        elif into == "own":
            # The function changes its own copy, and the caller's stays.
            nc, n = self.number()
            shapes["shared: with a function that changes its own"] += 1
            k = self.types.functions(t)
            self.do(f"console.log(own{k}({whole.code}, {nc}))", lambda e: e["say"].append(show(t, edited(t, copy.deepcopy(whole.get(e)), n))))
            to = whole
        else:
            v = self.name()
            to = Place(v, (v,), t)
            if into == "ref":
                other = value(t, 2)
                shapes["shared: given back through ref"] += 1
                self.do(f"let {v}: {self.types.text(t)} = {literal(t, other)}", lambda e: e.__setitem__(v, copy.deepcopy(other)))
                self.do(f"pick({v}, {whole.code}, {rnd.randrange(3)})", lambda e: e.__setitem__(v, copy.deepcopy(whole.get(e))))
            else:
                shapes["shared: into a new variable"] += 1
                self.do(f"let {v}: {self.types.text(t)} = {self.share(whole)}", lambda e: e.__setitem__(v, copy.deepcopy(whole.get(e))))
            self.vars.append(to)
        twin = lambda q: Place(to.code + q.code[len(whole.code):], to.path + q.path[len(whole.path):], q.t, q.levels)
        for _ in range(rnd.choice([1, 1, 2, 3])):
            side = rnd.random() < 0.5
            q = leaf
            if rnd.random() < 0.5:
                # Few places are lists or maps, so the kind comes first.
                some = whole.all(self.env)
                kind = rnd.choice(sorted({x.t[0] for x in some} - {"int", "text"}) or [leaf.t[0]])
                q = rnd.choice([x for x in some if x.t[0] == kind])
            # A change may have taken it away.
            q = q if side else twin(q)
            try:
                q.get(self.env)
            except (KeyError, IndexError):
                continue
            shapes["changed: the first one" if side else "changed: the copy"] += 1
            if len(whole.path) + 1 < len(q.path):
                shapes["changed: inside of a part that is shared"] += 1
            self.change(q)
        for q in (whole, to):
            self.say(q)

    def meets(self):
        """A value that is still in use while the variable that it came from changes."""
        how = rnd.choice(["loop", "loop", "arm", "beside", "operand"])
        lists = self.places(lambda p: p.t[0] == "list" and 0 < len(p.get(self.env)) < 5)
        if how == "loop" and not lists:
            how = "arm"
        p, (nc, n) = rnd.choice(lists if how == "loop" else self.places(lambda p: p.t not in (INT, TEXT))), self.number()
        k, t = self.types.functions(p.t), p.t
        shapes["changed while in use: " + how] += 1
        old = lambda e: copy.deepcopy(p.get(e))
        if how == "loop":
            y, i = self.name(), self.types.functions(t[1])

            def loop(e):
                if len(p.get(e)) > 12:
                    raise IndexError
                for x in old(e):
                    p.set(e, edited(t, p.get(e), n))
                    p.get(e).append(copy.deepcopy(x))
                    e["say"].append(show(t[1], x))
            self.do(f"for (const {y} of {p.code}) {{ edit{k}({p.code}, {nc}); {p.code}.push({y}); console.log(show{i}({y})) }}", loop)
            return self.say(p)
        if how == "arm":
            def arm(e):
                # Only the variable holds this one.
                y = edited(t, old(e), 1)
                e["say"].append(show(t, y) + show(t, edited(t, y, n)))
            return self.do(f"console.log(arm{k}({p.code}, {nc}))", arm)
        if how == "beside":
            def beside(e):
                had = show(t, p.get(e))
                p.set(e, edited(t, p.get(e), n))
                e["say"].append(had + show(t, p.get(e)))
            return self.do(f"console.log(beside{k}({p.code}, {p.code}, {nc}))", beside)

        def operand(e):
            first = edited(t, old(e), 1)
            p.set(e, edited(t, p.get(e), n))
            e["say"].append(show(t, first) + show(t, p.get(e)))
        self.do(f"console.log(show{k}(both{k}({p.code}, changed{k}({p.code}, {nc}), 1)) + show{k}({p.code}))", operand)

    def twice(self):
        """A variable that is named twice where its value could move out."""
        p, (nc, n) = rnd.choice(self.places(lambda p: p.t not in (INT, TEXT))), self.number()
        k, t = self.types.functions(p.t), p.t
        short = [q for q in self.places(lambda q: q.t[0] == "list" and "[" not in q.code) if 0 < len(q.get(self.env)) < 4]
        if not short or rnd.random() < 0.4:
            shapes["named twice in a return"] += 1

            def two(e):
                a = edited(t, copy.deepcopy(p.get(e)), n)
                b = edited(t, copy.deepcopy(a), n)
                e["say"].append(show(t, b) + show(t, a) if n % 2 == 0 else show(t, a) + show(t, b))
            return self.do(f"console.log(two{k}({p.code}, {nc}))", two)
        q = rnd.choice(short)
        times = rnd.choice([1, 2])
        shapes["named twice in its own new value"] += 1

        def grow(e):
            if len(q.get(e)) > 9:
                raise IndexError
            q.set(e, [copy.deepcopy(x) for _ in range(2**times) for x in q.get(e)])
        self.do(f"{q.code} = [...{q.code}, ...{q.code}]" if times == 1 else f"{q.code} = [1, 2].reduce((s, y) => [...s, ...s], {q.code})", grow)
        # Items that are the same can still change one by one.
        self.change(q.inside(self.env)[0], "ref")
        self.say(q)

    def makes(self):
        """A list made from another one, which has to stay what it is."""
        p = self.places(lambda p: p.t[0] == "list")
        flat = [x for x in p if x.t[1] in (INT, TEXT)]
        if not p:
            return self.probe()
        p = rnd.choice(flat if flat and rnd.random() < 0.7 else p)
        k, t, (nc, n) = self.types.functions(p.t), p.t, self.number()
        new = {"turned": lambda v: v[::-1]}
        if t[1] in (INT, TEXT):
            new["sorted"] = sorted
        if t[1] == INT:
            new.update(fewer=lambda v: [x for x in v + [7] if x == 7], longer=lambda v: v + [i * 2 for i in range(n)], doubled=lambda v: [x * 2 for x in v])
        how = rnd.choice(sorted(new))
        shapes["a list " + how] += 1
        more = f", {nc}" if how == "longer" else ""
        say = lambda e: e["say"].append(show(t, new[how](p.get(e))) + show(t, p.get(e)) * (2 if how == "doubled" else 1))
        call = f"{how}{k}({p.code}{more})"
        self.do(f"console.log(show{k}({call}) + show{k}({p.code}))" if how == "fewer" else f"console.log({call})", say)

    def stmt(self, depth=0):
        r = rnd.random()
        if r > 0.85:
            return self.makes()
        if r > 0.75:
            return self.twice()
        if r > 0.65:
            return self.meets()
        if depth < 2 and r < 0.35:
            return self.loop(depth)
        if depth < 2 and r < 0.45:
            c = rnd.choice(["given[1] > 0", "given[2] < 9"])
            self.line(f"if ({c}) {{")
            self.block(depth)
            return self.line("}")
        self.probe()

    def block(self, depth):
        vars = list(self.vars)
        self.pad += 1
        for _ in range(rnd.choice([1, 1, 2])):
            self.stmt(depth + 1)
        self.pad -= 1
        self.vars[:] = vars

    def loop(self, depth):
        """What is made in the first round has to work in the later ones as well, or the loop goes."""
        rounds, i = rnd.randrange(2, 4), self.name()
        lines, before, outer = len(self.lines), copy.deepcopy(self.env), self.done
        self.done = []
        counted = shapes.copy()
        end = str(rounds) if rnd.random() < 0.5 else f"given[{rounds}]"
        self.line(f"for (let {i} = 0; {i} < {end}; {i}++) {{")
        self.block(depth)
        self.line("}")
        mine, self.done = self.done, outer
        try:
            for _ in range(rounds - 1):
                for f in mine:
                    f(self.env)
        except (KeyError, IndexError, AssertionError):
            del self.lines[lines:]
            # Everyone writes to the same list of lines.
            say = self.env["say"]
            say[:] = before["say"]
            self.env.clear()
            self.env.update(before, say=say)
            shapes.clear()
            shapes.update(counted)
            return
        shapes["shared in loops"] += 1

        def all(e):
            for _ in range(rounds):
                for f in mine:
                    f(e)
        self.done.append(all)


def program():
    types = Types()
    say, code = [], []
    t = types.deep(rnd.choice([3, 3, 3, 4]))
    env = {"say": say}
    main = Body(types, env, [])
    main.done = []
    for v in "ab":
        x = value(t)
        source = literal(t, x)
        if v == "a" and rnd.random() < 0.5:
            shapes["shared: constant table"] += 1
            code.append(f"const TABLE: {types.text(t)} = {source.replace('given[0]', '(0)')}")
            source = "TABLE"
            env["TABLE"] = copy.deepcopy(x)
        main.do(f"let {v}: {types.text(t)} = {source}", lambda e: e.__setitem__(v, x))
        main.vars.append(Place(v, (v,), t))
    for _ in range(rnd.randrange(2, 5)):
        # A function gets one variable to change, and a copy of another one that it may keep and change as well.
        f = main.name()
        # Rust can also lend the same state twice, even to a rule changing its first argument.
        other = rnd.choice(["a", "b", "b"])
        if other == "a":
            shapes["shared: ref and value together"] += 1
        inner = {"say": say, "p": env["a"], "q": copy.deepcopy(env[other])}
        body = Body(types, inner, [Place("p", ("p",), t), Place("q", ("q",), t)])
        body.done = []
        body.line("let q = q0")
        for _ in range(rnd.randrange(3, 9)):
            body.stmt()
        body.say(Place("p", ("p",), t))
        body.say(Place("q", ("q",), t))
        code += [f"function {f}(ref p: {types.text(t)}, q0: {types.text(t)}, given: int[]) uses Console {{"] + body.lines + ["}"]
        main.line(f"{f}(a, {other}, given)")
        env["a"] = inner["p"]
        main.say(Place("b", ("b",), t))
        if rnd.random() < 0.5:
            main.stmt(1)
    main.say(Place("a", ("a",), t))
    if "TABLE" in env:
        main.say(Place("TABLE", ("TABLE",), t))
    code = types.code + code + ["function main() uses Console {", f"  let given = [{', '.join(map(str, range(10)))}]"] + main.lines + ["}"]
    return "\n".join(code) + "\n", say


def run(*cmd, **env):
    try:
        r = subprocess.run([str(c) for c in cmd], capture_output=True, text=True, timeout=60, env={**os.environ, **env})
    except subprocess.TimeoutExpired:
        return ["took too long"]
    return r.stdout.splitlines() + ([f"exit {r.returncode}: {(r.stderr or r.stdout)[:3000]}"] if r.returncode else [])


def checking(d):
    """A compiler that adds the checks. It is a program of its own, because CLANG can only name one."""
    if os.name == "nt":
        return None
    (d / "empty.c").write_text("int main(void) { return 0; }")
    # With some versions of clang and macOS, even an empty program with these checks never ends.
    for real in (os.environ.get("CLANG", "clang"), "/usr/bin/clang"):
        clang = d / "clang"
        clang.write_text(f'#!/bin/sh\nexec "{real}" "$@" {FLAGS}\n')
        clang.chmod(0o755)
        try:
            if subprocess.run([clang, d / "empty.c", "-o", d / "empty"], capture_output=True).returncode == 0 and subprocess.run([d / "empty"], timeout=10).returncode == 0:
                return clang
        except subprocess.TimeoutExpired:
            pass
    sys.exit("no clang here can check memory, which needs its address sanitizer")


def coverage(seconds, clang, env=os.environ):
    if clang is None:
        return Enough(seconds, env=env, programs=20)
    return Enough(seconds, env=env, programs=20, with_checked_memory=5)


def main():
    count, checked = 0, 0
    def rare():
        return [k for k in ALL if shapes[k] < count / 10]

    name = pathlib.Path(compiler).stem
    with tempfile.TemporaryDirectory() as d:
        clang = checking(pathlib.Path(d))
        # Looking for one can take longer than all the rest.
        enough = coverage(seconds, clang)
        path = pathlib.Path(d) / f"p.{name}"
        # A seed can need a few more programs to exercise every shape often enough.
        while enough.more(programs=count, with_checked_memory=checked) or (count >= 50 and rare() and time.time() < enough.end + LONGER):
            before = shapes.copy()
            code, want = program()
            if sum(map(len, want)) > 200_000:
                shapes.clear()
                shapes.update(before)
                continue
            path.write_text(code)
            count += 1
            ways = {"without the optimizer": run(compiler, "run", path, SKIP_OPTIMIZER="1"), "with the optimizer": run(compiler, "run", path)}
            if count % 4 == 0:
                ways["on several cores"] = run(compiler, "run", path, SHARE_ALL="1")
                ways["backwards"] = run(compiler, "run", path, SHARE_ALL=f"backwards{count}", MAX_CORES="4")
            if count % 4 == 1 and clang:
                checked += 1
                skip = {"SKIP_OPTIMIZER": "1"} if checked % 4 == 0 else {}
                ways["with checked memory"] = run(compiler, "build", path, "-o", f"{d}/built", CLANG=str(clang), **skip) or run(f"{d}/built")
            for how, got in ways.items():
                if got != want:
                    keep = pathlib.Path(tempfile.gettempdir()) / f"fuzz_copies_{seed}_{count}.{name}"
                    keep.write_text(code)
                    k = next((k for k, (a, b) in enumerate(zip(got, want)) if a != b), min(len(got), len(want)))
                    also = ", ".join(h for h, x in ways.items() if x != want)
                    sys.exit(f"{keep} is wrong {also}. Line {k + 1} is\n{chr(10).join(got[k:k + 1])}\nand should be\n{want[k:k + 1]}")
    memory = "memory checks skipped on Windows" if clang is None else f"{checked} ran with checked memory"
    print(f"seed {seed}: in {count} programs, no copy changed with what it was made from. {memory} {enough}")
    print("  " + ", ".join(f"{v} {k}" for k, v in shapes.most_common()))
    assert count < 50 or not rare(), f"these shapes got rare: {rare()}"


ALL = ["shared: " + s for s in ("constant table", "assigned", "returned", "matched", "chosen", "through a function that changes the other one", "from a function in a call", "among a map's values", "looked up", "in a list and out", "from the end", "reduced",
    "slice", "whole slice", "spread", "filter", "map", "sort", "sortBy", "pushed one by one", "appended to nothing", "joined", "object spread", "into a part of something", "with a function that changes its own",
    "given back through ref", "ref and value together", "into a new variable")] + ["changed: " + s for s in ("in place", "through ref", "to another part", "to something new", "in a loop over it", "push", "insert",
    "pop or splice", "key deleted", "key set", "the first one", "the copy", "inside of a part that is shared")] + ["changed three deep or more", "shared in loops", "a list of its own that goes into another one",
    "a list turned", "a list sorted", "a list longer", "a list doubled", "a list fewer",
    "named twice in a return", "named twice in its own new value",
    "changed while in use: loop", "changed while in use: arm", "changed while in use: beside", "changed while in use: operand"]
if __name__ == "__main__":
    compiler, seed, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
    rnd = random.Random(seed)
    main()
