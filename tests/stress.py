"""Programs at the edge of what the language can take: nested deeply, with large lists, running for long, or with one mistake in them.
Python works out what each one has to print, or which line is wrong and why. All of it runs in the compiler and, now and then, built.

It stops at the first program that goes wrong and keeps it, so that nothing crashes again and again.
usage: stress.py COMPILER SEED SECONDS [KIND]     KIND is deep, large, long or wrong"""
import collections, os, pathlib, random, re, subprocess, sys, tempfile, time
from enough import Enough

compiler, seed, seconds = pathlib.Path(sys.argv[1]).resolve(), int(sys.argv[2]), float(sys.argv[3])
only = sys.argv[4] if len(sys.argv) > 4 else ""
name = compiler.stem
rnd = random.Random(seed)
made = collections.Counter()
# How deep each kind of source can be today. Up to here it has to work, and only deeper than this may the compiler refuse it.
DEEPEST = {"arrays": 97, "brackets": 97, "calls": 97, "choices": 195, "else": 197, "enums": 97, "functions": 65, "ifs": 197, "lists": 98, "loops": 197,
    "maps": 98, "matches": 97, "minus": 65, "objects": 98, "sums": 999, "texts": 97, "types": 13}
TOO_DEEP = r"nested too deeply|expression is too long|no end to the types"


# What a program prints before it stops, and why it does.
Stops = collections.namedtuple("Stops", "out why")


def say(*lines, before=""):
    return before + "function main() uses Console {\n" + "\n".join(lines) + "\n}\n"


# ---- Deep: the source is nested, or the values are ----

def deep_source():
    """One thing inside of itself, n times. Below the limit the result is right, and above it the compiler says so."""
    kind = rnd.choice(sorted(DEEPEST))
    most = DEEPEST[kind]
    n = rnd.choice([rnd.randrange(1, most + 1), rnd.randrange(1, most + 1), most, rnd.randrange(most, 2 * most), rnd.choice([1000, 5000, 30000])])
    x = rnd.randrange(1, 100)
    types = "enum E { End(int), More(E) }\ntype G<T> = { x: T }\nfunction same(n: int): int { return n }\nfunction ask(f: () => int): int { return f() + 1 }\n"
    kinds = {
        "arrays": (say(f"let a: int{'[1]' * n} = {'[' * n}{x}{']' * n}", f"console.log(a{'[0]' * n})"), x),
        "brackets": (say(f"console.log({'(' * n}{x}{')' * n})"), x),
        "lists": (say(f"const l = {'[' * n}{x}{']' * n}", f"console.log(l{'[0]' * n})"), x),
        "objects": (say(f"const o = {'{ x: ' * n}{x}{' }' * n}", f"console.log(o{'.x' * n})", before="".join(f"type T{i} = {{ x: {f'T{i + 1}' if i + 1 < n else 'int'} }}\n" for i in range(n))).replace("const o =", "const o: T0 ="), x),
        "calls": (say(f"console.log({'same(' * n}{x}{')' * n})"), x),
        "functions": (say(f"console.log({'ask(() => ' * n}{x}{')' * n})"), x + n),
        "texts": (say(f"console.log({'`a${' * n}{x}{'}`' * n})"), "a" * n + str(x)),
        "choices": (say(f"const y = {x}", f"console.log({''.join(f'y == {1000 + i} ? {i} : ' for i in range(n))}y)"), x),
        "minus": (say(f"const y = {x}", f"console.log({'-(' * n}y{')' * n})"), x if n % 2 == 0 else -x),
        "sums": (say(f"const y = {x}", f"console.log({' + '.join(['y'] * n)})"), x * n),
        "ifs": (say("let y = 0", "if (y >= 0) {\n" * n, "y++", "}\n" * n, "console.log(y)"), 1),
        "else": (say(f"const y = {x + n - 1}", "let z = 0", " else ".join(f"if (y == {x + i}) {{ z = {i} }}" for i in range(n)), "console.log(z)"), n - 1),
        "loops": (say("let y = 0", "".join(f"for (let i{i} = 0; i{i} < {2 if i < 6 else 1}; i{i}++) {{\n" for i in range(n)), "y++", "}\n" * n, "console.log(y)"), 2 ** min(n, 6)),
        "matches": (say(f"const y = {x}", f"console.log({f'match (y) {{ {x} => ' * n}y{', _ => 0 }' * n})"), x),
        "enums": (say(f"let e = {'E.More(' * n}E.End({x}){')' * n}", "let d = 0", "let on = true", "while (on) { match (e) { More(m) => { e = m; d++ }\nEnd(z) => { d += z; on = false } } }", "console.log(d)"), n + x),
        "types": (say(f"const o: {'G<' * n}int{'>' * n} = {'{ x: ' * n}{x}{' }' * n}", f"console.log(o{'.x' * n})"), x),
        "maps": (say(f"let m: {'Record<int, ' * n}int{'>' * n} = {'{ 1: ' * n}{x}{' }' * n}", f"m{'[1]' * n} += 1", f"console.log(m{'[1]' * n})"), x + 1),
    }
    code, want = kinds[kind]
    return f"deep {kind}", types + code, f"{want}\n", n > most


def deep_values():
    """A value that holds itself, or calls, n deep when the program runs."""
    n = rnd.choice([10, 1000, rnd.randrange(1, 300_000)])
    x = rnd.randrange(1, 100)
    if rnd.random() < 0.15:
        code = f"function ever(n: int): int {{ return ever(n + {x}) + 1 }}\n" + say(f'console.log("before")', f"console.log(ever({n}))")
        return "deep endless", code, Stops("before\n", "ran out of stack"), False
    chain = "enum Chain { End, Link(int, Chain) }\ntype Tree = { n: int, kids: Tree[] }\n"
    if rnd.random() < 0.5:
        # Made, copied, changed, compared by walking, and given back.
        code = chain + say("let c = Chain.End", f"for (let i = 0; i < {n}; i++) c = Chain.Link(i % 7 + {x}, c)", "const old = c",
            f"c = Chain.Link(1, c)", "let sum = 0", "let at = c", "let on = true",
            "while (on) { match (at) { Link(v, next) => { sum += v; at = next }\nEnd => { on = false } } }", "console.log(sum)",
            "console.log(c == old, old == old, hash(c) == hash(old), [old].includes(c))",
            "at = old", "c = Chain.End", "let count = 0", "on = true",
            "while (on) { match (at) { Link(v, next) => { count++; at = next }\nEnd => { on = false } } }", "console.log(count)")
        return "deep chain", code, f"{sum(i % 7 + x for i in range(n)) + 1}\nfalse true false false\n{n}\n", False
    n = rnd.randrange(1, 5000)
    code = chain + f"""function grow(n: int): Tree {{ return {{ n: n * {x}, kids: n > 0 ? [grow(n - 1)] : [] }} }}
function total(t: Tree): int {{ return t.n + t.kids.sum(k => total(k)) }}
function bump(ref t: Tree) {{ t.n++; for (const k of t.kids) bump(k) }}
""" + say(f"let t = grow({n})", "const old = t", "bump(t)", "console.log(total(t), total(old), t == old, old == old, hash(old) == hash(old))")
    was = x * n * (n + 1) // 2
    return "deep tree", code, f"{was + n + 1} {was} false true true\n", False


# ---- Large ----

def large_values():
    n = rnd.choice([1000, 100_000, rnd.randrange(1, 300_000)])
    a, b, m = rnd.randrange(1, 10**6) | 1, rnd.randrange(10**6), rnd.choice([10, 1000, 10**9 + 7])
    xs = [(i * a + b) % m for i in range(n)]
    fill = [f"let xs: int[] = []", f"for (let i = 0; i < {n}; i++) xs.push((i * {a} + {b}) % {m})"]
    kind = rnd.choice(["list", "list", "text", "map", "words", "objects", "lists in lists"])
    if kind == "list":
        i, j, k = rnd.randrange(n), rnd.randrange(n + 1), rnd.randrange(1, 50)
        s = sorted(xs)
        out = [s[i], s[0], s[-1], sum(xs[j:]), sum(x % k == 0 for x in xs), xs[::-1][i], xs.index(xs[i]), max(xs)]
        cut = xs[:i] + [7] + xs[i:]
        out += [len(cut), cut[-1], sum(cut) % 1009]
        code = say(*fill, "const s = xs.sort()", f"console.log(s[{i}], s[0], s.at(-1), xs.slice({j}).sum(x => x), xs.filter(x => x % {k} == 0).length, xs.reverse()[{i}], xs.indexOf(xs[{i}]), xs.reduce((a, x) => Math.max(a, x), 0))",
            "let cut = xs", f"cut.splice({i}, 0, 7)", "console.log(cut.length, cut.at(-1), cut.sum(x => x) % 1009)", "console.log(xs.length, xs == cut)")
        want = " ".join(map(str, out[:8])) + "\n" + " ".join(map(str, out[8:])) + f"\n{n} false\n"
    elif kind == "text":
        n = min(n, 200_000)
        xs = xs[:n]
        t = ",".join(map(str, xs))
        fill[1] = fill[1].replace(fill[1].split("< ")[1].split(";")[0], str(n), 1)
        i = rnd.randrange(len(t))
        code = say(*fill, 'const t = xs.map(x => String(x)).join(",")', 'let u = ""', "for (const x of xs) u += `${x},`", f'console.log(t.length, t + "," == u, t.split(",").length, t.replaceAll("1", "é").length, t.slice({i}, {i + 20}), t.lastly())',
            before='function lastly(s: string): int { return parseInt(s.split(",").at(-1)) }\n')
        want = f"{len(t)} true {n} {len(t) + t.count('1')} {t[i:i + 20]} {xs[-1]}\n"
    elif kind == "map":
        n = min(n, 200_000)
        xs = xs[:n]
        fill[1] = f"for (let i = 0; i < {n}; i++) xs.push((i * {a} + {b}) % {m})"
        have, words = {}, rnd.random() < 0.5
        for i, x in enumerate(xs):
            have[x] = have.get(x, 0) + i
        for x in xs[: n // 3]:
            have.pop(x, None)
        keys = sorted(have, key=lambda k: str(k) if words else k)
        key = "`${x}`" if words else "x"
        code = say(*fill, f"let m: Record<{'string' if words else 'int'}, int> = {{}}", "let i = 0", f"for (const x of xs) {{ m[{key}] = (m[{key}] ?? 0) + i; i++ }}",
            f"for (const x of xs.slice(0, {n // 3})) delete m[{key}]", "const keys = Object.keys(m)", "console.log(m.length, Object.values(m).sum(v => v % 1009), keys.length)",
            "if (keys.length > 0) console.log(keys[0], keys.at(-1), m[keys[keys.length / 2 | 0]])".replace("keys.length / 2 | 0", "Math.trunc(keys.length / 2)"))
        want = f"{len(have)} {sum(v % 1009 for v in have.values())} {len(have)}\n" + (f"{keys[0]} {keys[-1]} {have[keys[len(keys) // 2]]}\n" if have else "")
    elif kind == "words":
        n = min(n, 100_000)
        ws = [f"w{x % 977}" for x in xs[:n]]
        count = collections.Counter(ws)
        top = sorted(count, key=lambda w: (-count[w], w))[:3]
        fill[1] = f"for (let i = 0; i < {n}; i++) xs.push((i * {a} + {b}) % {m})"
        code = say(*fill, 'const text = xs.map(x => `w${x % 977}`).join(" \\n")', "let c: Record<string, int> = {}", "for (const l of text.lines()) for (const w of l.words()) c[w] = (c[w] ?? 0) + 1",
            'console.log(Object.keys(c).sortBy(w => -c[w]).slice(0, 3).map(w => `${w} ${c[w]}`).join(", "))')
        want = ", ".join(f"{w} {count[w]}" for w in top) + "\n"
    elif kind == "objects":
        k = rnd.randrange(2, 100)
        rows = sorted(({"g": x % k, "x": x, "i": i} for i, x in enumerate(xs)), key=lambda r: (r["g"], -r["x"]))
        at = rnd.randrange(n)
        code = "type Row = { g: int, x: int, i: int, on: boolean }\n" + say(*fill, "let rows: Row[] = []", "for (const x of xs) rows.push({ g: x % " + str(k) + ", x: x, i: rows.length, on: x % 2 == 0 })",
            "const s = rows.sort((a, b) => a.g - b.g || b.x - a.x)", f"console.log(s[{at}].g, s[{at}].x, s[{at}].i, rows.filter(r => r.on).length)")
        r = rows[at]
        want = f"{r['g']} {r['x']} {r['i']} {sum(x % 2 == 0 for x in xs)}\n"
    else:
        n = min(n, 200_000)
        w = rnd.randrange(1, 40)
        rows = [xs[i:i + w] for i in range(0, n, w)]
        rows = [r[:] for r in rows if len(r) == w] or [[1] * w]
        rows_n, i, j = len(rows), rnd.randrange(len(rows)), rnd.randrange(w)
        first = "xs" if n >= w else f"[{', '.join(['1'] * w)}]"
        code = say(*fill, f"const from = {first}", "let g: int[][] = []", f"for (let i = 0; i < {rows_n}; i++) g.push(from.slice(i * {w}, i * {w} + {w}))",
            "const old = g", f"g[{i}][{j}] = -5", "for (const r of g) r.push(r[0])", f"console.log(g.sum(r => r.sum(x => x)), old.sum(r => r.sum(x => x)), old[{i}][{j}], g[{i}].length, old[{i}].length)")
        was = sum(map(sum, rows))
        new = [r[:] for r in rows]
        new[i][j] = -5
        want = f"{sum(sum(r) + r[0] for r in new)} {was} {rows[i][j]} {w + 1} {w}\n"
    return f"large {kind}", code, want, False


def large_source():
    """A program that is long, not deep: many functions, fields, cases, items, statements, texts or parameters."""
    n = rnd.choice([10, 100, 255, 256, 257, 1000, rnd.randrange(1, 3000)])
    xs = [rnd.randrange(-1000, 1000) for _ in range(n)]
    i = rnd.randrange(n)
    kind = rnd.choice(["functions", "fields", "nested fields", "tables", "cases", "items", "statements", "texts", "parameters", "names", "arms"])
    if kind == "functions":
        code = "".join(f"function f{k}(x: int): int {{ return {f'f{k - 1}(x)' if k else 'x'} + {x} }}\n" for k, x in enumerate(xs)) + say(f"console.log(f{n - 1}(5))")
        want = 5 + sum(xs)
    elif kind == "tables":
        code = "".join(f"const V{k} = V{k + 1} + ({x})\n" for k, x in enumerate(xs))
        code += f"const V{n} = 0\nconst TABLE = [V0, V{i}]\n" + say("console.log(TABLE[0], TABLE[1])")
        want = f"{sum(xs)} {sum(xs[i:])}"
    elif kind == "fields":
        code = f"type T = {{ {', '.join(f'a{k}: int' for k in range(n))} }}\n" + say(f"let t: T = {{ {', '.join(f'a{k}: {x}' for k, x in enumerate(xs))} }}", "const old = t", f"t.a{i} += 3", "let all = [t, old, t]", f"all[1].a{i}--",
            f"console.log(t.a{i}, old.a{i}, all[1].a{i}, t == old, all[0] == all[2], {'+'.join(f'(t.a{k})' for k in range(min(n, 50)))})")
        want = f"{xs[i] + 3} {xs[i]} {xs[i] - 1} false true {sum(xs[:50]) + 3 * (i < 50)}"
    elif kind == "nested fields":
        # A few short declarations can double the width at each step.
        depth = rnd.choice([5, 6, 7, 8, 9, 16, 17])
        types = "type T0 = { value: int }\n" + "".join(f"type T{k} = {{ left: T{k-1}, right: T{k-1} }}\n" for k in range(1, depth + 1))
        if depth >= 16:
            return "too many nested fields", types, (17, "this struct needs more than 65535 values"), False
        path = "".join(rnd.choice([".left", ".right"]) for _ in range(depth)) + ".value"
        make = [f"let t0: T0 = {{ value: {xs[i]} }}"]
        make += [f"let t{k}: T{k} = {{ left: t{k-1}, right: t{k-1} }}" for k in range(1, depth + 1)]
        code = types + f"function edit(ref t: T{depth}) {{ t{path}++ }}\n" + say(*make, f"const old = t{depth}", f"edit(t{depth})",
            f"console.log(t{depth}{path}, old{path}, old == t{depth})")
        want = f"{xs[i] + 1} {xs[i]} false"
    elif kind == "cases":
        code = f"enum C {{ {', '.join(f'C{k}(int)' if k % 3 == 0 else f'C{k}' for k in range(n))} }}\nfunction f(c: C): int {{ return match (c) {{\n" + "".join(f"C{k}(v) => v + {x}\n" if k % 3 == 0 else f"C{k} => {x}\n" for k, x in enumerate(xs)) + "} }\n"
        code += say(f"console.log(f(C.C{i}{'(1)' if i % 3 == 0 else ''}), f(C.C0(9)))")
        want = f"{xs[i] + (i % 3 == 0)} {xs[0] + 9}"
    elif kind == "items":
        n *= rnd.choice([1, 10])
        xs = [rnd.randrange(-1000, 1000) for _ in range(n)]
        code = say(f"const l = [{', '.join(map(str, xs))}]", f"console.log(l.length, l[{i}], l.sum(x => x))")
        want = f"{n} {xs[i]} {sum(xs)}"
    elif kind == "statements":
        code = say("let a = 1", "let b = 2", *(rnd.choice([f"a = (a * 3 + {x}) % 10007", f"b = (b + a * {x}) % 10007", f"if (a > b) a -= {x}"]) for x in xs), "console.log(a, b)")
        env = {"a": 1, "b": 2}
        for line in code.split("\n")[3:-3]:
            # `%` has the sign of the left side here, unlike in Python.
            if line.startswith("if"):
                env["a"] -= int(line.split("-= ")[1]) if env["a"] > env["b"] else 0
            else:
                v = eval(re.sub(r" % 10007$", "", line.split(" = ")[1]), {}, env)
                env[line[0]] = v % 10007 if v >= 0 else -(-v % 10007)
        want = f"{env['a']} {env['b']}"
    elif kind == "texts":
        ts = [f"t{k}é{x}" for k, x in enumerate(xs)]
        code = say(f"const l = [{', '.join(chr(34) + t + chr(34) for t in ts)}]", f'console.log(l[{i}], l.join("").length)')
        want = f"{ts[i]} {sum(len(t.encode()) for t in ts)}"
    elif kind == "parameters":
        n = min(n, 257)
        xs, i = xs[:n], i % n
        code = f"function f({', '.join(f'p{k}: int' for k in range(n))}): int {{ return p{i} * 2 + p{n - 1} }}\n" + say(f"console.log(f({', '.join(map(str, xs))}))")
        want = xs[i] * 2 + xs[-1]
    elif kind == "names":
        code = say(*(f"const v{k} = {f'v{k - 1} + ' if k else ''}{x}" for k, x in enumerate(xs)), f"console.log(v{i}, v{n - 1}, {' + '.join(f'v{k}' for k in range(0, n, max(1, n // 40)))})")
        sums = [sum(xs[: k + 1]) for k in range(n)]
        want = f"{sums[i]} {sums[-1]} {sum(sums[::max(1, n // 40)])}"
    else:
        code = "function f(x: int): int { return match (x) {\n" + "".join(f"{k * 7} => {x}\n" for k, x in enumerate(xs)) + "_ => 5000\n} }\n" + say(f"console.log(f({i * 7}), f({i * 7 + 1}))")
        want = f"{xs[i]} 5000"
    return f"large source: {kind}", code, f"{want}\n", False


# ---- Long ----

def arrays():
    """Update both kinds of fixed array, checking every slot and a saved copy against Python."""
    n = rnd.choice([2, 3, 7, 15, 33, 65])
    old = [rnd.randrange(1000) for _ in range(n)]
    rows = old[:]
    turns = [0, 0]
    lines = [f"let a: int[{n}] = [{', '.join(map(str, rows))}]", "const old = a", "let b: int[Side] = fill(0)", "let i = 0"]
    for _ in range(12):
        i, k, by = rnd.randrange(n), rnd.randrange(2), rnd.randrange(1, 10)
        lines += [f"i = {i}", f"a[i] += {by}", f"b[Side.{'Left' if k == 0 else 'Right'}] += a[i]"]
        rows[i] += by
        turns[k] += rows[i]
    lines += ["console.log(a, b, old, a.sum())"]
    want = f"{rows} {turns} {old} {sum(rows)}\n"
    return "arrays", say(*lines, before="enum Side { Left, Right }\n"), want, False


def long_run():
    """A state with lists inside of lists that a rule changes for many steps, with older states kept, against the same in Python."""
    units, steps, keep = rnd.choice([3, 20, 200]), rnd.choice([1000, 20_000]), rnd.choice([0, 1, 5])
    a, b = rnd.randrange(1, 10**6) * 4 + 1, rnd.randrange(10**6) | 1
    code = f"""type Note = {{ by: int, size: int }}
type Unit = {{ hp: int, notes: Note[], tags: Record<int, int>, name: string }}
type World = {{ units: Unit[], seed: int, log: int[] }}
function next(ref w: World, n: int): int {{ w.seed = (w.seed * {a} + {b}) & 0x7fffffff; return (w.seed >> 8) % n }}
function step(ref w: World) {{
  const u = next(w, {units})
  const k = next(w, 7)
  if (k == 0) w.units[u].notes.push({{ by: next(w, {units}), size: next(w, 50) }})
  if (k == 1) {{ for (const n of w.units[u].notes) n.size -= 3; w.units[u].notes = w.units[u].notes.filter(n => n.size > 0) }}
  if (k == 2) w.units[u].tags[next(w, 20)] = next(w, 100)
  if (k == 3) {{ const t = next(w, 20); if (t in w.units[u].tags) delete w.units[u].tags[t] }}
  if (k == 4) {{ const v = next(w, {units}); w.units[v] = w.units[u]; w.units[v].hp++ }}
  if (k == 5) {{ w.units[u].name += "x"; if (w.units[u].name.length > 9) w.units[u].name = "" }}
  if (k == 6) {{ w.log.push(w.units[u].notes.sum(n => n.size) + w.units[u].hp); if (w.log.length > 30) w.log.shift() }}
}}
function look(w: World): int {{
  let h = 7
  for (const u of w.units) {{
    h = (h * 31 + u.hp + u.name.length) & 0xffffff
    for (const n of u.notes) h = (h * 31 + n.by * 60 + n.size) & 0xffffff
    for (const t of Object.keys(u.tags)) h = (h * 31 + t * 100 + u.tags[t]) & 0xffffff
  }}
  for (const l of w.log) h = (h * 31 + l) & 0xffffff
  return h
}}
""" + say(f"let w: World = {{ units: [], seed: {seed}, log: [] }}", f"for (let i = 0; i < {units}; i++) w.units.push({{ hp: i, notes: [], tags: {{}}, name: \"\" }})",
        "let old: World[] = []", f"for (let i = 1; i <= {steps}; i++) {{", f"  old.push(w)", f"  if (old.length > {keep}) old.shift()", "  step(w)",
        f"  if (i % {steps // 5} == 0) console.log(i, look(w), old.map(o => String(look(o))).join(\" \"))", "}")
    s = seed
    world, log, old, out = [{"hp": i, "notes": [], "tags": {}, "name": 0} for i in range(units)], [], [], []

    def nxt(n):
        nonlocal s
        s = (s * a + b) & 0x7fffffff
        return (s >> 8) % n

    def look():
        h = 7
        mix = lambda h, x: (h * 31 + x) & 0xffffff
        for u in world:
            h = mix(h, u["hp"] + u["name"])
            for by, size in u["notes"]:
                h = mix(h, by * 60 + size)
            for t in sorted(u["tags"]):
                h = mix(h, t * 100 + u["tags"][t])
        for l in log:
            h = mix(h, l)
        return h

    for i in range(1, steps + 1):
        # The looks at older states only matter near a line that is printed.
        if keep and -i % (steps // 5) < keep:
            old = (old + [look()])[-keep:]
        u, k = nxt(units), nxt(7)
        me = world[u]
        if k == 0:
            by = nxt(units)
            me["notes"].append((by, nxt(50)))
        elif k == 1:
            me["notes"] = [(by, size - 3) for by, size in me["notes"] if size > 3]
        elif k == 2:
            t = nxt(20)
            me["tags"][t] = nxt(100)
        elif k == 3:
            me["tags"].pop(nxt(20), None)
        elif k == 4:
            v = nxt(units)
            world[v] = {**me, "notes": me["notes"][:], "tags": dict(me["tags"]), "hp": me["hp"] + 1}
        elif k == 5:
            me["name"] = me["name"] + 1 if me["name"] < 9 else 0
        else:
            log.append(sum(size for _, size in me["notes"]) + me["hp"])
            del log[:-30]
        if i % (steps // 5) == 0:
            out.append(f"{i} {look()} {' '.join(map(str, old))}")
    return "long state", code, "\n".join(out) + "\n", False


# ---- Wrong ----

GOOD = """type Item = { name: string, price: int, tags: string[] }
enum Shape { Dot, Circle(int), Box(w: int, h: int) }
function area(s: Shape): int {
  return match (s) {
    Dot => 0
    Circle(r) => r * r * 3
    Box(w, h) => w * h
  }
}
function total(items: Item[]): int {
  let sum = 0
  for (const i of items) {
    sum += i.price
  }
  return sum
}
function rename(ref i: Item, to: string) { i.name = to }
function main() uses Console {
  let items: Item[] = []
  for (let i = 0; i < 5; i++) {
    items.push({ name: `n${i}`, price: i * 2, tags: ["a", "b"] })
  }
  rename(items[0], "first")
  let m: Record<string, int> = { a: 1 }
  const k = items.length
  console.log(total(items), area(Shape.Box(2, k)), items[0].name, m["a"])
}
"""
# What replaces what, how many lines further down that shows, and what the compiler or the program says there.
MISTAKES = [
    ("function total(", "const XS: int[2] = [1]\nfunction total(", 0, "int[2] needs 2 items"),
    ("function total(", "const XS: int[2] = [1, 2]\nconst X = XS[2]\nfunction total(", 1, "index 2 is outside int[2]"),
    ("function total(", "const A = B + 1\nconst B = A\nfunction total(", 0, "the value of `A` depends on itself"),
    ("function total(", "const RATE = [3][1]\nfunction total(", 0, "while computing `RATE`"),
    ("function total(", "const TABLE = [1]\nfunction edit() { TABLE[0]++ }\nfunction total(", 1, "`TABLE` is a constant"),
    ("price: int,", "price: itn,", 0, "there is no type `itn`"),
    ("sum += i.price", "sum += i.prise", 0, "Item has no field `prise`"),
    ("sum += i.price", "sum += i.name", 0, "this value should be int, but it is string"),
    ("sum += i.price", "summ += i.price", 0, "there is no variable `summ`"),
    ("return sum", "return items", 0, "the returned value should be int, but it is Item[]"),
    ("return sum", 'return "sum"', 0, "the returned value should be int, but it is string"),
    ('rename(items[0], "first")', "rename(items[0])", 0, "`rename` takes 2 arguments, not 1"),
    ('rename(items[0], "first")', "rename(items[0], 1)", 0, "this argument should be string, but it is int"),
    ('rename(items[0], "first")', 'renamed(items[0], "first")', 0, "there is no function `renamed`"),
    ("Shape.Box(2, k)", "Shape.Box(2)", 0, "`Shape.Box` holds 2 values, not 1"),
    ("Shape.Box(2, k)", "Shape.Bax(2, k)", 0, "`Shape` has no case `Bax`"),
    ("const k = items.length", "const k = items.size", 0, "Item[] has no field `size`"),
    ("const k = items.length", "const k = items.length; k++", 0, "`k` can't change, and neither can anything in it"),
    ("const k = items.length", "const k: string = items.length", 0, "this value should be string, but it is int"),
    ("let sum = 0", "let sum = null", 0, "there is no `null`"),
    ("    Dot => 0\n", '    Dot => "a"\n', 1, "this arm should be string, but it is int"),
    ("Circle(r) => r", "Circle(r, q) => r", 0, "`Circle` holds 1 value, not 2"),
    ("i.name = to", "i.name = 5", 0, "this value should be string, but it is int"),
    ("(ref i: Item", "(i: Item", 0, "`rename` changes its own copy of `i`"),
    ("let items: Item[] = []", "let items: Item[] = [1]", 0, "this item should be Item, but it is int"),
    ("i < 5;", "i;", 0, "the condition should be boolean, but it is int"),
    ("i < 5;", "i < 5 &&;", 0, "expected a name, found `;`"),
    ("uses Console", "", 8, "`console.log` uses Console"),
    ("const k = items.length", "const k = items.length +", 1, "there is no variable `k`"),
    ("const k = items.length", "const k = items[5].price", 0, "there is no item 5 in a list or string of 5"),
    ("const k = items.length", "const k = items[-1].price", 0, "there is no item -1 in a list or string of 5"),
    ("const k = items.length", "const k = Math.trunc(1 / (items.length - 5))", 0, "integer overflow, or division by zero"),
    ("const k = items.length", "const k = items.length % 0", 0, "integer overflow, or division by zero"),
    ("const k = items.length", "const k = 9223372036854775807 + items.length", 0, "integer overflow, or division by zero"),
    ("const k = items.length", 'const k = m["b"]', 0, "there is no such key in the map"),
    ("const k = items.length", 'const k = parseInt("x" + items.length)', 0, "this string isn't a whole number"),
    ("const k = items.length", "expect(items.length == 4); const k = 5", 0, "this expectation is false"),
    ("const k = items.length", 'const k = "a', 0, "this text has no closing quote"),
    ("const k = items.length", "const k = `a${items.length`", 0, "this text has no closing backtick"),
    ("const k = items.length", "const k = (items.length", 1, "expected `)`, found `console`"),
    ("const k = items.length", "/* const k = items.length", 0, "this comment has no closing `*/`"),
]


def wrong():
    """A good program with one mistake. The error has to be on its line, however much stands in front of it, and say what it is about."""
    old, new, further, about = rnd.choice(MISTAKES)
    assert GOOD.count(old) == 1, old
    lines = []
    for _ in range(rnd.choice([0, 1, 20, 1000])):
        k = len(lines)
        lines += rnd.choice([[""], [f"// line {k} ` \" {{"], ["/* a", "b */"], [f"function g{k}(x: int): int {{ return x + {k} }}"], [f"type T{k} = {{", "  a: int", "}"], [f'const S{k} = "}}é\\n`"']])
    before = "".join(l + "\n" for l in lines)
    at = (before + GOOD.split(old)[0]).count("\n") + 1 + further
    code = before + GOOD.replace(old, new)
    return "wrong", code, (at, about), False


KINDS = {"arrays": [arrays], "deep": [deep_source, deep_source, deep_values], "large": [large_values, large_source], "long": [long_run], "wrong": [wrong, wrong, wrong]}


def run(*cmd):
    try:
        r = subprocess.run([str(c) for c in cmd], capture_output=True, text=True, timeout=120, encoding="utf-8", errors="replace")
    except subprocess.TimeoutExpired:
        return None, "", "took more than two minutes"
    return r.returncode, r.stdout, r.stderr


REFUSED = "refused"


def judge(path, want, may_refuse, result):
    """Why this result is wrong, or nothing."""
    code, out, err = result
    if code not in (0, 1, 2) or "panicked" in err:
        return f"exit code {code}"
    if isinstance(want, Stops):
        return None if (code, out) == (1, want.out) and want.why in err else f"it doesn't stop with `{want.why}`"
    if isinstance(want, tuple):
        line, about = want
        said = re.search(rf"^{re.escape(str(path))}:(\d+): (.*)", out + err, re.M)
        if code == 0 or not said:
            return "it doesn't say what is wrong"
        if int(said[1]) != line:
            return f"it says line {said[1]}, not {line}"
        return None if said[2].startswith(about) else f"it doesn't say `{about}`"
    if code and may_refuse and re.search(rf"^{re.escape(str(path))}:\d+: .*({TOO_DEEP})", out + err, re.M):
        return REFUSED
    return None if code == 0 and out == want else "it says something else"


def main():
    makers = [m for k, all in KINDS.items() if only in ("", k) for m in all]
    if not makers:
        sys.exit(f"there is no kind {only}")
    enough, count, slowest = Enough(seconds, programs=20, right=15), 0, (0, "")
    with tempfile.TemporaryDirectory() as d:
        path, built = pathlib.Path(d) / f"main.{name}", pathlib.Path(d) / "built"
        while enough.more(programs=count, right=made["right"]):
            kind, code, want, may_refuse = makers[count % len(makers)]()
            path.write_text(code, encoding="utf-8")
            count += 1
            made[kind] += 1
            begin = time.time()
            ways = [("run", run(compiler, "run", path))]
            slowest = max(slowest, (time.time() - begin, kind))
            if count % 5 == 0:
                made["built"] += 1
                result = run(compiler, "build", path, "-o", built)
                ways.append(("build", result if result[0] else run(built)))
            answers = [judge(path, want, may_refuse, result) for _, result in ways]
            refused = answers[0] == REFUSED
            made["refused as too deep" if refused else "right"] += 1
            for (how, result), why in zip(ways, answers):
                if why and not refused or (why == REFUSED) != refused:
                    keep = pathlib.Path(tempfile.gettempdir()) / f"stress_{seed}_{count}.{name}"
                    keep.write_text(code, encoding="utf-8")
                    sys.exit(f"{keep}, {kind}, with {how}: {why}\ngot  {(result[1] + result[2])[-600:]!r}\nwant {str(want)[:600]!r}")
    print(f"seed {seed}: {made['right']} programs at the edge gave the right answer, and {made['refused as too deep']} were refused as too deep {enough}. The slowest took {slowest[0]:.1f} s, {slowest[1]}")
    print("  " + ", ".join(f"{v} {k}" for k, v in made.most_common()))


main()
