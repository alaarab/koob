"""Compare pair counts and the first failing arithmetic line with Python.
Usage: python3 tests/fuzz_contacts.py COMPILER SEED"""
import os, pathlib, random, subprocess, sys, tempfile

compiler, seed = sys.argv[1], int(sys.argv[2])
rnd = random.Random(seed)
high = 2**63 - 1


def rem(x, by):
    return x % by if x >= 0 else -(-x % by)


source = """type Point = { x: int, y: int, r: int }
function scan(xs: int[], start: int): int {
  let hits = start
  for (let i = 0; i < xs.length; i++) {
    if (xs[i] > 0) hits++
  }
  return hits
}
function order(xs: int[], start: int): int {
  let hits = start
  for (let i = 0; i < xs.length; i++) {
    const x = xs[i] + 1
    if (x > 0) hits++
  }
  return hits
}
function change(n: int): int {
  let points: Point[] = []
  for (let i = 0; i < 2; i++) points.push({ x: i % 64, y: 0, r: 1 })
  if (n > 0) points[0].x = n
  const x = points[0].x
  return x * x
}
"""
calls, answers = [], []
for k in range(8):
    n = [0, 1, 2, 200][k] if k < 4 else rnd.randrange(8, 128)
    size, mask = rnd.randrange(11, 101), (1 << rnd.randrange(4, 9)) - 1
    x, y, step = rnd.randrange(-500, 500), rnd.randrange(-500, 500), rnd.randrange(1, 51)
    points = [(rem(rem(x + step*i, size) - step, size), (y + i * 17) & mask, 2 + i % 7) for i in range(n)]
    hits = sum((a-xb)**2 + (b-yb)**2 <= (r+rb)**2
               for i, (a, b, r) in enumerate(points) for xb, yb, rb in points[i+1:])
    start = high - hits if k % 2 else rnd.randrange(-100, 100)
    answers.append(str(start + hits))
    calls.append(f"  console.log(pairs{k}({x}, {y}, {start}))")
    source += f"""function pairs{k}(x: int, y: int, start: int): int {{
  let points: Point[] = []
  for (let i = 0; i < {n}; i++) points.push({{ x: (x + i * {step}) % {size}, y: (y + i * 17) & {mask}, r: 2 + i % 7 }})
  for (const p of points) p.x = (p.x - {step}) % {size}
  let hits = start
  for (let i = 0; i < points.length; i++) {{
    const a = points[i]
    for (let j = i + 1; j < points.length; j++) {{
      const b = points[j]
      const dx = a.x - b.x
      const dy = a.y - b.y
      const r = a.r + b.r
      if (dx * dx + dy * dy <= r * r) hits++
    }}
  }}
  return hits
}}
"""

# In order(), the second increment must fail before the third addition.
source += f"""function main() uses Console {{
  const mode = args()[0]
  if (mode == "scan") console.log(scan([1, 1], {high-1}))
  if (mode == "order") console.log(order([0, 0, {high}], {high-1}))
  if (mode == "change") console.log(change(3037000500))
""" + "\n".join(calls) + "\n}\n"

with tempfile.TemporaryDirectory() as d:
    path = pathlib.Path(d) / f"points.{pathlib.Path(compiler).name}"
    path.write_text(source)
    built = pathlib.Path(d) / "built"
    env = {**os.environ, "XDG_CACHE_HOME": d}
    subprocess.run([compiler, "build", path, "-o", built], check=True, env=env, timeout=40)
    for cmd, extra in [([compiler, "run", path], {"MAX_CORES": "1"}),
                       ([compiler, "run", path], {"MAX_CORES": "2", "SHARE_ALL": "1"}),
                       ([built], {"MAX_CORES": "1"})]:
        for mode, line in [("pairs", None), ("scan", 5), ("order", 13), ("change", 22)]:
            got = subprocess.run([*cmd, mode], env={**env, **extra}, capture_output=True, text=True, timeout=20)
            if line is None:
                assert got.returncode == 0 and got.stdout.splitlines() == answers, (seed, answers, got)
            else:
                assert got.returncode != 0 and f":{line}: integer overflow" in got.stdout + got.stderr, (seed, got)
print(f"seed {seed}: {len(answers)} pair counts and three overflow locations agree live and built")
