"""Random functions that call themselves several times. The cores share them if only a number decides how deep that goes.
Each program has to give the same result, or fail in the same place, as on one core and without the optimizer.

usage: fuzz_trees.py COMPILER SEED [SECONDS]"""
import math, os, pathlib, random, shutil, subprocess, sys, tempfile
from enough import Enough

compiler, seed = sys.argv[1], int(sys.argv[2])
seconds = float(sys.argv[3]) if len(sys.argv) > 3 else 10
rnd = random.Random(seed)
name = pathlib.Path(compiler).name


def whole(names, depth=0):
    if depth > 1 or rnd.random() < .35:
        return rnd.choice([*names, *names, str(rnd.randrange(-3, 12))])
    a, b = whole(names, depth + 1), whole(names, depth + 1)
    return rnd.choice([f"({a} + {b})", f"({a} - {b})", f"({a} * {rnd.randrange(-3, 6)})", f"({a} % {rnd.randrange(2, 9)})", f"Math.max({a}, {b})", f"({a} > {b} ? {a} : {b})", f"xs[Math.abs({a}) % xs.length]"])


def program():
    real = rnd.random() < .3
    kind = "number" if real else "int"
    step = rnd.choice([1, 1, 1, 1, 2, 3])
    end, test, last = rnd.choice([("n < 2", "", 2), ("n <= 0", "", 1), ("n == 0", "", 1), ("0 >= n", "", 1), ("n < 1 || a % 11 == 3", "", 1), ("a % 7 == 2 || n < 1", "", 1), ("n == 3", "", 4), ("!(n > 1)", "", 2)])
    ints, late = ["n", "a", "a", "b"], ["n", "a", "r", "r"]
    leaf = whole(ints) if not real else rnd.choice(["x * 0.5", "Math.sqrt(Math.abs(x))", "x + a % 5", "x - n"])
    if rnd.random() < .12:
        leaf = rnd.choice(["100 % (a % 97)", "xs[a % 9]", "a * 1_000_000_007 * 1_000_003"]) + (" + x" if real else "")

    def call(names=ints):
        down = rnd.choice([1, step])
        deeper = rnd.choice([f"n - {down}"] * 9 + [f"n + {-down}", "n - 1 - (a % 2 == 0 ? 1 : 0)", "Math.floor(n / 2)"])
        return f"f({deeper}, {rnd.choice([whole(names), f'(a * 5 + {rnd.randrange(9)}) % 10007', f'(a * 3 + b) % 1009'])} % 100_003, {'x * 0.5 + 1, ' if real else ''}xs)"
    wide = rnd.choice([2, 2, 2, 3])
    style = rnd.randrange(9)
    if style == 0:
        wide = 2
        body = f"return {call()} {rnd.choice(['+', '-'])} {call()}"
    elif style == 1:
        body = "\n  ".join(f"const r{k} = {call()}" for k in range(wide)) + f"\n  let r = r0\n  " + "\n  ".join(rnd.choice([f"if (r{k} > r) r = r{k}", f"r = (r * 3 + r{k}) % 1_000_003" if not real else f"r = r * 0.5 + r{k}", f"r -= r{k}"]) for k in range(1, wide)) + "\n  return r"
    elif style == 2:
        body = f"let r: {kind} = {rnd.choice(['0', '-1000'])}\n  for (let i = 0; i < {wide}; i++) {{ {rnd.choice(['', '', 'if ((a + i) % 4 == 1) continue'])}\n    const v = f(n - 1, (a * 4 + i * b) % 10007, {'x + i, ' if real else ''}xs)\n    {rnd.choice(['if (v > r) r = v', 'r += v', 'r = 0 - v'])} }}\n  return r"
    elif style == 3:
        # What one gives back decides about the next, so these have to stay as they are.
        body = f"let r = {call()}\n  {rnd.choice(['if (r % 2 == 0)', 'if (r > 5)'])} r += {call()}\n  return r"
    elif style == 4:
        body = f"let r = {call()}\n  r += {call([*ints, 'r']) if not real else call()}\n  {rnd.choice(['', 'if (r > 50) return r - 1'])}\n  return r"
    elif style == 5:
        body = f"let r: {kind} = 0\n  if (a % 3 == 0) {{ r = {call()} + {call()} }} else {{ r = {call()} - {call()} }}\n  return r{'' if real else ' % 1_000_003'}"
    elif style == 6:
        # The same, with everything that the second call gets worked out before.
        body = f"const m = n - 1\n  const z = (a * 5 + b) % 10007\n  let r = {call()}\n  if (r {rnd.choice(['> 5', '< 0', '% 2 != 0', '> 0'])}) r += f(m, z, {'x, ' if real else ''}xs)\n  return r"
    elif style == 7:
        body = f"const m = n - 1\n  const r = {call()}\n  if (r {rnd.choice(['> 5', '< 0', '% 2 == 0', '> 0'])}) return r\n  return r + f(m, (a * 3 + 1) % 1009, {'x, ' if real else ''}xs)"
    else:
        wide = 2
        body = f"const p = {call()}\n  const q = {call()}\n  return {'p * 0.5 + q' if real else rnd.choice(['100 % (p % 50) + q', 'p * 3 - q', 'Math.max(p, q) + 1', '(p * p) % 1009 + (q * 7) % 11'])}"
    # Another function that gets a result. All results are odd here, so it never gets 0, for which it never ends. It fails for 1.
    # It is too long to be copied in.
    if rnd.random() < .25 and not real:
        wide = 2
        leaf = f"Math.abs({leaf}) % 1000 * 2 + 3"
        use = rnd.choice(["steps(p % 50) + steps(q % 64)", "steps(p % 50 * (q % 20))", "steps(p % 128) + q % 9", "(p > q ? steps(p % 50) : steps(q % 50))"])
        body = f"const p = {call()}\n  const q = {call()}\n  return Math.abs({use}) % 1000 * 2 + 3"
    deep = int(math.log(3000) / math.log(wide))
    bound = ", ".join(["n: int", "a: int"] + (["x: number"] if real else []) + ["xs: int[]"])
    calls = "\n".join(f"  {rnd.choice(['', '', 'for (let t = 0; t < 2; t++) '])}total = total * {'0.5' if real else '3 % 1_000_003'} + f({rnd.choice([deep, deep, last, last + 1, 0, rnd.randrange(deep + 1)])}, {rnd.randrange(60)}, {'1.5, ' if real else ''}xs)\n  console.log(total)" for _ in range(3))
    return f"""function steps(m: int): int {{
  let n = m
  let k = 0
  let low = 1_000_000
  while (n != 1) {{
    if (n % 2 == 0) n = Math.floor(n / 2)
    else n = 3 * n + 1
    k++
    if (n < low) low = n
    if (k % 3 == 0) low += k % 5
    if (k % 7 == 2) low -= n % 11
    if (k % 11 == 4) low = (low * 3 + k) % 1009
    if (k % 13 == 5) low = (low * 5 + n % 17) % 2003
    if (k % 17 == 6) low = (low * 7 + n % 19) % 3001
  }}
  return k + 100 % (m - 1) + low % 2
}}
function f({bound}): {kind} {{
  const b = a % 13
  if ({end}) return {leaf}
  {body}
}}
function main() uses Console {{
  let xs = [3, 1, 4, 1, 5, 9, 2, 6]
  let total: {kind} = 0
{calls}
}}
"""


# An opened call has no results yet. Working on with 0 instead never ended here.
HANGS = program().split("function f(")[0] + """function f(n: int, a: int): int {
  if (n < 1) return a % 5 + 2
  const p = f(n - 1, a * 2 % 101)
  const q = f(n - 1, a * 3 % 101)
  return steps(p + q) % 7 + 2
}
function main() uses Console { console.log(f(12 + args().length, 5)) }
"""
enough = Enough(seconds, programs=20, shared=8)
count = shared = failed = built = skipped = 0
with tempfile.TemporaryDirectory() as d:
    path = pathlib.Path(d) / f"p.{name}"
    while enough.more(programs=count, shared=shared):
        text = program() if count else HANGS
        path.write_text(text)

        def run(*cmd, **env):
            try:
                r = subprocess.run(cmd, capture_output=True, text=True, timeout=20, env={**os.environ, **env})
            except subprocess.TimeoutExpired:
                return -1, "never ends", ""
            return r.returncode, r.stdout, r.stderr
        want = run(compiler, "run", path, SKIP_OPTIMIZER="1")
        if "1 error" in want[2] or " errors\n" in want[2]:
            skipped += 1
            assert skipped < 50 + count, f"too many programs that don't compile, such as\n{text}{want[2]}"
            continue
        got = {"one core": run(compiler, "run", path, MAX_CORES="1"), "shared": run(compiler, "run", path, SHARE_ALL="1", MAX_CORES="4"), "backwards": run(compiler, "run", path, SHARE_ALL=f"backwards{count}", MAX_CORES="4")}
        # Clang may turn a function that calls itself forever into a loop, which never runs out of stack.
        if count % 8 == 0 and shutil.which("clang") and "out of stack" not in want[2]:
            log = run(compiler, "build", path, "-o", f"{d}/built", SHARE_ALL="1")
            assert log[0] == 0, (text, log)
            got["built"] = run(f"{d}/built", SHARE_ALL="1", MAX_CORES="4")
            built += 1
        for how, r in got.items():
            # A built program doesn't know the calls, and where the stack ends depends on how large the frames are.
            short = how == "built" or "out of stack" in want[2]
            a, b = [(x[0], x[1], x[2].split("\n")[0].split(": ")[-1].split(",")[0] if short else x[2]) for x in (want, r)]
            if a != b:
                keep = pathlib.Path(tempfile.gettempdir()) / f"fuzz_trees_{seed}_{count}.{name}"
                keep.write_text(text)
                sys.exit(f"{how} differs for {keep}\n{text}\n{str(a)[:700]}\n{str(b)[:700]}")
        code = run(compiler, "run", path, SHARE_ALL="1", SHOW_CODE="1")[2]
        shared += "tree: true" in code
        failed += want[0] != 0
        count += 1
print(f"seed {seed}: {count} programs did the same, {shared} with calls that the cores share. {failed} stopped with a failure, {built} were built {enough}")
