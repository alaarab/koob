"""Random loops that count, with numbers so close to the largest or the smallest one that a single step more is too many.
Python works out what each has to print, or on which line it has to stop.
Usage: python3 tests/fuzz_counts.py COMPILER SEED SECONDS"""
import os, pathlib, random, subprocess, sys, tempfile
from enough import Enough
from fuzz_output import without_calls

compiler, seed, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
rnd = random.Random(seed)
MOST, LEAST, ROUNDS = 2**63 - 1, -2**63, 1000


class Stop(Exception):
    """Too large or too small on a line, or `break` or `continue`."""


def step():
    return rnd.choice([1, 1, 1, 2, 3, 7, 1000, 2**31, 2**48, 2**61, 0, -1, -1, -5, -2**40, -2**61])


def block(depth, loop):
    """Statements as tuples: what it is, and what it needs. `loop` is the number of the loop that they are in."""
    out = []
    for _ in range(rnd.randrange(1, 4)):
        kind = rnd.choice(["add"] * 5 + ["add by item", "keep", "back", "move"] + ["if"] * 3 * (depth > 0) + ["break", "continue"] * (depth < 2) + ["loop"] * (depth > 1))
        a, b = rnd.choice(["a", "b"]), rnd.choice(["a", "b"])
        if kind == "add":
            out.append((kind, a, b if rnd.random() < 0.15 else a, step()))
        elif kind == "if":
            out.append((kind, condition(loop), block(depth - 1, loop), block(depth - 1, loop) if rnd.random() < 0.4 else []))
        elif kind == "loop":
            out.append((kind, *counter(loop + 1), block(depth - 1, loop + 1)))
        else:
            out.append((kind, a, b))
    return out


def condition(loop):
    return rnd.choice([("item", rnd.randrange(4)), ("rest", rnd.randrange(loop + 1), rnd.randrange(2, 6)), ("small", rnd.choice("ab"), rnd.randrange(-5, 5))])


def counter(loop):
    """The number of the loop, where its counter starts, its end, what one round adds, where that is, and how it compares."""
    large = rnd.random() < 0.1 and not loop
    first = rnd.choice([0, 0, 0, 1, -3, MOST - 9, LEAST])
    many = rnd.choice([0, 1, 2, 3, 5, 9]) if loop or not large else rnd.choice([900, 2000])
    by = rnd.choice([1, 1, 1, 2, 3])
    end = first + many * by - rnd.randrange(by)
    return loop, first, max(LEAST, min(end, MOST)), by, rnd.choice(["for", "for", "first", "last", "takes back"]), rnd.choice(["<", "<", "<=", ">"])


def write(s, pad, out):
    put = lambda text: out.append(" " * pad + text)
    for x in s:
        kind = x[0]
        if kind == "add":
            _, a, b, by = x
            put(f"{a} += {by}" if a == b and by % 2 else f"{a} = {b} {'-' if by < 0 else '+'} {abs(by)}")
        elif kind == "add by item":
            put(f"{x[1]} += xs[{x[1]} & 3]")
        elif kind == "keep":
            put(f"kept = {x[1]}")
        elif kind == "back":
            put(f"{x[1]} = kept")
        elif kind == "move":
            put(f"{x[1]} = {x[2]}")
        elif kind in ("break", "continue"):
            put(f"if (xs[a & 3] > 2) {kind}")
        elif kind == "if":
            c = x[1]
            put("if (" + (f"xs[{c[1]}] > 1" if c[0] == "item" else f"i{c[1]} % {c[2]} == 1" if c[0] == "rest" else f"{c[1]} < {c[2]}") + ") {")
            write(x[2], pad + 2, out)
            if x[3]:
                put("} else {")
                write(x[3], pad + 2, out)
            put("}")
        else:
            _, n, first, end, by, where, less, body = x
            i, test = f"i{n}", f"{end} > i{n}" if less == ">" else f"i{n} {less} {end}"
            if where == "for":
                put(f"for (let {i} = {first}; {test}; {i} += {by}) {{")
            else:
                put(f"let {i} = {first}")
                put(f"while ({test}) {{")
            if where != "for":
                # Without this, a round that starts again at once may never end.
                put(f"  if (rounds >= {ROUNDS}) break")
                put("  rounds++")
            if where == "takes back":
                put(f"  const old{n} = {i}")
            if where in ("first", "takes back"):
                put(f"  {i} += {by}")
            write(body, pad + 2, out)
            if where == "takes back":
                put(f"  if (xs[{n % 4}] == 1) {i} = old{n}")
            if where == "last":
                put(f"  {i} += {by}")
            put("}")


class Run:
    """Does what the lines say, in Python."""

    def __init__(self, xs, a, b):
        self.v, self.xs, self.rounds, self.line = {"a": a, "b": b, "kept": 0}, xs, 0, 0
        self.high, self.low, self.steps = max(a, b), min(a, b), 0

    def set(self, name, n):
        if not LEAST <= n <= MOST:
            raise Stop("failure")
        self.v[name] = n
        if name in ("a", "b"):
            self.high, self.low = max(self.high, n), min(self.low, n)

    def block(self, s):
        # `self.line` is the number of the line before the next one.
        for x in s:
            self.line += 1
            kind, v = x[0], self.v
            self.steps += 1
            if self.steps > 20 * ROUNDS:
                raise Stop("long")
            if kind == "add":
                self.set(x[1], v[x[2]] + x[3])
            elif kind == "add by item":
                self.set(x[1], v[x[1]] + self.xs[v[x[1]] & 3])
            elif kind == "keep":
                v["kept"] = v[x[1]]
            elif kind == "back":
                self.set(x[1], v["kept"])
            elif kind == "move":
                self.set(x[1], v[x[2]])
            elif kind in ("break", "continue"):
                if self.xs[v["a"] & 3] > 2:
                    raise Stop(kind)
            elif kind == "if":
                at, c = self.line, x[1]
                n = self.xs[c[1]] > 1 if c[0] == "item" else rest(v[f"i{c[1]}"], c[2]) == 1 if c[0] == "rest" else v[c[1]] < c[2]
                if n:
                    self.block(x[2])
                elif x[3]:
                    self.line = at + lines(x[2]) + 1
                    self.block(x[3])
                self.line = at + lines([x]) - 1
            else:
                self.loop(x)

    def loop(self, x):
        _, n, first, end, by, where, less, body = x
        i, start = f"i{n}", self.line - 1
        self.v[i] = first
        head = start + (1 if where == "for" else 2)
        while self.v[i] <= end if less == "<=" else self.v[i] < end:
            self.line = head
            if where != "for":
                if self.rounds >= ROUNDS:
                    break
                self.rounds += 1
                self.line += 2
            old = self.v[i]
            if where == "takes back":
                self.line += 1
            if where in ("first", "takes back"):
                self.line += 1
                self.set(i, old + by)
            at = self.line
            try:
                self.block(body)
            except Stop as e:
                if str(e) == "break":
                    break
                if str(e) != "continue":
                    raise
                if where != "for":
                    continue
            self.line = at + lines(body)
            if where == "takes back":
                self.line += 1
                if self.xs[n % 4] == 1:
                    self.v[i] = old
            if where == "last":
                self.line += 1
                self.set(i, self.v[i] + by)
            if where == "for":
                self.line = head
                self.set(i, self.v[i] + by)
        self.line = start + lines([x])


def rest(a, b):
    return abs(a) % b * (1 if a >= 0 else -1)


def lines(s):
    out = []
    write(s, 0, out)
    return len(out)


def run(*cmd, failure=False):
    try:
        r = subprocess.run([str(c) for c in cmd], capture_output=True, text=True, timeout=30)
    except subprocess.TimeoutExpired:
        return "it doesn't end"
    if r.returncode != int(failure) or (r.stdout if failure else r.stderr):
        return f"exit {r.returncode}: {r.stdout}{r.stderr}"
    return (r.stderr if failure else r.stdout).strip()


def result(s, xs, a, b):
    r = Run(xs, a, b)
    r.line = len(TOP) + 4
    try:
        r.block(s)
        return f"{r.v['a']} {r.v['b']}", r
    except Stop as e:
        return str(e), r


def cases():
    while enough.more(programs=count, built=built):
        s, xs = [("loop", *counter(0), block(2, 0))], rnd.choice([[rnd.randrange(4) for _ in range(4)], [rnd.randrange(4)] * 4])
        a, b = rnd.choice([0, 0, 1, -4]), rnd.choice([0, 0, 5])
        said, r = result(s, xs, a, b)
        # Start so that the largest or the smallest number in between is at the limit, or just past it.
        if rnd.random() < 0.8 and said != "long":
            past = rnd.choice([0, 0, 0, 1, 1, 2, -1])
            by = MOST - r.high + past if rnd.random() < 0.5 else LEAST - r.low - past
            a, b = max(LEAST, min(MOST, a + by)), rnd.choice([b, max(LEAST, min(MOST, b + by))])
            said, r = result(s, xs, a, b)
        if said == "long":
            continue
        yield s, xs, a, b, said, r

    # Keep every random trial. If a short run needs more overflows, reach
    # one limit exactly on the penultimate round and cross it on the last.
    # Each extra case increases both counts. The reference checks that too.
    fixed = random.Random(32)
    while edge <= count / 4 or stopped <= count / 20:
        delta = fixed.choice([-1, 1]) * fixed.randrange(1, 100)
        rounds = fixed.randrange(2, 20)
        a = (MOST if delta > 0 else LEAST) - (rounds - 1) * delta
        s = [("loop", 0, 0, rounds, 1, fixed.choice(["for", "first", "last"]), "<", [("add", "a", "a", delta)])]
        xs = [0] * 4
        said, r = result(s, xs, a, 0)
        assert said == "failure" and (r.high == MOST or r.low == LEAST)
        yield s, xs, a, 0, said, r


TOP = ["function count(xs: int[]): string {"]
enough, count, built, stopped, edge = Enough(seconds, programs=60, built=3), 0, 0, 0, 0
with tempfile.TemporaryDirectory() as d:
    path = pathlib.Path(d) / f"p.{pathlib.Path(compiler).name}"
    # Inlining tick and then count exposes a write before the comparison.
    # Two rounds call tick three times. The overflow is *after* the loop.
    for op, start in [("+", MOST - 3), ("-", LEAST + 3)]:
        path.write_text(f"""function tick(ref a: int): int {{ a = a {op} 1; return 2 }}
function count(): int {{
  let a = {start}
  let i = 0
  while (i < tick(a)) i++
  return a {op} 1
}}
function main() uses Console {{ console.log(count()) }}
""")
        want = f"{path}:6: integer overflow, or division by zero"
        live = run(compiler, "run", path, failure=True)
        assert without_calls(live) == want, live
        assert not run(compiler, "build", path, "-o", f"{d}/built")
        native = run(f"{d}/built", failure=True)
        assert native == want, native
    for s, xs, a, b, said, r in cases():
        out = TOP + [f"  let a = {a}", f"  let b = {b}", "  let kept = 0", "  let rounds = 0"]
        write(s, 2, out)
        out += ["  return `${a} ${b}`", "}", f"function main() uses Console {{ console.log(count({xs})) }}"]
        path.write_text("\n".join(out) + "\n")
        want = f"{path}:{r.line}: integer overflow, or division by zero" if said == "failure" else said
        count, stopped, edge = count + 1, stopped + (said == "failure"), edge + (r.high >= MOST - 1 or r.low <= LEAST + 1)
        got = {"run": run(compiler, "run", path, failure=said == "failure")}
        if count % 20 == 1:
            built += 1
            got["built"] = run(compiler, "build", path, "-o", f"{d}/built") or run(f"{d}/built", failure=said == "failure")
        for how, text in got.items():
            # Only a live failure also reports the calls that led to it.
            if (without_calls(text) if how == "run" and said == "failure" else text) != want:
                keep = pathlib.Path(tempfile.gettempdir()) / f"fuzz_counts_{seed}_{count}.{pathlib.Path(compiler).name}"
                keep.write_text(path.read_text())
                sys.exit(f"{how} differs for {keep}\nexpected:\n{want}\n{how}:\n{text[-600:]}")
print(f"seed {seed}: {count} loops counted as in Python. {edge} came to the limit, {stopped} went past it, and {built} were also built with clang {enough}")
assert edge > count / 4 and stopped > count / 20
