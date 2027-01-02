"""Random loops whose sums, fields and list lengths come close to the limits of an int, called with numbers that the
compiler can follow from the callers. Python works out each result, or the line of the first overflow."""
import os, pathlib, random, subprocess, sys, tempfile, time

compiler, seed, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3]) if len(sys.argv) > 3 else 0
MOST, LEAST = 2**63 - 1, -2**63
CASES = 60


class Overflow(Exception):
    pass


class Break(Exception):
    pass


class Continue(Exception):
    pass


def fits(n, line):
    if not LEAST <= n <= MOST:
        raise Overflow(line)
    return n


class Make:
    """One function at a time: its text, and the same in Python as nested functions of its variables."""

    def __init__(self, rnd, lines):
        self.rnd, self.lines, self.funcs, self.depth, self.names = rnd, lines, [], 0, 0

    def number(self):
        r = self.rnd
        big = r.choice([2**62, 2**61, 2**60, MOST // 7, MOST // 50, MOST // 200, MOST - r.randrange(9), 2**40])
        return r.choice([0, 1, 2, r.randrange(30), r.randrange(-30, 30), r.randrange(-30, 30), big, -big])

    def value(self, deep=0):
        """The text of an expression and a function from (variables, line) to its value."""
        r = self.rnd
        kind = r.randrange(10 if deep < 2 else 5)
        if kind == 0:
            n = self.number()
            return (f"({n})" if n < 0 else str(n)), lambda v, l: n
        if kind < 4:
            n = r.choice(self.ints)
            return n, lambda v, l: v[n]
        if kind == 4:
            at, field = r.choice([str(r.randrange(3)), *(f"{i} % items.length" for i in self.loops)]), r.choice("ab")
            return f"items[{at}].{field}", lambda v, l: v["items"][self.place(at, v)][field]
        x, f = self.value(deep + 1)
        if kind == 5:
            k = r.choice([1, 2, 7, 8, 100, 2**40])
            return f"({x} % {k})", lambda v, l: (lambda n: n % k if n >= 0 else -(-n % k))(f(v, l))
        if kind == 6:
            k = r.choice([2, 3, -1, 31, 1000])
            return f"({x} * {k})" if k > 0 else f"({x} * ({k}))", lambda v, l: fits(f(v, l) * k, l)
        y, g = self.value(deep + 1)
        if kind == 7:
            most = r.random() < .5
            return f"Math.{'max' if most else 'min'}({x}, {y})", lambda v, l: (max if most else min)(f(v, l), g(v, l))
        if kind == 8:
            return f"({x} - {y})", lambda v, l: fits(f(v, l) - g(v, l), l)
        return f"({x} + {y})", lambda v, l: fits(f(v, l) + g(v, l), l)

    @staticmethod
    def place(at, v):
        return int(at) if at.isdigit() else v[at.split()[0]] % len(v["items"])

    def line(self, text):
        self.lines.append("  " * (self.depth + 1) + text)
        return len(self.lines)

    def block(self, budget):
        self.depth += 1
        ints, body = len(self.ints), [self.statement(budget) for _ in range(self.rnd.randrange(1, 4))]
        del self.ints[ints:]
        self.depth -= 1
        return lambda v: [s(v) for s in body]

    def statement(self, budget, loop=False):
        r = self.rnd
        kind = 11 if loop else r.randrange(13)
        if kind < 3:
            s, (x, f), minus = r.choice(self.sums), self.value(), r.random() < .3
            l = self.line(f"{s} {'-' if minus else '+'}= {x}")

            def add(v):
                n = f(v, l)
                v[s] = fits(v[s] - n if minus else v[s] + n, l)
            return add
        if kind == 3:
            s, (x, f) = r.choice(self.sums), self.value()
            l = self.line(f"{s} = {x}")
            return lambda v: v.__setitem__(s, f(v, l))
        if kind < 6:
            at, field = r.choice([str(r.randrange(3)), *(f"{i} % items.length" for i in self.loops)]), r.choice("ab")
            (x, f), op = self.value(), r.choice(["+=", "-=", "="])
            l = self.line(f"items[{at}].{field} {op} {x}")

            def change(v):
                n, item = f(v, l), v["items"][self.place(at, v)]
                item[field] = n if op == "=" else fits(item[field] + (n if op == "+=" else -n), l)
            return change
        if kind == 6:
            (x, f), (y, g) = self.value(1), self.value(1)
            l = self.line(f"items.push({{ a: {x}, b: {y} }})")
            return lambda v: v["items"].append({"a": f(v, l), "b": g(v, l)})
        if kind == 7:
            s = r.choice(self.sums)
            l = self.line(f"{s} += items.length * {(k := r.choice([1, 3, MOST // 100]))}")
            return lambda v: v.__setitem__(s, fits(v[s] + fits(len(v["items"]) * k, l), l))
        if kind == 8 and self.funcs:
            name, count, call = r.choice(self.funcs)
            given = [self.value(1) for _ in range(count)]
            s = r.choice(self.sums)
            l = self.line(f"{s} += {name}({', '.join(x for x, _ in given)})")
            return lambda v: v.__setitem__(s, fits(v[s] + call([f(v, l) for _, f in given]), l))
        if kind < 10 or budget < 2:
            (x, f), (y, g) = self.value(1), self.value(1)
            op, test = r.choice([("<", lambda a, b: a < b), (">=", lambda a, b: a >= b), ("==", lambda a, b: a == b)])
            l = self.line(f"if ({x} {op} {y}) {{")
            leave = r.choice([None, None, "break", "continue"]) if self.loops else None
            if leave:
                self.depth += 1
                self.line(leave)
                self.depth -= 1

                def yes(v):
                    raise (Break if leave == "break" else Continue)
            else:
                yes = self.block(budget)
            no = None
            if r.random() < .4:
                self.line("} else {")
                no = self.block(budget)
            self.line("}")
            return lambda v: yes(v) if test(f(v, l), g(v, l)) else no and no(v)
        i, rounds, step = f"i{self.names}", r.randrange(1, min(budget, 9) + 1), r.choice([1, 1, 1, 2, 5])
        self.names += 1
        first = r.choice([0, 0, 1, 3])
        if r.random() < .4:
            return self.early(i, rounds, step, first, budget)
        # One that never runs says nothing about what the loop around it does.
        end = first + rounds * step if r.random() < .8 else first - r.randrange(1, 4)
        equal = r.random() < .2
        l = self.line(f"for (let {i} = {first}; {i} {'<=' if equal else '<'} {end}; {i} += {step}) {{")
        self.loops.append(i)
        self.ints.append(i)
        body = self.block(budget // rounds)
        self.ints.remove(i)
        self.loops.pop()
        self.line("}")

        def loop(v):
            v[i] = first
            while v[i] < end + equal:
                try:
                    body(v)
                except Continue:
                    pass
                except Break:
                    break
                v[i] = fits(v[i] + step, l)
        return loop

    def early(self, i, rounds, step, first, budget):
        """A loop that only a counter of its own ends, as its step or its condition can be from before it."""
        r = self.rnd
        kind, limit = r.choice(["step", "condition", "both", "neither"]), first + r.choice([-1, 1, 4, 30]) * step
        start = self.value(1) if r.random() < .3 else None
        l = self.line(f"let {i} = {start[0] + ' % 3' if start else first}")
        self.line(f"let c{i} = 0")
        if kind in ("step", "both"):
            self.line(f"const next{i} = {i} + {step}")
        if kind in ("condition", "both"):
            self.line(f"const on{i} = {i} < {limit}")
        self.line(f"while ({f'on{i}' if kind in ('condition', 'both') else f'{i} < {limit}'}) {{")
        self.depth += 1
        self.line(f"c{i} += 1")
        self.line(f"if (c{i} > {rounds}) break")
        self.line(f"{i} = next{i}" if kind in ("step", "both") else f"{i} += {step}")
        self.depth -= 1
        self.loops.append(f"c{i}")
        self.ints += [i, f"c{i}"]
        body = self.block(budget // rounds)
        del self.ints[-2:]
        self.loops.pop()
        self.line("}")

        def loop(v):
            n = start[1](v, l) if start else first
            v[i] = (n % 3 if n >= 0 else -(-n % 3)) if start else first
            v[f"c{i}"] = 0
            after, on = v[i] + step, v[i] < limit
            while on if kind in ("condition", "both") else v[i] < limit:
                v[f"c{i}"] += 1
                if v[f"c{i}"] > rounds:
                    break
                v[i] = after if kind in ("step", "both") else v[i] + step
                try:
                    body(v)
                except Continue:
                    pass
                except Break:
                    break
        return loop

    def function(self, name):
        r = self.rnd
        self.sums, self.loops = ["s0", "s1"], []
        params = [f"p{k}" for k in range(r.randrange(3))]
        self.ints = [*params, *self.sums]
        self.lines.append("type Item = { a: int, b: int }" if not self.funcs and name.endswith("_0") and "type Item = { a: int, b: int }" not in self.lines else "")
        self.lines.append(f"function {name}({', '.join(p + ': int' for p in params)}): int {{")
        starts = [self.number(), 0]
        for s, n in zip(self.sums, starts):
            self.line(f"let {s} = {n}")
        self.line("let items: Item[] = []")
        first = [(self.number(), r.randrange(100)) for _ in range(3)]
        for a, b in first:
            self.line(f"items.push({{ a: {a}, b: {b} }})")
        body = [self.statement(60, k == 1) for k in range(r.randrange(2, 6))]
        last = self.line("return s0 % 1000003 + s1 % 1000003 + items[0].a % 1000003 + items[items.length - 1].b % 1000003")
        self.lines.append("}")

        def rest(n):
            return n % 1000003 if n >= 0 else -(-n % 1000003)

        def call(given):
            v = dict(zip(params, given), s0=starts[0], s1=0, items=[{"a": a, "b": b} for a, b in first])
            for s in body:
                s(v)
            return rest(v["s0"]) + rest(v["s1"]) + rest(v["items"][0]["a"]) + rest(v["items"][-1]["b"])
        self.funcs.append((name, len(params), call))
        return params, call


def program(rnd):
    lines, calls, want = [], [], []
    for k in range(CASES):
        m = Make(rnd, lines)
        for j in range(rnd.randrange(1, 4)):
            params, call = m.function(f"f{k}_{j}")
        # The same function from several places, and from a loop.
        given = [[m.number() for _ in params] for _ in range(rnd.randrange(1, 4))]
        rounds = rnd.choice([0, 3, 9])
        calls.append((k, j, given, rounds))
        answers = []
        try:
            for g in given:
                answers.append(str(call(g)))
            for i in range(rounds):
                answers.append(str(call([i] * len(params))))
            want.append((answers, None))
        except Overflow as e:
            want.append((answers, e.args[0]))
    lines.append("function main() uses Console {")
    lines.append("  const which = parseInt(args()[0])")
    for k, j, given, rounds in calls:
        lines.append(f"  if (which == {k}) {{")
        for g in given:
            lines.append(f"    console.log(f{k}_{j}({', '.join(map(str, g))}))")
        if rounds:
            n = len(given[0])
            lines.append(f"    for (let i = 0; i < {rounds}; i++) console.log(f{k}_{j}({', '.join(['i'] * n)}))")
        lines.append("  }")
    lines.append("}")
    return "\n".join(lines) + "\n", want


# What was once proven wrongly: an argument, what it prints or the line of the overflow, and the program.
KNOWN = [
    (3000000000000000000, 4, '''function go(n: int): int {
  let sum = 0
  for (let i = 0; i < 4; i++) {
    sum += n
    for (let j = 5; j < 3; j++) sum += 1
  }
  return sum
}
function main() uses Console { console.log(go(parseInt(args()[0]))) }
'''),
    (1, "1", '''function go(from: int): int {
  let sum = 0
  for (let i = 0; i < 400; i++) {
    sum += i
    for (let j = from % 3 + 5; j < 2; j++) sum += 1
  }
  if (sum > 1000) return 1
  return 0
}
function main() uses Console { console.log(go(parseInt(args()[0]))) }
'''),
    (1, 4, '''function go(from: int): int {
  let sum = 0
  for (let i = 0; i < 4; i++) {
    sum += 3000000000000000000
    for (let j = from % 3 + 5; j < 2; j++) sum += 1
  }
  return sum
}
function main() uses Console { console.log(go(parseInt(args()[0]))) }
'''),
    (100, 15, '''function go(n: int): int {
  let sum = 0
  let at = 0
  for (let k = 0; k < 3; k++) {
    at = at % 3
    const next = at + 1
    let c = 0
    while (at < 10) {
      at = next
      sum += 18014398509481984
      c += 1
      if (c == n) break
    }
  }
  return sum + 5000000000000000000
}
function main() uses Console { console.log(go(parseInt(args()[0]))) }
'''),
    (1000, "1", '''function go(n: int): int {
  let sum = 0
  let at = 0
  for (let k = 0; k < 3; k++) {
    at = at % 3
    const next = at + 1
    let c = 0
    while (at < 10) {
      at = next
      sum += 1
      c += 1
      if (c == n) break
    }
  }
  if (sum > 1000) return 1
  return 0
}
function main() uses Console { console.log(go(parseInt(args()[0]))) }
'''),
    (1000, 9, '''type Unit = { hp: int }
function go(ref at: int, n: int): int {
  let units: Unit[] = []
  for (let k = 0; k < 3; k++) units.push({ hp: 0 })
  const next = at + 1
  let c = 0
  while (at < 10) {
    at = next
    units[c % 3].hp -= 36028797018963968
    c += 1
    if (c == n) break
  }
  return units[0].hp
}
function main() uses Console {
  const n = parseInt(args()[0])
  for (let i = 0; i < 3; i++) { let k = i
 console.log(go(k, n)) }
}
'''),
    (1000, 10, '''type Unit = { hp: int }
function go(ref at: int, n: int): int {
  let units: Unit[] = []
  for (let k = 0; k < 3; k++) units.push({ hp: 0 })
  const next = at + 1
  let c = 0
  const on = at < 10
  while (on) {
    at += 1
    units[c % 3].hp -= 36028797018963968
    c += 1
    if (c == n) break
  }
  return units[0].hp
}
function main() uses Console {
  const n = parseInt(args()[0])
  for (let i = 0; i < 3; i++) { let k = i
 console.log(go(k, n)) }
}
'''),
    (400, 16, '''function go(n: int): int {
  let sum = 0
  let at = 0
  let xs: int[] = []
  for (let k = 0; k < 3; k++) {
    at = at % 3
    const next = at + 1
    let c = 0
    while (at < 10) {
      at = next
      xs.push(c)
      c += 1
      if (c == n) break
    }
  }
  return xs.length * 100000000000000000
}
function main() uses Console { console.log(go(parseInt(args()[0]))) }
'''),
]

start, programs, failed = time.time(), 0, 0
with tempfile.TemporaryDirectory() as d:
    path, built = pathlib.Path(d) / f"bounds.{pathlib.Path(compiler).name}", pathlib.Path(d) / "built"
    env = {**os.environ, "XDG_CACHE_HOME": d}
    for arg, want, source in KNOWN:
        path.write_text(source)
        p = subprocess.run([compiler, "build", path, "-o", built], capture_output=True, text=True, env=env, timeout=120)
        assert p.returncode == 0, p.stdout + p.stderr
        for cmd in [built], [compiler, "run", path]:
            p = subprocess.run([*cmd, str(arg)], capture_output=True, text=True, env=env, timeout=20)
            right = p.returncode == 0 and p.stdout.split()[-1:] == [want] if isinstance(want, str) else p.returncode != 0 and f":{want}: integer overflow" in p.stderr + p.stdout
            assert right, (cmd[0], arg, want, p.stdout, p.stderr, source)
    while programs == 0 or time.time() - start < seconds:
        source, want = program(random.Random(seed * 1000 + programs))
        path.write_text(source)
        p = subprocess.run([compiler, "build", path, "-o", built], capture_output=True, text=True, env=env, timeout=120)
        assert p.returncode == 0, (seed, programs, p.stdout + p.stderr)
        for k, (answers, line) in enumerate(want):
            for cmd in [[built], [compiler, "run", path]] if k % 6 == 0 else [[built]]:
                p = subprocess.run([*cmd, str(k)], capture_output=True, text=True, env=env, timeout=20)
                where = (seed, programs, k, cmd[0], p.returncode, p.stdout, p.stderr, answers, line)
                assert p.stdout.split()[:len(answers)] == answers, where
                if line is None:
                    assert p.returncode == 0, where
                else:
                    assert p.returncode != 0 and f":{line}: integer overflow" in p.stderr + p.stdout, where
            failed += line is not None
        programs += 1
print(f"seed {seed}: {programs * CASES} functions near the limits of an int, {failed} with an overflow on the right line")
