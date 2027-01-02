"""Lists of lists whose rows are filled, and then changed from their own items before they are added. The cores may share the rows, but not
the rounds that change one. Each program has to do the same as without the optimizer.

usage: fuzz_rows.py COMPILER SEED [SECONDS]"""
import os, pathlib, random, subprocess, sys, tempfile
from enough import Enough

compiler, seed = pathlib.Path(sys.argv[1]).resolve(), int(sys.argv[2])
seconds = float(sys.argv[3]) if len(sys.argv) > 3 else 10
rnd = random.Random(seed)
# Each item needs the one before it. A few long rows leave the outer loop on one core, and then the inner one was shared.
FIXED = """function make(n: int, w: int, b: number[][]): number[][] {
  let out: number[][] = []
  let t = 1
  for (let i = 0; i < n; i++) {
    let row: number[] = []
    for (let j = 0; j < w; j++) row.push(0)
    for (let x = 1; x < w; x++) row[x] = (row[x - 1] * 3 + x) % 1009
    out.push(row)
  }
  return out
}
function sum(all: number[][]): number { let t = 0.5; for (const r of all) for (const v of r) t = (t * 5 + v) % 1000003; return t }
function main() uses Console { let b: number[][] = []
  for (let k = 0; k < 4; k++) { let r: number[] = []; for (let x = 0; x < 300000; x++) r.push((x * 7 + k) % 13); b.push(r) }
  console.log(sum(make(3, 200000, b)), sum(make(40, 5000, b)), sum(make(2, 300000, b))) }
"""
PLACES = ["x", "x", "x", "x - 1", "(x * x) % w", "(x * 7 + 1) % w", "w - 1 - x", "(x + i) % w", "0"]


def value(depth=0):
    if depth < 2 and rnd.random() > .45:
        return f"({value(depth + 1)} {rnd.choice('+-*')} {value(depth + 1)}) % 1009"
    return rnd.choice([f"row[{rnd.choice(PLACES)}]", f"row[{rnd.choice(PLACES)}]", "x", "i", "b[i % 4][x % 30]", "row.length", "k"])


def change():
    place, kind = f"row[{rnd.choice(PLACES)}]", rnd.random()
    line = rnd.choice([f"{place} = {value()}"] * 6 + [f"{place} += {value()}", f"t += {place} % 7"])
    if kind < .15:
        return f"if ({value()} % 3 == 0) {{ {line} }}"
    return f"{line}\n        if ({value()} % 701 == 5) break" if kind < .2 else line


def loop():
    body = "\n        ".join(change() for _ in range(rnd.choice([1, 1, 1, 1, 2])))
    text = f"for (let x = {rnd.choice([1, 1, 1, 0])}; x < {rnd.choice(['w', 'w', 'row.length', 'w - 1'])}; x++) {{\n        {body}\n      }}"
    return rnd.choice([text] * 4 + [f"for (let k = 0; k < 3; k++) {text}"])


def table(name):
    others = [f"row[{rnd.choice(['0', 'i', 'w - 1', 'i % w'])}] = {rnd.randint(0, 99)}", "if (row[i % w] > 5) row[0] = i"]
    middle = "\n    ".join(loop() if rnd.random() < .8 else rnd.choice(others) for _ in range(rnd.choice([1, 1, 1, 1, 2])))
    return f"""function {name}(n: int, w: int, b: int[][]): int[][] {{
  let out: int[][] = []
  let t = 1
  for (let i = 0; i < n; i++) {{
    let k = 1
    let row: int[] = []
    for (let j = 0; j < w; j++) row.push({rnd.choice(['0', 'i * 7 + j', '(i * j) % 11', 'b[i % 4][j % 30]'])})
    {middle}
    {rnd.choice(['', '', 'if (i % 4 == 1) continue', 'if (row[0] == 3) break'])}
    out.push(row)
    {rnd.choice(['', '', 't = (t * 31 + i) % 1000003', 't += 1'])}
  }}
  {rnd.choice(['', 'out.push([t])'])}
  return out
}}
"""


MAIN = """function sum(all: int[][]): int { let t = 1; for (const r of all) for (const v of r) t = (t * 5 + v) % 1000003; return t }
function main() uses Console {
  let b: int[][] = []
  for (let k = 0; k < 4; k++) { let r: int[] = []; for (let x = 0; x < 30; x++) r.push((x * 7 + k) % 13); b.push(r) }
  console.log(sum(first(3, 20000, b)))
  console.log(sum(second(2, 30000, b)))
  console.log(sum(first(40, 50, b)), sum(second(2, 1, b)))
}
"""
count = made = failed = built = 0
with tempfile.TemporaryDirectory() as folder:
    path = pathlib.Path(folder) / f"rows.{compiler.stem}"
    exe = pathlib.Path(folder) / ("built.exe" if os.name == "nt" else "built")

    def run(*cmd, **env):
        r = subprocess.run([str(c) for c in cmd], capture_output=True, text=True, timeout=90, env={**os.environ, "XDG_CACHE_HOME": folder, **env})
        return r.returncode, r.stdout, r.stderr
    enough = Enough(seconds, programs=20, made_first=5, built=2)
    while enough.more(programs=count, made_first=made, built=built):
        path.write_text(FIXED if count == 0 else table("first") + table("second") + MAIN)
        want = run(compiler, "run", path, SKIP_OPTIMIZER="1")
        assert " error" not in want[1].split("\n")[-2:][0], (path.read_text(), want)
        ways = {"run": run(compiler, "run", path)}
        # The number says which outer loops aren't shared, so that the ones inside are.
        for how, all in ("shared", "1"), *((f"backwards{k}", f"backwards{k}") for k in (range(8) if count == 0 else [count])):
            ways[how] = run(compiler, "run", path, SHARE_ALL=all, MAX_CORES="4")
        if count % 8 == 0:
            made_it = run(compiler, "build", path, "-o", exe)
            assert made_it[0] == 0, made_it
            for how in "1", f"backwards{count}", f"backwards{count + 1}":
                ways[f"built, {how}"] = run(exe, SHARE_ALL=how, MAX_CORES="4")
            built += 1
        made += "fits_lists" in run(compiler, "run", path, SHARE_ALL="1", SHOW_CODE="1")[2]
        failed += want[0] != 0
        count += 1
        for how, got in ways.items():
            # A failure also names the calls, and an executable knows fewer of them.
            if (got[0], got[1], got[2].split("\n")[0]) != (want[0], want[1], want[2].split("\n")[0]):
                keep = pathlib.Path(tempfile.gettempdir()) / f"fuzz_rows_{seed}_{count}{path.suffix}"
                keep.write_text(path.read_text())
                sys.exit(f"{how} differs for {keep}\n{path.read_text()}\n{str(want)[:500]}\n{str(got)[:500]}")
print(f"seed {seed}: {count} programs did the same, {made} with rows that are made first. {failed} stopped with a failure, {built} were built {enough}")
