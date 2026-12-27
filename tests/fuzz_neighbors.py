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
source += "}\n"
with tempfile.TemporaryDirectory() as d:
    path = pathlib.Path(d) / f"neighbors.{pathlib.Path(compiler).name}"
    path.write_text(source)
    built = pathlib.Path(d) / "built"
    env = {**os.environ, "XDG_CACHE_HOME": d}
    subprocess.run([compiler, "build", path, "-o", built], check=True, env=env, timeout=40)
    for cmd in ([compiler, "run", path], [built]):
        for n, error in [(0, ":3: there is no item"), (2, ":3: integer overflow"), (18, ":4: there is no item"), (19, None), (20, None)]:
            p = subprocess.run([*cmd, str(n)], capture_output=True, text=True, env=env, timeout=10)
            if error:
                assert p.returncode != 0 and error in p.stderr + p.stdout, (seed, p)
            else:
                xs = list(range(n))
                expected = xs.copy()
                expected[1:18] = [3*i for i in range(1, 18)]
                assert p.returncode == 0 and p.stdout.splitlines() == [f"{xs} {expected}", *want], (seed, p)
print(f"seed {seed}: {len(want)} shared rows, both boundary lengths and three first failures agree live and built")
