"""Builds a program that kept clang busy for ever.

usage: clang_ends.py COMPILER"""
import os, pathlib, subprocess, sys, tempfile, time

compiler = pathlib.Path(sys.argv[1]).resolve()
# Found by fuzz_length.py with seed 892936. Clang wrote out all 19 rounds around the innermost loop, and each one took it about twice as long as
# the one before.
PROGRAM = """function add(ref xs: int[], n: int) { if (n % 2 == 0) xs.push(7) }
function work(n: int, k: int): int {
  let grid: int[] = []
  let last = 0
  let turns = 0
  grid.push(9)
  let i0 = 0
  while (i0 < grid.length) {
    turns++
    if (turns > 50) break
    i0 += 1
    i0 += 1
    add(grid, n)
    let i1 = 3
    while (i1 < 22) {
      i1 += 1
      for (let i2 = n % 4; i2 <= grid.length; i2 += 2) {
        turns++
        if (turns > 50) break
        if (n >= 0) {
          continue
        } else {
          grid.push(i0)
          last = 3
          last = 8
        }
      }
    }
    if (n < 5) {
      break
    } else {
      last = 2
    }
  }
  if (k < 0) return turns + last
  let t = 0
  for (let j = 0; j < 3; j++) t += grid[k % 32]
  return int(t / 3)
}
function main() uses Console { console.log(work(4, 0), work(4, -1), work(7, -1)) }
"""
with tempfile.TemporaryDirectory() as folder:
    folder = pathlib.Path(folder)
    source, built = folder / f"ends.{compiler.stem}", folder / ("built.exe" if os.name == "nt" else "built")
    source.write_text(PROGRAM)
    env = {**os.environ, "XDG_CACHE_HOME": str(folder)}

    def run(*cmd, **more):
        return subprocess.run(cmd, capture_output=True, text=True, timeout=100, env={**env, **more})
    want = run(compiler, "run", source, SKIP_OPTIMIZER="1")
    assert want.returncode == 0 and want.stdout.split()[0] == "9", want
    start = time.time()
    made = run(compiler, "build", source, "-o", built)
    took = time.time() - start
    assert made.returncode == 0 and not made.stdout and not made.stderr, made
    assert run(built).stdout == want.stdout == run(compiler, "run", source).stdout
print(f"clang finished in {took:.1f} s")
