"""python3 tests/first_failure.py COMPILER"""
import os
import pathlib
import subprocess
import sys
import tempfile

compiler = pathlib.Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory() as folder:
    source = pathlib.Path(folder, "first." + compiler.stem)
    source.write_text("""function main() uses Console {
  let xs: int[] = []
  for (let i = 0; i < 18000000; i++) {
    console.log(i)
    xs.push(1 % i)
  }
  console.log(xs.length)
}
""")
    env = {**os.environ, "MAX_MEMORY": "0.125"}
    live = [compiler, "run", source]
    exe = pathlib.Path(folder, "native.exe" if os.name == "nt" else "native")
    subprocess.run([compiler, "build", source, "-o", exe], check=True, env=env, timeout=30)
    def run(cmd, **extra):
        p = subprocess.run(cmd, text=True, capture_output=True, env={**env, **extra}, timeout=10)
        return p.returncode, p.stdout.strip(), p.stderr.strip()
    plain = run(live, SKIP_OPTIMIZER="1")
    assert plain == (1, "0", f"{source}:5: integer overflow, or division by zero"), plain
    actual = run(live), run([exe])
    assert actual == (plain, plain), actual

    # A pure function can fail, too. Make it large enough to avoid inlining.
    steps = "".join(f"  x = (x + {i}) % n\n" for i in range(100))
    source.write_text("""function step(n: int): int {
  let x = 1
""" + steps + """  return x
}
function main() uses Console {
  let xs: int[] = []
  for (let i = 0; i < 18000000; i++) xs.push(step(i))
  console.log(xs.length)
}
""")
    subprocess.run([compiler, "build", source, "-o", exe], check=True, env=env, timeout=30)
    plain = run(live, SKIP_OPTIMIZER="1")
    error = f"{source}:3: integer overflow, or division by zero"
    assert plain[:2] == (1, "") and plain[2].splitlines()[0] == error, plain
    assert run(live) == plain
    assert run([exe]) == (1, "", error)

    # A freed block has room for all rows together, but the rows can't share it. So they must not be made before the loop.
    source.write_text("""function main() uses Console {
  const xs = [1, 2, 3]
  let held: int[][] = []
  for (let k = 0; k < 3; k++) {
    let part: int[] = []
    for (let i = 0; i < 5000000; i++) part.push(i)
    held.push(part)
  }
  let big: int[] = []
  for (let i = 0; i < 20000000; i++) big.push(i)
  let s = big.length + big[7]
  big = []
  console.log(s)
  let rows: int[][] = []
  for (let i = 0; i < 2000; i++) {
    let row: int[] = []
    for (let j = 0; j < 5000; j++) {
      row.push(xs[i * 5000 + j])
    }
    rows.push(row)
  }
  console.log(rows.length + held.length + held[2][9])
}
""")
    subprocess.run([compiler, "build", source, "-o", exe], check=True, env=env, timeout=30)
    env["MAX_MEMORY"] = "0.56"
    for cores in "1", "4":
        for cmd in live, [exe]:
            got = run(cmd, MAX_CORES=cores)
            assert got[:2] == (1, "20000007") and got[2].splitlines()[0].startswith(f"{source}:18: there is no item 3"), (cmd, cores, got)
print("an earlier failure survives list reservation, including through a call and for a list of lists")
