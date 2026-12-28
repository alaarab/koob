"""Compare fixed windows, shared outputs and short inputs with Python."""
import os, pathlib, random, subprocess, sys, tempfile

compiler, seed = sys.argv[1], int(sys.argv[2])
rnd = random.Random(seed)
source = """function smooth(xs: int[], ref out: int[]) {
  for (let i = 1; i < 18; i++) {
    const left = xs[i - 1] + xs[i]
    out[i] = left + xs[i + 1]
  }
}
function main() uses Console {
  const n = parseInt(args()[0])
  let xs: int[] = []
  for (let i = 0; i < n; i++) xs.push(i)
  if (n == 2) xs[0] = 9223372036854775807
  let out = xs
  smooth(xs, out)
  console.log(xs, out)
"""
want = []
for _ in range(12):
    xs = [rnd.randrange(-1000, 1000) for _ in range(rnd.randrange(19, 42))]
    out = xs.copy()
    for i in range(1, 18):
        out[i] = sum(xs[i-1:i+2])
    source += f"  xs = {xs}\n  out = xs\n  smooth(xs, out)\n  console.log(xs, out)\n"
    want.append(f"{xs} {out}")
rows = len(want)


def sweep(src, dst):
    return f"""    for (let y = 1; y < side - 1; y++) {{
      for (let x = 1; x < side - 1; x++) {{
        const i = y * side + x
        const above = {src}[i - side - 1] + {src}[i - side] + {src}[i - side + 1]
        const row = {src}[i - 1] + {src}[i] + {src}[i + 1]
        const below = {src}[i + side - 1] + {src}[i + side] + {src}[i + side + 1]
        {dst}[i] = above + row + below >= 5 ? 1 : 0
      }}
    }}
"""


def smooth(cells, out, side):
    for y in range(1, side - 1):
        for x in range(1, side - 1):
            i = y * side + x
            out[i] = int(sum(sum(cells[k-1:k+2]) for k in (i-side, i, i+side)) >= 5)


# Keep the side fixed in each function, as in the terrain benchmark. Compare
# both buffers, including their borders. In place, the left and top neighbors
# have already changed, so running consecutive columns together is incorrect.
grids = ""
different = False
for side in (7, 8, 17, 18, 31, 32, 127, 128):
    start = draw = rnd.randrange(1, 2147483647)
    passes = rnd.randrange(1, 7)
    cells = []
    for y in range(side):
        for x in range(side):
            draw = draw * 48271 % 2147483647
            cells.append(int(x in (0, side-1) or y in (0, side-1) or draw % 100 < 46))
    other, sequential = [1] * len(cells), cells.copy()
    for _ in range(passes):
        smooth(cells, other, side)
        smooth(sequential, sequential, side)
        cells, other = other, cells
    different |= cells != sequential
    want.append(f"{cells} {other} {sequential}")
    source += f"  grid{side}({start})\n"
    grids += f"""function grid{side}(start: int) uses Console {{
  const side = {side}
  let cells: int[] = []
  let next: int[] = []
  let draw = start
  for (let y = 0; y < side; y++) {{
    for (let x = 0; x < side; x++) {{
      draw = draw * 48271 % 2147483647
      const border = x == 0 || y == 0 || x == side - 1 || y == side - 1
      cells.push(border || draw % 100 < 46 ? 1 : 0)
      next.push(1)
    }}
  }}
  let sequential = cells
  for (let pass = 0; pass < {passes}; pass++) {{
{sweep("cells", "next")}{sweep("sequential", "sequential")}    const old = cells
    cells = next
    next = old
  }}
  console.log(cells, next, sequential)
}}
"""
assert different, seed
source += "}\n" + grids
with tempfile.TemporaryDirectory() as d:
    path = pathlib.Path(d) / f"neighbors.{pathlib.Path(compiler).name}"
    path.write_text(source)
    built = pathlib.Path(d) / "built"
    env = {**os.environ, "XDG_CACHE_HOME": d}
    subprocess.run([compiler, "build", path, "-o", built], check=True, env=env, timeout=40)
    for cmd, extra in [([compiler, "run", path], {}), ([built], {}),
                       ([compiler, "run", path], {"MAX_CORES": "2", "SHARE_ALL": "1"})]:
        for n, error in [(0, ":3: there is no item"), (2, ":3: integer overflow"), (18, ":4: there is no item"), (19, None), (20, None)]:
            p = subprocess.run([*cmd, str(n)], capture_output=True, text=True, env={**env, **extra}, timeout=10)
            if error:
                assert p.returncode != 0 and error in p.stderr + p.stdout, (seed, p)
            else:
                xs = list(range(n))
                expected = xs.copy()
                expected[1:18] = [3*i for i in range(1, 18)]
                assert p.returncode == 0 and p.stdout.splitlines() == [f"{xs} {expected}", *want], (seed, p)
print(f"seed {seed}: {rows} shared rows, {len(want)-rows} grids, both boundary lengths and three first failures agree live and built")
