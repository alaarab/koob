"""Random small choices in a loop, such as `n % 2 == 0 ? n / 2 : 3 * n + 1`, with numbers where they just fit or just fail.
Executables and `run` check the range of the number first and leave the other checks out. Python knows the results.
Usage: python3 tests/fuzz_choices.py COMPILER SEED SECONDS"""
import os, pathlib, random, subprocess, sys, tempfile
from concurrent.futures import ThreadPoolExecutor
from enough import Enough

compiler, seed, seconds = pathlib.Path(sys.argv[1]).resolve(), int(sys.argv[2]), float(sys.argv[3])
rnd = random.Random(seed)
MOST, LEAST = 2**63 - 1, -2**63


class Fails(Exception):
    pass


def number():
    return rnd.choice([1, 1, 2, 3, 5, 7, 10, 1000, 2**31, 2**33, 2**40, 2**61, MOST, MOST - 1, 0, -1, -2, -3, -2**40, LEAST + 1])


def expr(depth):
    """A tuple of what it is and its parts. A list notes the numbers of `n` near which it fails."""
    kind = rnd.choice(["n", "n", "y", "int"]) if depth == 0 else rnd.choice(["+", "+", "-", "*", "*", "turned", "half", "n"])
    if kind in "ny":
        return kind,
    if kind == "int":
        return kind, number()
    return kind, expr(depth - 1), number()


def text(e):
    kind = e[0]
    if kind in "ny":
        return kind
    if kind == "int":
        return f"({e[1]})"
    if kind == "half":
        return f"Math.trunc({text(e[1])} / 2)"
    if kind == "turned":
        return f"({e[2]} + {text(e[1])})"
    return f"({text(e[1])} {kind} ({e[2]}))"


def value(e, n, y):
    kind = e[0]
    if kind in "ny":
        return n if kind == "n" else y
    if kind == "int":
        return e[1]
    a, b = value(e[1], n, y), e[2]
    if kind == "half":
        return abs(a) // 2 * (1 if a >= 0 else -1)
    r = a - b if kind == "-" else a * b if kind == "*" else a + b
    if not LEAST <= r <= MOST:
        raise Fails
    return r


def tested(c, n):
    kind, by = c
    return (abs(n) % by == 0) if kind == "rest" else n < by


class Choice:
    def __init__(self, k):
        self.k, self.c = k, rnd.choice([("rest", rnd.choice([2, 2, 3])), ("less", number())])
        # What each side writes: `n` for sure, and maybe `y`, before or after it.
        self.sides = [[(v, expr(rnd.randrange(4))) for v in rnd.choice(["n", "n", "ny", "yn", ""])] for _ in range(2)]

    def write(self):
        c = f"n % {self.c[1]} == 0" if self.c[0] == "rest" else f"n < {self.c[1]}"
        sides = ["{ " + "; ".join(f"{v} = {text(e)}" for v, e in side) + " }" for side in self.sides]
        # Each side has a line of its own.
        return f"function f{self.k}(from: int, other: int, rounds: int): string {{\n  let n = from\n  let y = other\n  for (let i = 0; i < rounds; i++) {{\n    if ({c})\n      {sides[0]}\n    else\n      {sides[1]}\n  }}\n  return `${{n}} ${{y}}`\n}}\n"

    def run(self, n, y, rounds):
        for _ in range(rounds):
            side = 0 if tested(self.c, n) else 1
            v = {"n": n, "y": y}
            try:
                for name, e in self.sides[side]:
                    v[name] = value(e, v["n"], v["y"])
            except Fails:
                return side
            n, y = v["n"], v["y"]
        return f"{n} {y}"

    def edges(self):
        """Numbers for `n` where the result of a side changes from fine to a failure, found by halving."""
        all_ = [LEAST, MOST, 0, 1, -1, 2]
        for want in (0, 1):
            fine = lambda n: self.run(n, 1, 1) not in (0, 1)
            for good, bad in ((0, MOST), (1, MOST - 1), (0, LEAST), (1, LEAST + 1)):
                # Steps of 6 stay on the same side of `n % 2` and `n % 3`.
                good += 6 * rnd.randrange(3) + want
                bad = good + (bad - good) // 6 * 6
                if fine(good) and not fine(bad):
                    while abs(good - bad) > 6:
                        half = good + (bad - good) // 12 * 6
                        good, bad = (half, bad) if fine(half) else (good, half)
                    all_ += [good, bad]
        return [n for n in all_ if LEAST <= n <= MOST]


enough, programs, count, failures = Enough(seconds, programs=3), 0, 0, 0
with tempfile.TemporaryDirectory() as d, ThreadPoolExecutor(os.cpu_count()) as pool:
    path, exe = pathlib.Path(d) / f"p.{compiler.name}", pathlib.Path(d) / "built"
    # The slow path must check only the chosen side, in order. A second
    # operation can overflow even when the multiplication just fits.
    path.write_text("""function main() uses Console {
  let n = parseInt(args()[0])
  const left = args()[1] == "left"
  for (let i = 0; i < parseInt(args()[2]); i++) {
    if (left) {
      n = 3 * n
      n += 5
    } else {
      n -= 1
      n = n * 2
    }
  }
  console.log(n)
}
""")
    subprocess.run([compiler, "build", path, "-o", exe], check=True, timeout=60)
    for side in ("left", "right"):
        for edge in (LEAST, LEAST // 2, LEAST // 3, (MOST - 5) // 3, MOST // 3, MOST // 2, MOST):
            for start in range(max(LEAST, edge - 2), min(MOST, edge + 2) + 1):
                x = start * 3 if side == "left" else start - 1
                y = x + 5 if side == "left" else x * 2
                line = 6 if side == "left" else 9
                bad = line if not LEAST <= x <= MOST else line + 1 if not LEAST <= y <= MOST else None
                want = f"{path}:{bad}: integer overflow, or division by zero" if bad else str(y)
                for way in ([exe], [compiler, "run", path]):
                    r = subprocess.run([*way, str(start), side, "1"], capture_output=True, text=True, timeout=30)
                    assert r.returncode == int(bool(bad)) and (r.stdout + r.stderr).splitlines()[:1] == [want], (way, side, start, want, r)
    while enough.more(programs=programs):
        choices = [Choice(k) for k in range(40)]
        code, first = "", []
        for c in choices:
            first.append(code.count("\n") + 1)
            code += c.write()
        code += "function main() uses Console {\n  const at = args().map(a => parseInt(a))\n  console.log(match (at[0]) {\n"
        code += "".join(f"    {k} => f{k}(at[1], at[2], at[3]),\n" for k in range(len(choices))) + '    _ => ""\n  })\n}\n'
        path.write_text(code)
        made = subprocess.run([compiler, "build", path, "-o", exe], capture_output=True, text=True)
        assert made.returncode == 0, made.stdout[-600:] + made.stderr[-600:]
        programs += 1
        calls = []
        for c in choices:
            edges = c.edges()
            for n in rnd.sample(edges, min(8, len(edges))):
                calls.append((c, n, rnd.choice([0, 1, MOST, LEAST]), rnd.choice([1, 1, 2, 9])))
        ways = {"built": [exe], "live": [compiler, "run", path]}
        calls = [(way, *c) for c in calls for way in ways]
        outputs = pool.map(lambda c: subprocess.run([*ways[c[0]], *map(str, (c[1].k, *c[2:]))], capture_output=True, text=True, timeout=30), calls)
        for (way, c, n, y, rounds), r in zip(calls, outputs):
            want = c.run(n, y, rounds)
            if want in (0, 1):
                failures += 1
                want = f"{path}:{first[c.k] + 5 + 2 * want}: integer overflow, or division by zero"
            count += 1
            if (r.stdout + r.stderr).splitlines()[:1] != [want]:
                keep = pathlib.Path(tempfile.gettempdir()) / f"fuzz_choices_{seed}_{programs}.{compiler.name}"
                keep.write_text(code)
                sys.exit(f"{keep} {way} with {c.k} {n} {y} {rounds}\n{c.write()}expected:\n{want}\nbut it was:\n{(r.stdout + r.stderr)[-600:]}")
print(f"seed {seed}: {count} calls of {programs * 40} choices did as in Python, and {failures} of them failed on the right line {enough}")
assert failures > count / 10
