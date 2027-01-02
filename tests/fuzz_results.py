"""Compare the same generated state and decimal calculations in native and browser code.
Usage: python3 tests/fuzz_results.py COMPILER SEED [ROUNDS]"""
import os, pathlib, random, shutil, subprocess, sys, tempfile
from decimal import Decimal


def changes(rng, k):
    """A call can change its captures before an unfinished assignment exits."""
    start, step, depth = rng.randrange(100), rng.randrange(1, 9), rng.randrange(1, 6)
    stop, jump = rng.randrange(6), rng.choice(["break", "continue", "return"])
    index, old, now = rng.randrange(2), [start, start + 1], [start, start + 1]
    total = 0
    saved = start
    for i in range(6):
        for j in range(depth, -1, -1):
            total += step + j
            saved = now[index]
            now[index] += total
        if i == stop:
            if jump == "continue":
                continue
            break
        now[index] += i
    body = f"""
function turn{k}(ref rows: int[][], f: (ref x: int, n: int) => int) {{
  for (let i = 0; i < 6; i++) {{
    rows = [visit(rows[{index}][0], {depth}, f), match (i) {{ {stop} => {{ {jump} }}, _ => i }}][1] == i ? rows : [[0]]
    rows[{index}][0] += i
  }}
}}
function play{k}(): string {{
  let rows = [[{start}], [{start + 1}]]
  const before = rows
  let saved = {start}
  let total = 0
  turn{k}(rows, (x, n) => {{ total += {step} + n; saved = x; x += total; return x }})
  return [before[0][0], before[1][0], rows[0][0], rows[1][0], total, saved].map(x => String(x)).join()
}}
"""
    return body, f"play{k}()", ",".join(map(str, old + now + [total, saved]))


def numbers(rng, bits):
    """Exactly representable binary fractions, including decimal scales that lose bits."""
    places = [0, 1, 2, 6, 11, 15, 16, 17, 18]
    values = []
    for digits in places:
        n = rng.randrange(-10000, 10000) | 1
        x = Decimal(n) / (1 << rng.randrange(min(digits, 12) + 1))
        values.append((str(x), digits, f"{x:.{digits}f}"))
    # The integers around the last consecutive exact one.
    bound = 1 << (24 if bits == 32 else 53)
    for n in range(bound - 2, bound + 5):
        values.append((str(n), 0, str(n if n <= bound else round(n / 2) * 2)))
    expr = ", ".join(f'parseFloat("{v}").toFixed({d})' for v, d, _ in values)
    return "", f"[{expr}].join()", ",".join(t for _, _, t in values)


def rounds(rng):
    n, step = rng.randrange(50, 500), rng.randrange(2, 19)
    code = f"""
enum Tile {{ Bag(int[]), Single(int) }}
function read(t: Tile, i: int): int {{
  return match (t) {{ Bag(xs) => xs[i % 2] + i, Single(x) => x * i }}
}}
function sumTiles(): string {{
  const ts = [Tile.Bag([7, 11]), Tile.Single({step})]
  let total = 0
  for (let i = 0; i < {n}; i++) total += read(ts[Math.trunc(i / 2) % 2], i)
  return String(total)
}}
"""
    return code, "sumTiles()", str(sum(i * step if i // 2 % 2 else [7, 11][i % 2] + i for i in range(n)))


def wrapping(rng):
    """Sums that wrap around, and the places of bits. The texts reach the program at run time."""
    low = -(1 << 63)
    wrap = lambda n: (n - low) % (1 << 64) + low
    edges = [low, low + 1, -1, 0, 1, 2, 1 << 32, -low - 1]
    pairs = [[rng.choice(edges) if rng.random() < 0.4 else rng.randint(low, -low - 1) >> rng.randrange(64) for _ in "ab"] for _ in range(40)]
    code = f"""
function wrapping(): string {{
  const xs = "{" ".join(str(x) for pair in pairs for x in pair)}".words().map(x => parseInt(x))
  let out: int[] = []
  let h = 0
  for (let i = 0; i < xs.length; i += 2) {{
    const a = xs[i]
    const b = xs[i + 1]
    h = (h ^ a) *% 0x100000001b3 -% b
    out = [...out, a +% b, a -% b, a *% b, Math.lowestBit(a), Math.highestBit(a), Math.countBits(a)]
  }}
  out.push(h)
  return out.map(x => String(x)).join()
}}
"""
    want, h = [], 0
    for a, b in pairs:
        h = wrap((h ^ a) * 0x100000001b3 - b)
        bits = f"{a % (1 << 64):064b}"
        want += [wrap(a + b), wrap(a - b), wrap(a * b), (bits[::-1] + "1").index("1"), 63 - (bits + "1").index("1"), bits.count("1")]
    return code, "wrapping()", ",".join(map(str, want + [h]))


def empty_lists(rng):
    # The type comes from a later arm, argument or comparison. Even an empty spread runs its calls.
    choice = rng.choice(["[]", "(true ? [] : [])", "match (0) { _ => [] }"])
    code = f"""
function firstOf<T>(a: T, b: T): T {{ return a }}
function count(ref n: int): int {{ n += 1; return 0 }}
function afterReturn(c: boolean, m: Record<int, int>): int {{
  const x = match (0) {{ _ => {{ if (c) {{ return 7; {rng.choice(["5", "1.5", choice])} }} else {{ m }} }} }}
  return x[0]
}}
function emptyLists(): string {{
  let n = 0
  const empty: int[] = []
  const xs = match (0) {{ 0 => [...{choice}], 1 => {{ return "unexpected"; ({{}}) }}, _ => [1] }}
  const ys = firstOf(match (0) {{ _ => [] }}, [1])
  const same = [...[...match (count(n)) {{ _ => [] }}]] == empty
  const m: Record<int, int> = {{}}
  const maps = (n == 1 ? {{}} : {{}}) == m
  const rows: int[][] = match (n) {{ 1 => [[3]], _ => {{ return "unexpected"; [1].map(x => []) }} }}
  return [xs.length, ys.length, same ? n : -1, afterReturn(!maps, {{ 0: rows[0][0] }}), afterReturn(maps, m)].map(x => String(x)).join()
}}
"""
    return code, "emptyLists()", "0,0,1,3,7"


def program(rng, bits):
    parts = [changes(rng, k) for k in range(5)] + [rounds(rng), numbers(rng, bits), wrapping(rng), empty_lists(rng)]
    bodies, calls, want = zip(*parts)
    source = f"""const FLOAT_BITS = {bits}
function visit(ref x: int, n: int, f: (ref v: int, i: int) => int): int {{
  const a = f(x, n)
  return n == 0 ? a : visit(x, n - 1, f)
}}
{''.join(bodies)}
function start(): string {{ return [{', '.join(calls)}].join("|") }}
function update(s: string, input: Input, dt: number): string {{ return s }}
function draw(s: string) uses Console {{ console.log(s) }}
function main() uses Console {{ draw(start()) }}
"""
    return source, "|".join(want)


def run(*cmd, **env):
    p = subprocess.run(cmd, env={**os.environ, **env}, text=True, capture_output=True, timeout=25)
    assert p.returncode == 0, (cmd, p.stdout, p.stderr[-1000:])
    return p.stdout.strip()


def check(compiler, path, want):
    exe, page = path.parent / "built", path.parent / "web"
    shared = dict(SHARE_ALL="1", MAX_CORES="4")
    results = {
        "live": run(compiler, "run", path, MAX_CORES="1"),
        "shared": run(compiler, "run", path, **shared),
        "backwards": run(compiler, "run", path, SHARE_ALL=f"backwards{random.randrange(99)}", MAX_CORES="4"),
        "plain": run(compiler, "run", path, SKIP_OPTIMIZER="1"),
    }
    run(compiler, "build", path, "-o", exe, **shared)
    results["built"] = run(exe, **shared)
    if shutil.which("node"):
        run(compiler, "web", path, "-o", page)
        results["web"] = run("node", pathlib.Path(__file__).with_name("browser.mjs"), page / "index.html", "print")
    for mode, got in results.items():
        if got != want:
            raise AssertionError((mode, want, results))


if __name__ == "__main__":
    compiler, seed = pathlib.Path(sys.argv[1]), int(sys.argv[2])
    rng = random.Random(seed)
    count = int(sys.argv[3]) if len(sys.argv) > 3 else 2
    with tempfile.TemporaryDirectory() as folder:
        path = pathlib.Path(folder) / ("state." + compiler.stem)
        for k in range(count):
            source, want = program(rng, 32 if k % 2 == 0 else 64)
            empty = rng.choice(["[]", "{}", "match (0) { _ => [] }", "(true ? [] : [])"])
            path.write_text(f"const bad: Record<int, int> = [...{empty}]")
            bad = subprocess.run([compiler, "check", path], capture_output=True, text=True, timeout=25)
            assert bad.returncode == 1 and ":1: an empty map is `{}`" in bad.stdout + bad.stderr, (empty, bad)
            path.write_text(source)
            try:
                check(compiler, path, want)
            except Exception:
                print(seed, k, source, sep="\n")
                raise
    print(f"{count} programs agree with Python")
