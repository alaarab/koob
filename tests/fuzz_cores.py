"""Runs random loops with their rounds shared between cores, and compares them with one core.

usage: fuzz_cores.py COMPILER SEED SECONDS"""
import os, pathlib, random, re, subprocess, sys, tempfile, time
from enough import Enough
from fuzz_output import same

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
enum Tile { Bare, Rock(int), Ore(int[], number), Heap(Tile[]) }
function look(t: Tile, i: int): int { return match (t) { Bare => i, Rock(n) => (n + i) % 1000, Ore(v, x) => v[i % v.length] + (x > 1 ? 1 : 0), Heap(all) => all.length + i % 7 } }
function first(v: int[], k: int): int { for (const x of v) { if (x % 11 == k % 11) return x }; return v.some(x => x > k) ? 1 : v.findIndex(x => x == k) }
"""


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
    kind = rnd.randrange(18)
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
            "xs = ys.map(x => look(tiles[x % 4], x))",
            "grid = grid.map(row => row.map(x => (x + rows(grid, x % 7) + mass(row, 3)) % 1000))",
        ]))
    elif kind == 10:
        call = rnd.choice(["mass(xs, i)", "rows(grid, i % 7)", "first(ys, i)", "mass(grid[i % 8], i)", "total(xs) % 100", "look(tiles[i % 4], i)", "look(tiles[k % 4], xs[i % 64])"])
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
    elif kind >= 16:
        # Each round makes a list and adds it to a list of lists. All of them can be made before the loop if they are equally long.
        wide = rnd.choice(["n", "7", "ys.length", "k", "k - 3", "k - 3", "0", "i", "i % 5", "rows.length"])
        value = whole(["i", "j", "k", "xs[(i + j) % xs.length]", "grid[j % 8][i % 60]"], ["f"])
        before = rnd.choice([""] * 6 + ["rows.push([i])", "if (i % 4 == 1) continue", "t += rows.length", "const two = i * 2"])
        inside = rnd.choice([""] * 8 + ["if (j % 3 == 1) continue", "if (j == 5) break", "row.push(j)", f"value += xs[i + j + {rnd.randrange(60)}]", "value += row.length", "value += rows.length", "value += rows[i % rows.length].length"])
        push = rnd.choice(["row.push(value % 1000)"] * 6 + ["if (j % 2 == 0) row.push(value % 1000)", "row.push(row.length + value % 9)"])
        after = rnd.choice([""] * 6 + ["row.push(i)", "if (row.length > 3) row[2] = i", "if (i % 3 == 0) continue", "last = row", "t += row.length"])
        later = rnd.choice([""] * 6 + ["rows.push(row)", "row[0] = 5", "t += row.length", "rows[0].push(1)"])
        start = rnd.choice(["[]", "[]", "[[1, 2]]", "grid"])
        out.append(f"{{ let last = xs\n let rows: int[][] = {start}\n const old = rows\n for (let i = {rnd.choice(['0', '0', '2'])}; i < {rnd.choice(['n', '9', 'k', '40'])}; i++) {{ {before}\n let row: int[] = {rnd.choice(['[]'] * 6 + ['[i]', 'xs'])}\n for (let j = {rnd.choice(['0', '0', '0', '1', 'i'])}; j < {wide}; j++) {{ let value = {value}\n {inside}\n {push} }}\n {after}\n rows.push(row)\n {later} }}\n"
                   f" for (const r of rows) t = (t * 3 + total(r) % 1000 + r.length) % 1000000\n t += old.length + last.length\n if (rows.length > 1 && rows[1].length > 0) {{ rows[1][0] += 1; rows[0].push(9); t += total(rows[1]) % 1000 + rows[0].length }} }}")
    elif kind >= 14:
        # A loop in a loop that fills one list. Every item has a known place only if all rows are as long and nothing else uses the list.
        wide = rnd.choice(["n", "7", "ys.length", "k", "k - 3", "k - 3", "i", "i % 5", "made.length % 9"])
        value = whole(["i", "j", "k", "xs[(i + j) % xs.length]", "grid[j % 8][i % 60]"], ["f"])
        before = rnd.choice([""] * 6 + ["made.push(i)", "if (i % 4 == 1) continue", "t += made.length"])
        inside = rnd.choice([""] * 8 + ["if (j % 3 == 1) continue", "if (j == 5) break", "made.push(j)", f"value += xs[i + j + {rnd.randrange(60)}]", "value += made.length", "k = k + 0"])
        after = rnd.choice([""] * 6 + ["t += i", "made.push(0 - i)", "xs[i % xs.length] = i"])
        push = rnd.choice(["made.push(value % 1000)"] * 6 + ["if (j % 2 == 0) made.push(value % 1000)", "made.push(made.length + value % 9)"])
        out.append(f"{{ let made: int[] = {rnd.choice(['[]', '[]', '[7, 8]', 'xs', 'ys'])}\n for (let i = {rnd.choice(['0', '0', '2'])}; i < {rnd.choice(['n', '9', 'k', '40'])}; i++) {{ {before}\n for (let j = {rnd.choice(['0', '0', '0', '1', 'i'])}; j < {wide}; j++) {{ let value = {value}\n {inside}\n {push} }}\n {after} }}\n t = (t + total(made) % 1000 + made.length) % 1000000\n {rnd.choice(['xs', 'ys'])} = [...made, 1, 2, 3, 4, 5, 6, 7, 8, 9].slice(0, 64) }}")
    elif kind >= 12:
        # The largest or smallest number so far, in each way to write it, also with a sum, two of them, or one that
        # something else reads or writes.
        start = rnd.choice(["0", "0 - 1000000", "t % 1000", "1000000"])
        value, least = whole(ints, floats), rnd.random() < .5
        name, sign, back = ("min", "<", ">") if least else ("max", ">", "<")
        same_ = rnd.choice(["", "="])
        ways = [f"if (v {sign}{same_} best) best = v", f"if (best {back}{same_} v) best = v", f"best = Math.{name}(best, v)", f"best = Math.{name}(v, best)",
                f"for (let j = 0; j < 3; j++) best = Math.{name}(best, (v + j * i) % 1000)", f"if (i % 3 == 1) best = Math.{name}(best, v)"]
        more = rnd.choice(["", "", "", "t += v % 1000", "other = Math.max(other, 0 - v)", "if (v < best) t += 1", "if (i == 7) best = 5", "if (v > best) { best = v\n at = i }",
                           f"best = Math.{'max' if least else 'min'}(best, {rnd.randrange(900)})"])
        fail = rnd.choice([""] * 8 + [f"v += xs[i + {rnd.randrange(40)}]"])
        out.append(f"{{ let best = {start}\n let other = 3\n let at = 0\n for (let i = {rnd.choice(['0', '1', 'n'])}; i < {n}; i++) {{ {skip}\n let v = {value}\n {fail}\n {rnd.choice(ways)}\n {more} }}\n t += best % 100000 + other % 1000 + at }}")
    else:
        big = rnd.choice(["9_000_000_000_000_000_000", "4_611_686_018_427_387_000", "300_000_000_000_000_000"])
        out.append(f"for (let i = 0; i < 40; i++) {{ if (i % {rnd.randrange(2, 30)} == 1) t2 += {rnd.choice(['', '0 - '])}{big}; else t2 -= {rnd.choice([big, 'i'])} }}\n t2 = 0")


def run(*cmd, **env):
    return subprocess.run(cmd, capture_output=True, text=True, timeout=20, env={**os.environ, **env})


enough = Enough(seconds, programs=20, built=2)
count = failed = shared = built = 0
with tempfile.TemporaryDirectory() as d:
    ext = pathlib.Path(compiler).name
    path = pathlib.Path(d) / f"p.{ext}"
    # A private sum starts at zero and can get as far as the bad index.
    # The original sum overflows first, even in a timing sample or on one core.
    path.write_text("""function firstFailure(xs: int[]): int {
  let sum = 9223372036854775807
  for (let i = 0; i < 10000; i++) sum += xs[i]
  return sum
}
function main() uses Console { console.log(firstFailure([1])) }
""")
    for cores in ["1", "2"]:
        got = run(compiler, "run", path, MAX_CORES=cores)
        assert ":3: integer overflow" in got.stdout + got.stderr, got

    # The last worker claim goes past the end, which can be the largest int.
    path.write_text("""function odds(lo: int, hi: int): int {
  let sum = 0
  for (let i = lo; i < hi; i++) sum += (i & 1)
  return sum
}
function main() uses Console {
  const high = 9223372036854775807
  const low = -9223372036854775807 - 1
  console.log(odds(high - 40, high), odds(high, low))
}
""")
    got = subprocess.run([compiler, "run", path], capture_output=True, text=True, timeout=20,
                         env={**os.environ, "MAX_CORES": "2", "SHARE_ALL": "1", "SHOW_CODE": "1"})
    assert got.returncode == 0 and got.stdout.strip() == "20 0" and "Cores {" in got.stderr, got

    # A `match` on a parameter counts nothing, so a loop that calls one can be shared.
    path.write_text(HEAD + """function main() uses Console {
  const tiles = [Tile.Rock(5), Tile.Ore([4, 8, 15], 1.5)]
  let sum = 0
  for (let i = 0; i < 100; i++) sum += look(tiles[i % 2], i)
  console.log(sum)
}
""")
    got = run(compiler, "run", path, MAX_CORES="2", SHARE_ALL="1", SHOW_CODE="1")
    want = sum((5 + i) % 1000 if i % 2 == 0 else [4, 8, 15][i % 3] + 1 for i in range(100))
    assert got.returncode == 0 and got.stdout.strip() == str(want) and "Cores {" in got.stderr, got

    # A largest or smallest number is shared if nothing else uses it. Each core begins with the one from before the loop.
    for body, start, better, shared_ in [
        ("if (v > best) best = v", -5000, max, True), ("best = Math.max(v, best)", -5000, max, True), ("best = Math.max(best, v)", 9999, max, True),
        ("if (best > v) best = v", 5000, min, True), ("best = Math.min(v, best)", 5000, min, True), ("best = Math.min(best, v)", -9999, min, True),
        ("if (v > best) { best = v\n at = i }", -5000, max, False), ("if (v > best) best = v\n if (i == 60) best = 0 - 7000", -5000, None, False),
        ("const old = best\n if (v > old) best = v\n if (best > 100) at += 1", -5000, max, False),
    ]:
        path.write_text(f"""function f(from: int): int {{
  let best = from
  let at = 0
  for (let i = 0; i < 200; i++) {{
    const v = i * 7919 % 1009 - 500
    {body}
  }}
  return best * 1000000 + at
}}
function main() uses Console {{ console.log(f({start})) }}
""")
        values, best, at = [i * 7919 % 1009 - 500 for i in range(200)], start, 0
        for i, v in enumerate(values):
            if "at = i" in body and v > best:
                at = i
            best = better(best, v) if better else max(best, v)
            if not better and i == 60:
                best = -7000
            if "at += 1" in body:
                at += best > 100
        for cores in "1", "4":
            got = run(compiler, "run", path, MAX_CORES=cores, SHARE_ALL="1", SHOW_CODE="1")
            assert got.returncode == 0 and got.stdout.strip() == str(best * 1000000 + at) and ("Cores {" in got.stderr) == shared_, (body, best, got.stdout, got.stderr[-3000:])

    # Visiting an indexed bucket advances exactly once even on continue.
    path.write_text("""function main() uses Console {
  const buckets = [[1, 2, 3], [], [4, 5], [6]]
  let sum = 0
  for (let k = 0; k < buckets.length; k++) {
    for (const x of buckets[k]) {
      if (x == 2) continue
      if (x == 5) break
      sum = 10 * sum + x
    }
  }
  console.log(sum)
}
""")
    got = run(compiler, "run", path, MAX_CORES="4")
    assert got.returncode == 0 and got.stdout.strip() == "1346", got

    # Each seed starts a whole simulation. Keep the prefix and the order
    # of scores, and advance exactly once on continue.
    path.write_text("""function play(seed: int): int {
  let score = seed
  for (let tick = 0; tick < 128; tick++) score = (score * 17 + tick) % 997
  return score
}
function tournament(seeds: int[]): int[] {
  let results = [99]
  for (const seed of seeds) results.push(play(seed))
  return results
}
function total(seeds: int[]): int {
  let score = 1
  for (const seed of seeds) {
    if (seed == 3) continue
    score += play(seed)
  }
  return score
}
function main() uses Console {
  const seeds = [1, 3, 2, 8, 5]
  const a = tournament(seeds)
  console.log(a.length, a[0], a[1], a[2], a[3], a[4], a[5], total(seeds))
}
""")
    def play(seed):
        for tick in range(128):
            seed = (seed * 17 + tick) % 997
        return seed

    scores = [play(i) for i in [1, 3, 2, 8, 5]]
    want = [6, 99, *scores, 1 + sum(scores) - scores[1]]
    env = {"SHARE_ALL": "1", "MAX_CORES": "4"}
    got = run(compiler, "run", path, SHOW_CODE="1", **env)
    assert got.returncode == 0 and list(map(int, got.stdout.split())) == want, got
    assert got.stderr.count("Cores {") >= 2, got.stderr
    log = run(compiler, "build", path, "-o", f"{d}/built", **env)
    assert log.returncode == 0, log
    got = run(f"{d}/built", **env)
    assert got.returncode == 0 and list(map(int, got.stdout.split())) == want, got

    # Both arms write, so even a previously shared list can be made
    # unique once on entry. The saved list must keep both old units.
    path.write_text("""type Unit = { x: number, y: number, vx: number, vy: number, life: int }
function move(ref units: Unit[], dt: number) {
  for (const u of units) {
    if (u.life > 0) {
      u.x += u.vx * dt
      u.y += u.vy * dt
      u.life--
    } else {
      u.x = 0
      u.y = 0
      u.life = 10
    }
  }
}
function main() uses Console {
  let a: Unit[] = [{ x: 1, y: 2, vx: 3, vy: 4, life: 3 }, { x: 2, y: 3, vx: 4, vy: 5, life: 0 }]
  const old = a
  move(a, 0.5)
  console.log(a[0].x, a[0].y, a[0].life, a[1].x, a[1].life, old[0].x, old[1].life)
}
""")
    got = run(compiler, "run", path, SHOW_CODE="1", **env)
    assert got.returncode == 0 and got.stdout.strip() == "2.5 4 2 0 10 1 0" and "Cores {" in got.stderr, got
    log = run(compiler, "build", path, "-o", f"{d}/built", **env)
    assert log.returncode == 0, log
    built_units = run(f"{d}/built", **env)
    assert built_units.returncode == 0 and built_units.stdout == got.stdout, built_units

    # A pair of matching field updates can share an instruction, unless
    # the second one reads what the first just wrote.
    path.write_text("""type Body = { x: number, y: number, z: number, w: number }
function tick(ref a: Body[], dt: number) {
  for (const p of a) {
    p.x += p.z * dt
    p.y += p.w * dt
  }
  for (const p of a) {
    p.y = p.x * dt
    p.z = p.y * dt
  }
}
function main() uses Console {
  let a: Body[] = []
  for (let i = 0; i < 8193; i++) a.push({ x: i * 0.1, y: i * 0.2, z: i * 0.3, w: i * 0.4 })
  tick(a, 0.375)
  console.log(hash(a), a[16].z)
}
""")
    want = run(compiler, "run", path, SKIP_OPTIMIZER="1")
    assert want.returncode == 0, want
    log = run(compiler, "build", path, "-o", f"{d}/built")
    assert log.returncode == 0, log
    for cores in ["1", "4"]:
        live = run(compiler, "run", path, MAX_CORES=cores)
        native = run(f"{d}/built", MAX_CORES=cores)
        assert same(want, live) and same(want, native, True), (want, live, native)

    # Unaligned starts, complete vectors, every tail size and a saved copy.
    # MAX_CORES=1 takes the full chunk. SHARE_ALL with helpers forces
    # one-element pieces, which by themselves don't exercise packed loads.
    program = """function update(ref a: number[], factor: number, bias: number) {
  for (let i = 1; i < a.length; i++) a[i] = (a[i] * factor + bias - 0.125) / 3.0
}
function main() uses Console {
  let xs: number[] = []
  for (let n = 0; n < 36; n++) {
    const old = xs
    update(xs, 0.999, 0.25)
    console.log(n, hash(old), hash(xs))
    xs.push(n * 0.1)
  }
  for (let i = 0; i < 200003; i++) xs.push(i * 0.1)
  update(xs, 0.999, 0.25)
  console.log(hash(xs))
}
"""
    for prelude in ["", "const FLOAT_BITS = 32\n"]:
        path.write_text(prelude + program)
        want = run(compiler, "run", path, SKIP_OPTIMIZER="1")
        assert want.returncode == 0 and len(want.stdout.splitlines()) == 37, want
        log = run(compiler, "build", path, "-o", f"{d}/built")
        assert log.returncode == 0, log
        for cores in ["1", "4"]:
            got = run(compiler, "run", path, MAX_CORES=cores, SHOW_CODE="1")
            assert got.returncode == 0 and got.stdout == want.stdout and "Wide {" in got.stderr, got
            # Each call site (including inlined ones) keeps its one vector
            # loop in the worker. Short ranges call that worker directly.
            workers = set(re.findall(r"Cores \{\s+f: (\d+),", got.stderr))
            code = re.split(r"(?m)^f(\d+) \[", got.stderr)
            assert "parallel: Some" in got.stderr, got.stderr
            for func, body in zip(code[1::2], code[2::2]):
                if "Wide {" in body:
                    assert func in workers and body.count("Wide {") == 1, got.stderr
            got = run(f"{d}/built", MAX_CORES=cores)
            assert got.returncode == 0 and got.stdout == want.stdout, got

    # A list hash treats both zeros alike. Reciprocals see their signs.
    # (1+d)*(1-d) rounds to 1 in the chosen width, but folding the
    # subtraction into a fused multiply-add would leave a nonzero value.
    program = """function affine(ref a: number[], k: number, b: number) {
  for (let i = 0; i < a.length; i++) a[i] = a[i] * k + b
}
function main() uses Console {
  const d = 1.0 / DENOMINATOR
  let signs: number[] = []
  let near: number[] = []
  for (let i = 0; i < 131077; i++) {
    signs.push((i & 1) == 0 ? -0.0 : 0.0)
    near.push(1.0 + d)
  }
  affine(signs, 1.0, -0.0)
  affine(near, 1.0 - d, -1.0)
  for (let i = 0; i < signs.length; i++) {
    const want = (i & 1) == 0 ? -1.0 / 0.0 : 1.0 / 0.0
    if (1.0 / signs[i] != want || 1.0 / near[i] != 1.0 / 0.0) {
      console.log(i, signs[i], near[i])
      break
    }
  }
  console.log(1.0 / signs[0], 1.0 / signs[1], 1.0 / near[0])
}
"""
    for prelude, denom in [("", 2**27), ("const FLOAT_BITS = 32\n", 2**13)]:
        path.write_text(prelude + program.replace("DENOMINATOR", str(denom)))
        want = run(compiler, "run", path, SKIP_OPTIMIZER="1")
        assert want.returncode == 0 and want.stdout.strip() == "-Infinity Infinity Infinity", want
        log = run(compiler, "build", path, "-o", f"{d}/built")
        assert log.returncode == 0, log
        for cores in ["1", "4"]:
            live = run(compiler, "run", path, MAX_CORES=cores, SHOW_CODE="1")
            native = run(f"{d}/built", MAX_CORES=cores)
            assert live.returncode == 0 and live.stdout == want.stdout and "Wide {" in live.stderr, live
            assert same(want, native, True), (want, native)

    # Guard the length of another input once, even for short loops. A
    # failed guard must leave the original line, index and order of errors.
    program = """function move(ref pos: number[], vel: number[], start: int, dt: number) {
  for (let i = start; i < pos.length; i++) pos[i] += vel[i] * dt
}
function main() uses Console {
  const g = args()
  const n = parseInt(g[0])
  const m = parseInt(g[1])
  let a: number[] = []
  let b: number[] = []
  for (let i = 0; i < n; i++) {
    a.push(i * 0.25)
    if (i < m) b.push(1.0 - i * 0.1)
  }
  move(a, b, parseInt(g[2]), 0.03125)
  console.log(hash(a))
}
"""
    for prelude in ["", "const FLOAT_BITS = 32\n"]:
        path.write_text(prelude + program)
        got = run(compiler, "run", path, "32", "32", "0", SHOW_CODE="1")
        assert got.returncode == 0 and "Wide {" in got.stderr, got
        log = run(compiler, "build", path, "-o", f"{d}/built")
        assert log.returncode == 0, log
        for n, m, start in [(30005, 30005, 1), (30005, 30004, 1), (50, 50, -1), (50, 20, 0), (50, 0, 50)]:
            args = list(map(str, (n, m, start)))
            want = run(compiler, "run", path, *args, SKIP_OPTIMIZER="1")
            assert want.returncode == int(start < n and (start < 0 or m < n)), want
            for cores in ["1", "4"]:
                live = run(compiler, "run", path, *args, MAX_CORES=cores)
                native = run(f"{d}/built", *args, MAX_CORES=cores)
                assert same(want, live) and same(want, native, True), (want, live, native)

    # A neighbour can be the item just changed. Never pack across that edge.
    path.write_text("""function main() uses Console {
  let a = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0]
  for (let i = 1; i < a.length; i++) a[i] = a[i - 1] * 2.0
  console.log(a[9])
}
""")
    got = run(compiler, "run", path, SHOW_CODE="1", **env)
    assert got.returncode == 0 and got.stdout.strip() == "512" and "Wide {" not in got.stderr, got

    # A neighbour from the previous frame is safe after detaching.
    path.write_text("""function evolve(ref a: int[]) {
  const old = a
  for (let i = 1; i < a.length; i++) a[i] = old[i-1] + old[i]
}
function main() uses Console {
  let a = [1, 2, 4, 8, 16, 32]
  evolve(a)
  console.log(a[0], a[2], a[5])
}
""")
    got = run(compiler, "run", path, SHOW_CODE="1", **env)
    assert got.returncode == 0 and got.stdout.strip() == "1 6 48" and "Cores {" in got.stderr, got
    log = run(compiler, "build", path, "-o", f"{d}/built", **env)
    assert log.returncode == 0, log
    built_frame = run(f"{d}/built", **env)
    assert built_frame.returncode == 0 and built_frame.stdout == got.stdout, built_frame

    # Count while writing. The guard has to run before any list changes.
    # On a worker failure, replay would decrement the first item twice
    # and report overflow there instead of the later bad remainder.
    path.write_text("""function age(ref hp: int[], lives: int): int {
  let count = lives
  let fallen = 0
  for (const h of hp) {
    h--
    if (h > 0) count++
    else fallen++
    if (h == 0) h = 1 % h
  }
  return count - fallen
}
function main() uses Console {
  const g = args()
  let a = [parseInt(g[0]), parseInt(g[1]), 4, 8, 16, 32]
  const t = age(a, parseInt(g[2]))
  console.log(t, a[0], a[2], a[5])
}
""")
    top = 2**63 - 1
    runs = [(0, 2, 3), (2, 2, top - 6), (0, 2, top - 5), (2, 2, top - 5), (-top, 1, 0)]
    got = run(compiler, "run", path, "0", "2", "3", SHOW_CODE="1", **env)
    assert got.returncode == 0 and got.stdout.strip() == "7 -1 3 31" and "counts: true" in got.stderr, got
    log = run(compiler, "build", path, "-o", f"{d}/built", **env)
    assert log.returncode == 0, log
    for case in runs:
        args = list(map(str, case))
        want = run(compiler, "run", path, *args, SKIP_OPTIMIZER="1")
        assert want.returncode == int(case in runs[-2:]), want
        for cores in ["1", "4"]:
            config = dict(env, MAX_CORES=cores)
            live = run(compiler, "run", path, *args, **config)
            native = run(f"{d}/built", *args, **config)
            assert same(want, live) and same(want, native, True), (want, live, native)

    while enough.more(programs=count, built=built):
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
  const tiles = [Tile.Bare, Tile.Rock(5), Tile.Ore([4, 8, 15], 1.5), Tile.Heap([Tile.Rock(1), Tile.Bare])]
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
        want = run(compiler, "run", path, SKIP_OPTIMIZER="1")
        count += 1
        message = want.stdout + want.stderr
        assert " error" not in message or f"{path}:" not in message.split(" error")[0][-400:], want
        if want.returncode == 0:
            assert len(want.stdout.splitlines()) == 10, want
        failed += want.returncode != 0
        got = {"shared": run(compiler, "run", path, SHARE_ALL="1", MAX_CORES="4"), "backwards": run(compiler, "run", path, SHARE_ALL=f"backwards{count}", MAX_CORES="4"), "one core": run(compiler, "run", path)}
        shared += "Cores {" in run(compiler, "run", path, SHOW_CODE="1").stderr
        if count % 10 == 1:
            built += 1
            env = {"SHARE_ALL": "1", "MAX_CORES": "4"}
            log = run(compiler, "build", path, "-o", f"{d}/built", **env)
            assert log.returncode == 0 and not log.stdout and not log.stderr, log
            got["built"] = run(f"{d}/built", **env)
        for how, result in got.items():
            if not same(want, result, how == "built"):
                keep = pathlib.Path(tempfile.gettempdir()) / f"fuzz_cores_{seed}_{count}.{ext}"
                keep.write_text(path.read_text())
                sys.exit(f"{how} differs for {keep}\none core, no optimizer:\n{want}\n{how}:\n{result}")
print(f"seed {seed}: {count} programs did the same on several cores. {shared} shared loops, {failed} stopped with a failure, and {built} were also built with clang {enough}")
assert shared > count / 3
