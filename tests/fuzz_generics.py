"""Writes random programs with type parameters, and the same without them, where each function and
type is written out for each type that it is used with. Both have to say the same.

usage: fuzz_generics.py COMPILER SEED SECONDS"""
import os, pathlib, random, re, subprocess, sys, tempfile, time
from enough import Enough

compiler, seed, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
rnd = random.Random(seed)
ext = pathlib.Path(compiler).name

TYPES = {
    "Pair": (["A", "B"], "type {} = {{ first: {A}, second: {B} }}"),
    "Box": (["T"], "interface {} {{ value: {T}, more: {T}[] }}"),
    "Maybe": (["T"], "enum {} {{ None, Some({T}) }}"),
    "Tree": (["T"], "enum {} {{ Leaf, Node({Tree<T>}, {T}, {Tree<T>}) }}"),
}
# Name, type parameters, what they have to be, parameters, result, and the body. What is in braces changes with the types.
FUNCS = {
    "firstOf": (["T"], {}, ["xs: {T}[]", "other: {T}"], "{T}", "return xs.length > 0 ? xs[0] : other"),
    "pair": (["A", "B"], {}, ["a: {A}", "b: {B}"], "{Pair<A,B>}", "return { first: a, second: b }"),
    "swap": (["A", "B"], {}, ["p: {Pair<A,B>}"], "{Pair<B,A>}", "return {pair<B,A>}(p.second, p.first)"),
    "find": (["T"], {}, ["xs: {T}[]", "i: int"], "{Maybe<T>}", "return i >= 0 && i < xs.length ? {Maybe<T>}.Some(xs[i]) : {Maybe<T>}.None"),
    "or": (["T"], {}, ["x: {Maybe<T>}", "other: {T}"], "{T}", "return match (x) { Some(v) => v, None => other }"),
    "wrap": (["T"], {}, ["x: {T}", "n: int"], "{Box<T>}", "let b: {Box<T>} = { value: x, more: [] }\n  for (let i = 0; i < n; i++) b.more.push(x)\n  return b"),
    "put": (["T"], {}, ["ref b: {Box<T>}", "x: {T}"], None, "b.more.push(b.value)\n  b.value = x"),
    "total": (["T"], {"T": "int | number"}, ["xs: {T}[]"], "{T}", "let t: {T} = 0\n  for (const x of xs) t += x\n  return t"),
    "add": (["T"], {"T": "int | number | string"}, ["ref t: {Tree<T>}", "x: {T}"], None,
            "t = match (t) {\n    Leaf => {Tree<T>}.Node({Tree<T>}.Leaf, x, {Tree<T>}.Leaf)\n    Node(l, y, r) => {\n      let [a, b] = [l, r]\n      if (x < y) {add<T>}(a, x)\n      else {add<T>}(b, x)\n      {Tree<T>}.Node(a, y, b)\n    }\n  }"),
    "flat": (["T"], {}, ["t: {Tree<T>}"], "{T}[]", "return match (t) { Leaf => [], Node(l, x, r) => [...{flat<T>}(l), x, ...{flat<T>}(r)] }"),
    "groups": (["K", "V"], {"K": "int | string"}, ["ps: {Pair<K,V>}[]"], "Record<{K}, {V}[]>",
               "let out: Record<{K}, {V}[]> = {}\n  for (const p of ps) {\n    if (p.first in out) out[p.first].push(p.second)\n    else out[p.first] = [p.second]\n  }\n  return out"),
    "hurt": (["T"], {"T": "{ hp: int }"}, ["ref x: {T}", "by: int"], None, "x.hp -= by"),
    "same": (["T"], {}, ["a: {T}", "b: {T}"], "boolean", "return a == b && hash(a) == hash(b)"),
    "back": (["T"], {}, ["xs: {T}[]"], "{T}[]", "return xs.map(x => {firstOf<T>}([x], x)).reverse()"),
}


def split(args):
    """The parts between commas that aren't inside of `<>`."""
    out, depth, last = [], 0, 0
    for i, c in enumerate(args):
        depth += (c == "<") - (c == ">")
        if c == "," and depth == 0:
            out.append(args[last:i])
            last = i + 1
    return out + [args[last:]]


class Plain:
    """Writes out a copy for each type."""
    def __init__(self):
        self.done, self.code = {}, []

    def type(self, t):
        """`Pair<int,Box<string>[]>` as the name of a type without parameters."""
        t = t.replace(" ", "")
        if t.endswith("[]"):
            return self.type(t[:-2]) + "[]"
        if "<" not in t:
            return t
        name, args = t[:-1].split("<", 1)
        args = [self.type(a) for a in split(args)]
        if name == "Record":
            return f"Record<{args[0]}, {args[1]}>"
        return self.copy(name, args)

    def copy(self, name, args):
        key = (name, *args)
        if key in self.done:
            return self.done[key]
        own = self.done[key] = f"{name}{len(self.done)}" if name in TYPES else f"{name}_{len(self.done)}"
        params = (TYPES if name in TYPES else FUNCS)[name][0]
        fill = lambda s: re.sub(r"\{([A-Z]|[A-Za-z]+<[A-Z,]+>)\}", lambda m: self.type(put(m[1], dict(zip(params, args)))), s)
        if name in TYPES:
            self.code.append(fill(TYPES[name][1].replace("{}", own).replace("{{", "{").replace("}}", "}")))
        else:
            _, _, ps, ret, body = FUNCS[name]
            self.code.append(fill(f"function {own}({', '.join(ps)}){': ' + ret if ret else ''} {{\n  {body}\n}}"))
        return own


def put(t, meaning):
    return re.sub(r"\b[A-Z]\b", lambda m: meaning[m[0]], t)


def generic():
    fill = lambda s: re.sub(r"\{([A-Z]|[A-Za-z]+<[A-Z,]+>)\}", lambda m: m[1] if m[1].split("<")[0] not in FUNCS and m[1][0].isupper() else m[1].split("<")[0], s)
    bare = lambda s: re.sub(r"\{(Maybe|Tree)<T>\}\.", r"\1.", s)
    out = [fill(d.replace("{}", f"{n}<{', '.join(ps)}>").replace("{{", "{").replace("}}", "}")) for n, (ps, d) in TYPES.items()]
    for name, (types, limits, ps, ret, body) in FUNCS.items():
        params = ", ".join(t + (f" extends {limits[t]}" if t in limits else "") for t in types)
        out.append(f"function {name}<{params}>({fill(', '.join(ps))}){': ' + fill(ret) if ret else ''} {{\n  {fill(bare(body))}\n}}")
    return "\n".join(out)


HEAD = "type Bat = { name: string, hp: int }\ntype Hero = { hp: int, gold: number, tags: string[] }\n"
SIMPLE = ["int", "number", "string", "boolean", "Bat", "Hero"]


def some_type(depth=2):
    r = rnd.random()
    if depth == 0 or r < 0.5:
        return rnd.choice(SIMPLE)
    if r < 0.65:
        return some_type(depth - 1) + "[]"
    if r < 0.8:
        return f"Pair<{some_type(depth - 1)},{some_type(depth - 1)}>"
    return f"{rnd.choice(['Box', 'Maybe'])}<{some_type(depth - 1)}>"


def value(t):
    """A value that says its type, in both programs. `@T@` stands for a type's name."""
    if t.endswith("[]"):
        return "[" + ", ".join(value(t[:-2]) for _ in range(rnd.randrange(1, 4))) + "]"
    if t.startswith("Pair<"):
        a, b = split(t[5:-1])
        return f"@pair<{a},{b}>@({value(a)}, {value(b)})"
    if t.startswith("Box<"):
        return f"@wrap<{t[4:-1]}>@({value(t[4:-1])}, {rnd.randrange(3)})"
    if t.startswith("Maybe<"):
        return f"@find<{t[6:-1]}>@({value(t[6:-1] + '[]')}, {rnd.randrange(3)})"
    n = rnd.randrange(50)
    return {"int": f"{n}", "number": f"{n}.5", "string": f'"s{n}"', "boolean": rnd.choice(["true", "false"]),
            "Bat": f'{{ name: "b{n}", hp: {n} }}', "Hero": f'{{ hp: {n}, gold: {n}.25, tags: ["t{n}"] }}'}[t]


def statement(i):
    t, u = some_type(), some_type()
    kind = rnd.randrange(12)
    if kind == 0:
        return f"console.log(@firstOf<{t}>@({value(t + '[]')}, {value(t)}))"
    if kind == 1:
        return f"console.log(@swap<{t},{u}>@({value(f'Pair<{t},{u}>')}))"
    if kind == 2:
        return f"console.log(@or<{t}>@({value(f'Maybe<{t}>')}, {value(t)}))"
    if kind == 3:
        return f"let v{i} = {value(f'Box<{t}>')}\n  @put<{t}>@(v{i}, {value(t)})\n  const w{i} = v{i}\n  @put<{t}>@(v{i}, w{i}.value)\n  console.log(v{i}, w{i})"
    if kind == 4:
        n = rnd.choice(["int", "number"])
        return f"console.log(@total<{n}>@({value(n + '[]')}))"
    if kind == 5:
        k = rnd.choice(["int", "number", "string"])
        adds = "\n  ".join(f"@add<{k}>@(v{i}, {value(k)})" for _ in range(rnd.randrange(1, 9)))
        return f"let v{i}: @Tree<{k}>@ = @Tree<{k}>@.Leaf\n  {adds}\n  console.log(@flat<{k}>@(v{i}), v{i})"
    if kind == 6:
        k = rnd.choice(["int", "string"])
        return f"console.log(@groups<{k},{t}>@({value(f'Pair<{k},{t}>[]')}))"
    if kind == 7:
        b = rnd.choice(["Bat", "Hero"])
        return f"let v{i}: {b} = {value(b)}\n  @hurt<{b}>@(v{i}, 3)\n  v{i}.hurt!<{b}>(4)\n  console.log(v{i})"
    if kind == 8:
        a = value(t)
        return f"console.log(@same<{t}>@({a}, {rnd.choice([a, value(t)])}))"
    if kind == 9:
        return f"const v{i}: @{t}@ = {value(t)}\n  console.log(@same<{t}>@(v{i}, @firstOf<{t}>@([], v{i})), v{i})"
    if kind == 10:
        return f"const v{i}: @{t}[]@ = []\n  console.log(@back<{t}>@(v{i}).length, @back<{t}>@({value(t + '[]')}))"
    return f"console.log(@find<{t}>@({value(t + '[]')}, 0) == @Maybe<{t}>@.None, @pair<{t},{u}>@({value(t)}, {value(u)}).second)"


def run(code, d, name, **env):
    path = pathlib.Path(d) / f"{name}.{ext}"
    path.write_text(code)
    r = subprocess.run([compiler, "run", path], capture_output=True, text=True, timeout=30, env={**os.environ, **env})
    # The copies have names of their own.
    return re.sub(r"\b(Maybe|Tree)\d+", r"\1", r.stdout + r.stderr) + str(r.returncode)


enough = Enough(seconds, programs=100)
count = lines = 0
library = generic()
with tempfile.TemporaryDirectory() as d:
    while enough.more(programs=count):
        body = "\n  ".join(statement(i) for i in range(rnd.randrange(3, 20)))
        plain = Plain()
        method = lambda m: "." + plain.type(m[1] + "<" + m[2] + ">")
        copied = re.sub(r"\.(\w+)!<(\w+)>", method, re.sub(r"@([^@]+)@", lambda m: plain.type(m[1]), body))
        want = run(HEAD + "\n".join(plain.code) + f"\nfunction main() uses Console {{\n  {copied}\n}}\n", d, "plain")
        # A type parameter can be left out where the arguments say it.
        def said(m):
            name = m[1].split("<")[0]
            if name in FUNCS:
                return m[1] if "<" in m[1] and rnd.random() < 0.3 else name
            # `Maybe.None` gets its type from what is around it.
            return name if m[2] else m[1]
        short = re.sub(r"@([^@]+)@(\.(?:Leaf|None))?", lambda m: said(m) + (m[2] or ""), body)
        short = re.sub(r"\.(\w+)!<(\w+)>", lambda m: f".{m[1]}" + rnd.choice(["", f"<{m[2]}>"]), short)
        got = run(HEAD + library + f"\nfunction main() uses Console {{\n  {short}\n}}\n", d, "generic")
        if got != want or not want.endswith("0") and "failed" not in want:
            for name in ("plain", "generic"):
                (pathlib.Path(tempfile.gettempdir()) / f"fuzz_generics_{seed}_{name}.{ext}").write_text((pathlib.Path(d) / f"{name}.{ext}").read_text())
            sys.exit(f"seed {seed}, program {count} differs. Both are in {tempfile.gettempdir()}\nwithout type parameters:\n{want[-600:]}\nwith:\n{got[-600:]}")
        count += 1
        lines += want.count("\n")
print(f"seed {seed}: {count} programs with type parameters printed the same {lines} lines as those without {enough}")
