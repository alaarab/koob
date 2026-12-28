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
print("an earlier failure survives list reservation, including through a call")
