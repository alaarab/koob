"""Runs random changes on maps of lists, structs and maps, and compares them with Python.

usage: fuzz_maps.py COMPILER SEED SECONDS"""
import copy, pathlib, random, subprocess, sys, tempfile, time
from enough import Enough

compiler, seed, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
rng = random.Random(seed)
SETUP = """
type Box = { name: string, items: int[], sub: Record<int, string> }
type All = { a: Record<string, Box>, b: Record<int, int>, c: Record<int, Record<string, int>> }
function newBox(name: string): Box { return { name, items: [], sub: {} } }
function same(x: All): All { x.b[1000] = 1; delete x.b[1000]; return x }
function showBox(b: Box): string {
  let s = b.name + "("
  for (const i of b.items) { s += String(i) + "," }
  for (const k of Object.keys(b.sub)) { s += String(k) + "=" + b.sub[k] + "," }
  return s + ")"
}
function show(x: All): string {
  let s = ""
  for (const k of Object.keys(x.a)) { s += k + ":" + showBox(x.a[k]) + " " }
  s += "| "
  for (let i = 0; i < x.b.length; i++) { s += String(Object.keys(x.b)[i]) + ":" + (Object.values(x.b)[i]) + " " }
  s += "| "
  for (const k of Object.keys(x.c)) { s += String(k) + ":{"; for (const j of Object.keys(x.c[k])) { s += j + "=" + x.c[k][j] + "," } s += "} " }
  return s
}
"""


def show(x):
    a = "".join(f"{k}:{show_box(v)} " for k, v in sorted(x["a"].items()))
    b = "".join(f"{k}:{v} " for k, v in sorted(x["b"].items()))
    c = "".join(f"{k}:{{" + "".join(f"{j}={v}," for j, v in sorted(m.items())) + "} " for k, m in sorted(x["c"].items()))
    return a + "| " + b + "| " + c


def show_box(b):
    return b[0] + "(" + "".join(f"{i}," for i in b[1]) + "".join(f"{k}={v}," for k, v in sorted(b[2].items())) + ")"


def key(k):
    """A key as a literal, or as a text that is made while the program runs."""
    return f'"{k}"' if len(k) < 2 or rng.random() < 0.5 else f'("{k[0]}" + "{k[1:]}")'


def program():
    code, want = [], []
    states = {"x": {"a": {}, "b": {}, "c": {}}, "y": {"a": {}, "b": {}, "c": {}}}
    for _ in range(rng.randrange(20, 150)):
        v = rng.choice("xy")
        s = states[v]
        k, k2 = "".join(rng.choice("abé") for _ in range(rng.randrange(3))), rng.randrange(-3, 4)
        n = rng.randrange(100)
        a, b, c = s["a"], s["b"], s["c"]
        r = rng.randrange(17)
        if r == 0:
            code.append(f"{v}.a[{key(k)}] = newBox({key(k)});"); a[k] = [k, [], {}]
        elif r == 1:
            code.append(f"{v}.b[{k2}] = ({v}.b[{k2}] ?? 5) + {n};"); b[k2] = b.get(k2, 5) + n
        elif r == 2:
            code.append(f"if (!({k2} in {v}.c)) {v}.c[{k2}] = {{}}; {v}.c[{k2}][{key(k)}] = {n};"); c.setdefault(k2, {})[k] = n
        elif r == 3:
            code.append(f"delete {v}.a[{key(k)}];"); a.pop(k, None)
        elif r == 4:
            code.append(f"delete {v}.b[{k2}];"); b.pop(k2, None)
        elif r == 5 and k in a:
            code.append(f"{v}.a[{key(k)}].items.push({n});"); a[k][1].append(n)
        elif r == 6 and k in a:
            code.append(f"{v}.a[{key(k)}].sub[{k2}] = {v}.a[{key(k)}].name + \"{n}\";"); a[k][2][k2] = a[k][0] + str(n)
        elif r == 7 and k in a:
            code.append(f"{v}.a[{key(k)}].name += \"!\";"); a[k][0] += "!"
        elif r == 8 and k2 in c:
            code.append(f"delete {v}.c[{k2}][{key(k)}];"); c[k2].pop(k, None)
        elif r == 9:
            w = "y" if v == "x" else "x"
            code.append(f"{w} = {v};"); states[w] = copy.deepcopy(s)
        elif r == 10 and a:
            j = rng.choice(sorted(a))
            code.append(f"{v}.a[{key(k)}] = {v}.a[{key(j)}];"); a[k] = copy.deepcopy(a[j])
        elif r == 11 and c:
            j = rng.choice(sorted(c))
            code.append(f"{v}.c[{k2}] = {v}.c[{j}];"); c[k2] = copy.deepcopy(c[j])
        elif r == 12:
            code.append(f"{v} = same({v});")
        elif r == 13:
            w = "y" if v == "x" else "x"
            code.append(f"console.log({v} == {w});"); want.append(str(states["x"] == states["y"]).lower())
            code.append(f"console.log(({v}.b == {w}.b) == (hash({v}.b) == hash({w}.b)));"); want.append("true")
        elif r == 14:
            code.append(f"console.log(showBox({v}.a[{key(k)}] ?? newBox(\"none\")));"); want.append(show_box(a.get(k, ["none", [], {}])))
        elif r == 15 and a:
            code.append(f"for (const k of Object.keys({v}.a)) {{ {v}.a[k].items.push({n}); if (k.length > 1) delete {v}.a[k] }}")
            for j in sorted(a):
                a[j][1].append(n)
                if len(j.encode()) > 1: del a[j]
        elif r == 16:
            code.append(f"console.log(show({v}));"); want.append(show(s))
    code += ["console.log(show(x));", "console.log(show(y));"]
    want += [show(states["x"]), show(states["y"])]
    empty = "{ a: {}, b: {}, c: {} }"
    return SETUP + f"function main() uses Console {{\nlet x: All = {empty}\nlet y: All = {empty}\n" + "\n".join(code) + "\n}\n", "\n".join(want) + "\n"


def run(*cmd):
    r = subprocess.run([str(c) for c in cmd], capture_output=True, text=True)
    return r.stdout + (f"exit {r.returncode}: {r.stderr}" if r.returncode else "")


def id_maps():
    """Consecutive IDs, then gaps, then the same consecutive IDs again."""
    low, high = -(1 << 63), (1 << 63) - 1
    picks = random.Random(seed)
    calls, want = [], []
    for n in (1, 2, 31, 32, 33, 4096, 4097, 8192):
        for base in (low, -n // 2, high - n + 1, picks.randint(low, high - n + 1)):
            keys = [base, base + n - 1, low, high, 0, *[base + picks.randrange(n) for _ in range(12)]]
            picks.shuffle(keys)
            calls.append(f"play({base}, {n}, {keys})")
            initial = {base + i: i for i in range(n)}
            ids = initial.copy()
            for key in keys * 2:
                want.append(f"{ids.get(key, -1)} {initial.get(key, -1)}")
                if key in ids:
                    del ids[key]
                else:
                    ids[key] = n
            want.append("true" if sorted(ids) == sorted(initial) else "false")
    return """function play(base: int, n: int, keys: int[]) uses Console {
  let ids: Record<int, int> = {}
  for (let i = 0; i < n; i++) ids[base + i] = i
  const initial = ids
  for (let pass = 0; pass < 2; pass++) for (const key of keys) {
    console.log(ids[key] ?? -1, initial[key] ?? -1)
    if (key in ids) { delete ids[key] } else ids[key] = n
  }
  console.log(Object.keys(ids) == Object.keys(initial))
}
function main() uses Console {
""" + "\n".join(calls) + "\n}\n", "\n".join(want) + "\n"


count = 0
with tempfile.TemporaryDirectory() as d:
    source, exe = pathlib.Path(d, "p." + pathlib.Path(compiler).name), pathlib.Path(d, "p.out")
    code, want = id_maps()
    source.write_text(code)
    for how, text in [("run", run(compiler, "run", source)), ("build", run(compiler, "build", source, "-o", exe) or run(exe))]:
        if text != want:
            a, b = text.splitlines(), want.splitlines()
            i = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
            sys.exit(f"seed {seed}, {how} integer ID maps line {i + 1}: got {a[i:i+1]}, expected {b[i:i+1]}")
    enough = Enough(seconds, programs=20, built=1)
    while enough.more(programs=count, built=(count + 19) // 20):
        code, want = program()
        source.write_text(code)
        got = {"run": run(compiler, "run", source)}
        if count % 20 == 0:
            got["build"] = run(compiler, "build", source, "-o", exe) or run(exe)
        for how, text in got.items():
            if text != want:
                keep = pathlib.Path(tempfile.mkdtemp(prefix="lang-fuzz-"))
                (keep / source.name).write_text(code)
                (keep / "got.txt").write_text(text)
                (keep / "want.txt").write_text(want)
                sys.exit(f"seed {seed}, program {count}: `{how}` is wrong. Kept in {keep}")
        count += 1
print(f"seed {seed}: {count} programs, all as expected {enough}")
