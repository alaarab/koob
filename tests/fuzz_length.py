"""Random loops that fill lists, and then a read of the last item or of the first one that isn't there. The compiler
leaves out the check of a place where it knows how long a list is at least, so a wrong length shows as a missing error."""
import math, os, pathlib, random, subprocess, sys, tempfile, time
from concurrent.futures import ThreadPoolExecutor

compiler, seed, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3]) if len(sys.argv) > 3 else 0
CASES = 80


class Break(Exception):
    pass


class Continue(Exception):
    pass


class Full(Exception):
    """The loops do too much for a test."""


class Make:
    """The text of a function, and the same in Python as nested functions of its variables."""

    def __init__(self, rnd):
        self.rnd, self.lines, self.names, self.counters, self.free, self.work = rnd, [], 0, [], ["last"], 0
        # Most of them do little: where much can happen, the compiler doesn't know a length, and can't be wrong about it.
        self.plain = rnd.random() < .75

    def line(self, text):
        self.lines.append("  " * (len(self.counters) + 1) + text)

    def tick(self):
        self.work += 1
        if self.work > 20000:
            raise Full

    def test(self):
        """A condition that is true now and then."""
        r = self.rnd
        if self.plain and self.counters:
            a, k = self.counters[-1], r.randrange(8)
            return f"{a} == {k}", lambda v: v[a] == k
        a, k = r.choice([*self.counters, "n"]), r.randrange(6)
        return r.choice([(f"{a} == {k}", lambda v: v[a] == k), (f"{a} % 3 == {k % 3}", lambda v: math.fmod(v[a], 3) == k % 3),
                         (f"{a} < {k}", lambda v: v[a] < k), (f"{a} >= 0", lambda v: v[a] >= 0), ("n < 0", lambda v: False)])

    def block(self, deep, least=1):
        body = [self.statement(deep) for _ in range(self.rnd.randrange(least, 4))]
        return lambda v: [s(v) for s in body]

    def push(self):
        xs, x = self.rnd.choice(["grid", "grid", "grid", "grid" if self.plain else "side"]), self.rnd.choice([*self.counters, "1"])
        self.line(f"{xs}.push({x})")
        return lambda v: v[xs].append(int(x) if x == "1" else v[x])

    def statement(self, deep):
        r = self.rnd
        kind = r.choice([0, 0, 0, 0, 7, 12, 12, 12, 15]) if self.plain else r.randrange(20)
        if kind < 7 or not self.counters and kind < 9:
            return self.push()
        if kind < 12 and deep < 3:
            return self.loop(deep)
        if kind < 15 and deep < 4:
            text, test = self.test()
            self.line(f"if ({text}) {{")
            leave = r.choice([None, "break", "continue"] if self.plain else [None, None, None, "break", "continue"]) if self.counters else None
            if leave:
                self.line(leave)
                yes = None
            else:
                yes = self.block(deep + 1)
            no = None
            if r.random() < .5:
                self.line("} else {")
                no = self.block(deep + 1)
            self.line("}")

            def choose(v):
                if not test(v):
                    return no and no(v)
                if leave:
                    raise (Break if leave == "break" else Continue)
                yes(v)
            return choose
        if kind == 15:
            self.line("if (grid.length > 0) grid.pop()")
            return lambda v: v["grid"].pop() if v["grid"] else None
        if kind == 16:
            what = r.choice(["[]", "[1, 2, 3]", "old", "side"])
            self.line(f"grid = {what}")
            return lambda v: v.__setitem__("grid", list(v[what]) if what in v else [1, 2, 3] if what != "[]" else [])
        if kind == 17:
            self.line("old = grid")
            return lambda v: v.__setitem__("old", list(v["grid"]))
        if kind == 18:
            self.line("add(grid, n)")

            def add(v):
                if v["n"] % 2 == 0:
                    v["grid"].append(7)
            return add
        # What a counter starts from or goes up by can be left from before.
        a = r.choice(self.free)
        k = r.randrange(40)
        self.line(f"{a} = {k}")
        return lambda v: v.__setitem__(a, k)

    def loop(self, deep):
        r = self.rnd
        plain = self.plain and r.random() < .9
        i = f"i{self.names}"
        self.names += 1
        first, rounds, step = r.choice([0, 0, 0, 1, 3, -2]), r.choice([1, 2, 3, 5, 8, 20]), r.choice([1, 1, 1, 2, 3])
        end = first + rounds * step - r.choice([0, 0, 1]) if r.random() < .85 else first - r.randrange(3)
        equal = r.random() < .2
        start = None if plain else r.choice([None] * 5 + ["last", "n % 4", "grid.length"])
        limit = None if plain else r.choice([None] * 6 + ["last", "grid.length", "end"])
        kind = r.choice(["for"] * 6 + ["while"] * 4 + ["stale", "stale", "twice", "maybe", "larger"])
        at = {"last": lambda v: v["last"], "n % 4": lambda v: v["n"] % 4, "grid.length": lambda v: len(v["grid"]), "end": lambda v: v["end" + i]}
        if limit == "end":
            self.line(f"let end{i} = {end}")
        if kind == "stale":
            far = r.choice([5, 40, 300])
            self.line(f"let {i} = {far}")
            self.line(f"const next{i} = {i} + {step}")
            self.line(f"{i} = {start or first}")
        bound = {None: str(end), "end": f"end{i}"}.get(limit, limit)
        head = f"{i} {'<=' if equal else '<'} {bound}"
        if kind == "for":
            self.line(f"for (let {i} = {start or first}; {head}; {i} += {step}) {{")
        else:
            if kind != "stale":
                self.line(f"let {i} = {start or first}")
            self.line(f"while ({head}) {{")
        self.counters.append(i)
        # Each loop ends, also where its step isn't what it seems.
        ends = limit == "grid.length"
        if ends:
            self.line("turns++")
            self.line("if (turns > 50) break")
        if limit == "end" and r.random() < .6:
            self.line(f"end{i} -= 1")
            lower = 1
        else:
            lower = 0
        text, test = self.test()
        if kind != "for":
            self.line({"stale": f"{i} = next{i}", "while": f"{i} += {step}", "twice": f"{i} += {step}\n{i} += 1", "maybe": f"{i} += {step}\nif ({text}) {i} += 2",
                       "larger": f"{i} += {step} + n % 3"}[kind])
        body = self.block(deep + 1)
        self.counters.pop()
        self.line("}")

        def run(v):
            v["end" + i] = end
            after = far + step if kind == "stale" else None
            v[i] = at[start](v) if start else first
            while v[i] < (at[limit](v) if limit else end) + equal:
                self.tick()
                if ends:
                    v["turns"] += 1
                    if v["turns"] > 50:
                        break
                v["end" + i] -= lower
                if kind == "stale":
                    v[i] = after
                elif kind != "for":
                    v[i] += step + (1 if kind == "twice" else v["n"] % 3 if kind == "larger" else 0)
                    if kind == "maybe" and test(v):
                        v[i] += 2
                try:
                    body(v)
                except Continue:
                    pass
                except Break:
                    break
                if kind == "for":
                    v[i] += step
        return run


def function(rnd, name):
    while True:
        m = Make(rnd)
        before = rnd.choice([0, 0, 1, 4])
        for _ in range(before):
            m.line("grid.push(9)")
        body = [m.loop(0), *(m.statement(0) for _ in range(rnd.randrange(2 if m.plain else 3)))]
        n, v = rnd.randrange(8), {}
        v = {"n": n, "last": 0, "turns": 0, "grid": [9] * before, "side": [], "old": []}
        try:
            for s in body:
                s(v)
        except Full:
            continue
        grid = v["grid"]
        long = len(grid)
        # The place stays below a number that the compiler knows, and that the list may not reach.
        most = max(1, long + rnd.choice([0, 0, 1, 1, 1, 2, 3] if m.plain else [0, 1, 1, 2, 5, 30, 300]))
        places = {k for k in [long - 1, long, rnd.randrange(most)] if 0 <= k < most}
        asks = [(n, k, str(grid[k]) if k < long else None) for k in sorted(places)]
        # Read it after the loops, or in one more, where the compiler looks at it twice.
        read = rnd.choice(["return grid[k % {0}]", "let t = 0\n  for (let j = 0; j < 3; j++) t += grid[k % {0}]\n  return int(t / 3)"]).format(most)
        text = "\n".join([f"function {name}(n: int, k: int): int {{", "  let grid: int[] = []", "  let side: int[] = []", "  let old: int[] = []",
                          "  let last = 0", "  let turns = 0", *m.lines, "  if (k < 0) return turns + last + side.length + old.length", "  " + read, "}"])
        return text, asks


start, programs, asked, missing = time.time(), 0, 0, 0
with tempfile.TemporaryDirectory() as d, ThreadPoolExecutor(4) as pool:
    path, built = pathlib.Path(d) / f"length.{pathlib.Path(compiler).name}", pathlib.Path(d) / "built"
    env = {**os.environ, "XDG_CACHE_HOME": d}
    while programs == 0 or time.time() - start < seconds:
        rnd = random.Random(seed * 1000 + programs)
        made = [function(rnd, f"f{k}") for k in range(CASES)]
        source = "\n".join(["function add(ref xs: int[], n: int) { if (n % 2 == 0) xs.push(7) }", *(text for text, _ in made), "function main() uses Console {",
                            "  const which = parseInt(args()[0])", "  const n = parseInt(args()[1])", "  const k = parseInt(args()[2])",
                            *(f"  if (which == {k}) console.log(f{k}(n, k))" for k in range(CASES)), "}", ""])
        path.write_text(source)
        p = subprocess.run([compiler, "build", path, "-o", built], capture_output=True, text=True, env=env, timeout=120)
        assert p.returncode == 0, p.stdout + p.stderr + source

        def ask(job):
            k, (n, place, want) = job
            p = subprocess.run([built, str(k), str(n), str(place)], capture_output=True, text=True, env=env, timeout=20)
            right = p.stdout.split() == [want] and p.returncode == 0 if want else p.returncode != 0 and f"there is no item {place} in a list" in p.stderr + p.stdout
            assert right, f"seed {seed}, program {programs}: {k} {n} {place} should give {want or 'an error'}\n{p.stdout}{p.stderr}\n{made[k][0]}"
            return want is None
        found = list(pool.map(ask, [(k, a) for k in range(CASES) for a in made[k][1]]))
        asked, missing, programs = asked + len(found), missing + sum(found), programs + 1
print(f"seed {seed}: {programs} programs, {asked} items read, {missing} of them not there and reported")
