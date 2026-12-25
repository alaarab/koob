"""Runs random loops with their rounds shared between cores, and compares them with one core.

usage: fuzz_cores.py COMPILER SEED SECONDS [gpu]

With `gpu`, the loops go to the graphics card instead. That needs a compiler with the feature `gpu`."""
import os, pathlib, random, subprocess, sys, tempfile, time

compiler, seed, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
rnd = random.Random(seed)
HEAD = """
type P = { x: number, y: number, n: int, on: boolean }
function mix(a: int, b: int): int { return (a * 31 + b * 17) % 1009 }
function far(x: number, y: number): number { return x * x + y > 50 ? x - y : x + Math.sin(y) }
function deep(a: int, n: int): int { return n <= 0 ? a : deep(mix(a, n), n - 1) }
function total(v: int[]): int { let t = 0; for (const x of v) t += x; return t }
function show(v: int[]): string { let s = ""; for (const x of v) s += `${x} `; return s }
function pick(v: int[][], i: int): int { return v[i % v.length][0] }
function pull(p: P, all: P[]): P { let x = 0.0; for (const q of all) x += (q.x - p.x) * 0.01; return { ...p, x: p.x + x, n: (p.n + all.length) % 1000 } }
function mass(v: int[], k: int): int { return v.reduce((s, x) => (s * 3 + x * k) % 1009, k) + v.sum() % 100 }
function rows(v: int[][], k: int): int { let t = 0; for (const row of v) { for (const x of row) { if (x % 7 == k) break; t += x } }; return t % 1000 }
function first(v: int[], k: int): int { for (const x of v) { if (x % 11 == k % 11) return x }; return v.some(x => x > k) ? 1 : v.findIndex(x => x == k) }
"""


gpu = sys.argv[4:] == ["gpu"]
if gpu:
    HEAD = "const FLOAT_BITS = 32\n" + HEAD.replace("Math.sin(y)", "Math.sqrt(y * y)")


def number(ints, floats, depth=2):
    r = rnd.random()
    if depth == 0 or r < 0.3:
        return rnd.choice(floats + ["0.5", "3.0"])
    a, b = number(ints, floats, depth - 1), number(ints, floats, depth - 1)
    return rnd.choice([f"({a} + {b})", f"({a} * 0.5 - {b})", f"far({a}, {b})", f"({a} < {b} ? {a} : {b})", f"({whole(ints, floats, 0)} / 7)"])


def whole(ints, floats, depth=2):
    if depth == 0 or rnd.random() < 0.3:
        return rnd.choice(ints + [str(rnd.randrange(20))])
    a, b = whole(ints, floats, depth - 1), whole(ints, floats, depth - 1)
    many = [f"({a} + {b})", f"(({a} - {b}) % 100)", f"mix({a}, {b})", f"({a} % 7 == 1 ? {a} : {b})", f"deep({a} % 50, 3)", f"({a} * {b} % 1000)"]
    if rnd.random() < 0.05:
        many = [f"({a} % {b})", f"xs[{a}]"]
    return rnd.choice(many)


def loop(out):
    kind = rnd.randrange(12)
    n = rnd.choice(["xs.length", "n", "n - 1", "ps.length", "60"])
    start = rnd.choice(["0", "0", "0", "1", "3"])
    ints, floats = ["i", "xs[i % xs.length]", "ps[i % ps.length].n", "k", "grid[i % 8][3]"], ["ps[i % ps.length].x", "1.5", "f"]
    skip = f"if ({whole(ints, floats, 1)} % 5 == 0) continue" if rnd.random() < 0.3 else ""
    if kind == 0:
        out.append(f"xs = xs.map(x => {whole(['x', 'k', 'n'], ['f'])} % 1000)")
    elif kind == 1:
        out.append(f"ps = ps.map(p => ({{ ...p, x: {number(['p.n', 'k'], ['p.x', 'p.y', 'f'])}, n: {whole(['p.n', 'k'], ['p.x'])} % 1000 }}))")
    elif kind == 2:
        ints = ["p.n", "k", "xs[p.n % 9 + 9]"]
        skip = f"if ({whole(ints, ['p.x'], 1)} % 5 == 0) continue" if rnd.random() < 0.3 else ""
        out.append(f"for (const p of ps) {{ {skip}\n p.x += {number(ints, ['p.y', 'f'])}\n p.n = {whole(ints, ['p.x'])} % 1000 }}")
    elif kind == 3:
        inner = rnd.choice(["", f"for (let j = 0; j < 5; j++) s += {whole(ints + ['j', 's % 100'], floats, 1)} % 1000"])
        out.append(f"for (let i = {start}; i < {n}; i++) {{ {skip}\n let s = {whole(ints, floats)}\n {inner}\n t += s\n u += {whole(ints, floats)} }}")
    elif kind == 4:
        # Neighbours make rounds depend on each other, unless they come from another list.
        a, b = rnd.choice([("xs", "xs"), ("ys", "xs"), ("ys", "xs"), ("xs", "ys")])
        out.append(f"for (let i = 1; i < {a}.length - 1; i++) {{ {skip}\n {a}[i] = ({b}[(i + {rnd.randrange(3)}) % {b}.length] + {whole(ints, floats)}) % 1000 }}")
    elif kind == 5:
        out.append(f"{{ let made: int[] = {rnd.choice(['[]', '[7, 8]', 'xs', 'ys'])}\n for (let i = {start}; i < {n}; i++) made.push({whole(ints, floats)} % 1000)\n {rnd.choice(['xs', 'ys'])} = made\n t += made.length }}")
    elif kind == 6:
        r = rnd.randrange(8)
        read = rnd.choice([f"grid[{r}][i]", f"grid[{rnd.randrange(8)}][i % 60]", f"pick(grid, i)", "xs[i]"])
        out.append(f"for (let i = 0; i < 60; i++) {{ {skip}\n grid[{r}][i] = ({read} + {whole(ints, floats)}) % 1000 }}")
    elif kind == 7:
        out.append(f"for (let i = 0; i < 8; i++) {{ let row: int[] = []\n for (let j = 0; j < 60; j++) row.push(({rnd.choice(['grid[i][j]', 'grid[j % 8][i]', 'j'])} + {whole(ints + ['j'], floats, 1)}) % 1000)\n grid[{rnd.choice(['i', '7 - i'])}] = row }}")
    elif kind == 9:
        # Each round reads a whole list, which can be the one that the new list replaces.
        out.append(rnd.choice([
            "ps = ps.map(p => pull(p, ps))",
            f"xs = xs.map(x => mass({rnd.choice(['xs', 'ys'])}, x % 50))",
            f"ys = xs.map(x => (first({rnd.choice(['xs', 'ys'])}, x) + {whole(['x', 'k'], ['f'], 1)}) % 1000)",
            "xs = ys.map(x => rows(grid, x % 7))",
            "grid = grid.map(row => row.map(x => (x + rows(grid, x % 7) + mass(row, 3)) % 1000))",
        ]))
    elif kind == 10:
        call = rnd.choice(["mass(xs, i)", "rows(grid, i % 7)", "first(ys, i)", "mass(grid[i % 8], i)", "total(xs) % 100"])
        out.append(f"for (let i = {start}; i < {n}; i++) {{ {skip}\n t += {call} }}")
    elif kind == 11:
        # A list that changes while a loop goes through it. The loop sees it as it was.
        out.append(rnd.choice([
            "for (const x of xs) { if (x % 9 == 1 && xs.length < 90) xs.push(x + 1); xs[0] = x }",
            "for (const row of grid) { for (const x of row) { grid[0][x % 60] = x + 1; grid[1] = row } }",
            "for (const x of ys) { ys = xs; t += x + ys.length }",
            "{ const old = xs\n xs = xs.map(x => { xs[1] = x; (x + xs[1] + old[0]) % 1000 }) }",
            "t += xs.sum(x => { xs[2] = x + 1; xs[2] })",
            "t += ys.reduce((s, x) => { ys[3] = s % 1000; s + x }, 1) % 1000",
            "xs = xs.filter(x => x % 13 != k % 13 || xs.length < 40)",
        ]))
    else:
        big = rnd.choice(["9_000_000_000_000_000_000", "4_611_686_018_427_387_000", "300_000_000_000_000_000"])
        out.append(f"for (let i = 0; i < 40; i++) {{ if (i % {rnd.randrange(2, 30)} == 1) t2 += {rnd.choice(['', '0 - '])}{big}; else t2 -= {rnd.choice([big, 'i'])} }}\n t2 = 0")


def run(*cmd, **env):
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=20, env={**os.environ, **env})
    except subprocess.TimeoutExpired:
        return "slow", ""
    return r.stdout + "".join(l for l in r.stderr.splitlines(True) if "f3" != l[:2] and "gpu:" != l[:4]) + str(r.returncode), r.stderr


end = time.time() + seconds
count = failed = shared = built = on_card = back = 0
with tempfile.TemporaryDirectory() as d:
    ext = pathlib.Path(compiler).name
    path = pathlib.Path(d) / f"p.{ext}"
    while time.time() < end:
        out = []
        for _ in range(rnd.randrange(1, 7)):
            loop(out)
        body = "\n".join(out)
        path.write_text(HEAD + f"""
function main() uses Console {{
  let xs: int[] = []
  let ys: int[] = []
  let ps: P[] = []
  let grid: int[][] = []
  const n = {rnd.choice([20, 60, 200])}
  const f = 0.25
  let k = {rnd.randrange(9)}
  let [t, u, t2] = [0, 0, 0]
  for (let i = 0; i < 64; i++) {{ xs.push(i * 7 % 64); ys.push(i); ps.push({{ x: i * 0.5, y: 2, n: i, on: i % 2 == 0 }}) }}
  for (let i = 0; i < 8; i++) {{ let row: int[] = []; for (let j = 0; j < 60; j++) row.push(i * j); grid.push(row) }}
  for (let round = 0; round < 3; round++) {{
    {body}
    k = k + 1
  }}
  console.log(show(xs), show(ys))
  console.log(show(ps.map(p => p.n)), ps.sum(p => p.x), t, u, t2)
  for (const row of grid) console.log(show(row))
}}
""")
        want = run(compiler, "run", path, SKIP_OPTIMIZER="1")[0]
        count += 1
        assert " error" not in want or f"{path}:" not in want.split(" error")[0][-400:], want
        failed += not want.endswith("0")
        got = {"shared": run(compiler, "run", path, SHARE_ALL="1", MAX_CORES="4")[0], "one core": run(compiler, "run", path)[0]}
        if gpu:
            text, log = run(compiler, "run", path, SHARE_ALL="1", KOOB_GPU="1", KOOB_GPU_TIMES="1")
            assert "there is no graphics card" not in log, log
            got = {"the card": text}
            on_card += log.count(" ms, busy")
            back += log.count("gpu: gave")
        shared += "Cores {" in run(compiler, "run", path, SHOW_CODE="1")[1]
        if not gpu and rnd.random() < 0.1:
            built += 1
            env = {"SHARE_ALL": "1", "MAX_CORES": "4"}
            log = run(compiler, "build", path, "-o", f"{d}/built", **env)[0][:-1]
            got["built"] = log + run(f"{d}/built", **env)[0]
        for how, text in got.items():
            # Only the message has to be the same, not how a program says that it failed.
            clean = lambda s: "\n".join(s[:-1].strip().splitlines()[:9])
            if clean(text) != clean(want):
                keep = pathlib.Path(tempfile.gettempdir()) / f"fuzz_cores_{seed}_{count}.{ext}"
                keep.write_text(path.read_text())
                sys.exit(f"{how} differs for {keep}\none core, no optimizer:\n{want[-500:]}\n{how}:\n{text[-500:]}")
print(f"seed {seed}: {count} programs did the same on several cores. {shared} shared loops, {failed} stopped with a failure, and {built} were also built with clang")
if gpu:
    print(f"{on_card} loops ran on the card, and {back} came back from it to be done by the processor")
assert shared > count / 3
