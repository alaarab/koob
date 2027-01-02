"""Builds a program that kept clang busy for ever, and checks what happens when clang doesn't finish.

usage: clang_ends.py COMPILER"""
import os, pathlib, shutil, subprocess, sys, tempfile, time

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
    if os.name == "nt":
        print(f"clang finished in {took:.1f} s")
        sys.exit()

    # One that never finishes, also in a process of its own as clang has one, unless it may leave the loops alone.
    real, slow = shutil.which(os.environ.get("CLANG", "clang")), folder / "slow"
    slow.write_text(f"""#!/bin/sh
for a in "$@"; do [ "$a" = -fno-unroll-loops ] && [ -z "$NEVER" ] && exec "{real}" "$@"; done
sh -c 'while :; do :; done'
exit 1
""")
    slow.chmod(0o755)
    built.unlink()
    made = run(compiler, "build", source, "-o", built, CLANG=str(slow), CLANG_SECONDS="1")
    assert made.returncode == 0 and made.stdout.count("\n") == 1 and "did not finish within 1 seconds of work. Trying again" in made.stdout, made
    assert run(built).stdout == want.stdout
    # With more time it has to compile again, as what it made in a hurry isn't the best.
    made = run(compiler, "build", source, "-o", built)
    assert made.returncode == 0 and not made.stdout and run(built).stdout == want.stdout, made
    # A mistake that comes late is a mistake, and its words have to be seen.
    late = folder / "late"
    late.write_text("#!/bin/sh\nsleep 2\necho 'LLVM ERROR: out of memory' >&2\nexit 1\n")
    late.chmod(0o755)
    made = run(compiler, "build", source, "-o", built, CLANG=str(late), CLANG_SECONDS="1", XDG_CACHE_HOME=str(folder / "other"))
    assert made.returncode != 0 and "LLVM ERROR: out of memory" in made.stderr and "did not finish" not in made.stdout, made
    built.unlink()
    made = run(compiler, "build", source, "-o", built, CLANG=str(slow), CLANG_SECONDS="1", NEVER="1")
    assert made.returncode == 1 and "within 1 seconds of work, twice" in made.stdout and not built.exists(), made
    # What clang says about a mistake still comes through, and isn't tried twice.
    wrong = folder / "wrong"
    wrong.write_text("#!/bin/sh\necho 'no such flag' >&2\nexit 1\n")
    wrong.chmod(0o755)
    made = run(compiler, "build", source, "-o", built, CLANG=str(wrong))
    assert made.returncode == 1 and made.stderr == "no such flag\n" and not made.stdout, made
print(f"clang finished in {took:.1f} s, and one that never does was stopped")
