"""Tests that run out of time or stack in the middle of anything, one after the other. Each one has to end alone, and what comes after it
has to work: the system's locks are free again, and so is the stack for signals.

usage: ends.py COMPILER [TIMES]"""
import concurrent.futures, pathlib, re, subprocess, sys, tempfile

compiler = pathlib.Path(sys.argv[1]).resolve()
times = int(sys.argv[2]) if len(sys.argv) > 2 else 6
CODE = """
function numbers(): int {
  let n = 0
  let x = 0.1
  while (true) { x += 0.37; x += parseFloat("1.2345e-7"); n = (n + `${x * 1.2345e200}`.length) % 1000 }
  return n
}
function files(): int uses Files {
  let n = 0
  while (true) { n = (n + readFile("a.txt").length) % 1000 }
  return n
}
function deep(n: int): int { return deep(n + 1) + `${n * 1.2345e200}`.length }
function plain(n: int): int { return plain(n + 1) + 1 }
function all(): int uses Files {
  let n = 0
  for (let i = 0; i < 2000; i++) { n += `${i * 1.7e-200}`.length + readFile("a.txt").length }
  return n
}
"""


def play(kind):
    """Each test that can't end has one behind it that has to pass."""
    ways = [kind] * times if kind in ("numbers", "files") else [kind, "plain"] * 12
    code = CODE + "".join(f'test("{w} {i}", {{ Files: real }}, () => {{ expect({w}({"" if w in ("numbers", "files") else 1})).toBe(1) }})\ntest("after {i}", {{ Files: real }}, () => {{ expect(all() > 0).toBe(true) }})\n' for i, w in enumerate(ways))
    with tempfile.TemporaryDirectory() as d:
        (pathlib.Path(d) / f"main.{compiler.stem}").write_text(code)
        (pathlib.Path(d) / "a.txt").write_text("x" * 5000)
        try:
            r = subprocess.run([compiler, "test", ".", "--no-cache"], cwd=d, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=30 + 4 * times)
        except subprocess.TimeoutExpired:
            return f"{kind}: hangs"
    last = r.stdout.splitlines()[-1:] or [""]
    if r.returncode != 1 or not re.match(rf"{len(ways)} failed, {len(ways)} passed", last[0]) or r.stdout.count("ran out of stack" if kind == "deep" else "took too long") != len(ways):
        return f"{kind}: exit code {r.returncode}, {r.stdout[-600:]}"


with concurrent.futures.ThreadPoolExecutor(3) as pool:
    wrong = [w for w in pool.map(play, ("numbers", "files", "deep")) if w]
if wrong:
    sys.exit("\n".join(wrong))
print(f"{2 * times} tests ran out of time and 24 out of stack, and those after them passed")
