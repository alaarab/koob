"""After each random edit, the recordings that fail are the same with and without remembered results, and only those that
can reach the edit are played again.

usage: replay_cache.py COMPILER SEED SECONDS"""
import pathlib, random, re, subprocess, sys, tempfile, time

compiler, seed, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3]) if len(sys.argv) > 3 else 0
rng = random.Random(seed)
N = 12


def reached(calls, roots):
    found, todo = set(), list(roots)
    while todo:
        f = todo.pop()
        if f not in found:
            found.add(f)
            todo += calls[f]
    return found


def run(d, *flags):
    """The recordings that fail, and how many checks were remembered."""
    r = subprocess.run([compiler, "test", d, *flags], capture_output=True, text=True, timeout=30)
    out = r.stdout + r.stderr
    m = re.search(r"(\d+) failed, (\d+) passed, (\d+) cached", out)
    assert m, out
    failed = set(re.findall(r"FAIL \S*?(r\d+)\.play", out))
    assert len(failed) == int(m[1]), out
    return failed, int(m[2]), int(m[3])


class Game:
    def __init__(self):
        # Each function calls some of those before it. `score` and the like are only in recordings.
        self.add = [rng.randrange(10) for _ in range(N)]
        self.calls = [sorted(rng.sample(range(i), min(i, rng.randrange(3)))) for i in range(N)]
        self.limit, self.color, self.shape = 5, 1, "a: int, b: int"
        self.step, self.draw = rng.sample(range(N), 2)
        self.plays = []
        for k in range(8):
            f = rng.randrange(N)
            text = [f"expect f{f}(world) > {rng.randrange(-5, 15)}"]
            if rng.random() < .3:
                text.append(rng.choice(["expect LIMIT > 4", "expect world.near(2)", "draw", "expect size({ a: 1, b: 2 }) == 3", "expect `${{ a: 1, b: 2 }}` == \"{ a: 1, b: 2 }\""]))
            self.plays.append(text)

    def write(self, d):
        code = [f"const LIMIT = {self.limit}", f"type Box = {{ {self.shape} }}", "function size(b: Box): int { return b.a + b.b }",
                f"function near(w: int, n: int): boolean {{ return w % 7 > n }}",
                "function start(): int { return 1 }",
                f"function step(w: int, input: int): int {{ return (w + input + f{self.step}(w)) % 1000 }}",
                f"function draw(w: int) uses Canvas {{ clear({self.color} + f{self.draw}(w) * 0) }}"]
        for i in range(N):
            code.append(f"function f{i}(n: int): int {{ return (n + {self.add[i]}{''.join(f' + f{j}(n)' for j in self.calls[i])}) % 100 }}")
        rng.shuffle(code)
        (d / f"main.{pathlib.Path(compiler).stem}").write_text("\n".join(code) + "\n")
        (d / "replays").mkdir(exist_ok=True)
        for k, text in enumerate(self.plays):
            (d / f"replays/r{k}.play").write_text("input 1\n0.2\n" + "\n".join(text) + "\n")

    def reaches(self, k):
        """All that the result of a recording depends on. An edit can also bring back what was there before."""
        text = "\n".join(self.plays[k])
        roots = {self.step} | {int(f) for f in re.findall(r"\bf(\d+)\b", text)} | ({self.draw} if "draw" in text else set())
        return (k, *((f, self.add[f]) for f in sorted(reached(self.calls, roots))), "LIMIT" in text and self.limit,
                "draw" in text and self.color,
                # A record without a name can be of any type.
                self.shape)


start, games, edits, again = time.time(), 0, 0, 0
while games < 3 or time.time() - start < seconds:
    with tempfile.TemporaryDirectory() as d:
        d, g = pathlib.Path(d), Game()
        g.write(d)
        failed, _, _ = run(d)
        assert failed == run(d, "--no-cache")[0]
        good = {g.reaches(k) for k in range(8) if f"r{k}" not in failed}
        for _ in range(8):
            kind, i = rng.choice(["f", "f", "f", "limit", "color", "shape"]), rng.randrange(N)
            if kind == "f":
                g.add[i] += rng.randrange(1, 9)
            elif kind == "limit":
                g.limit = 9 - g.limit
            elif kind == "color":
                g.color += 1
            else:
                g.shape = ", ".join(reversed(g.shape.split(", ")))
            g.write(d)
            now, passed, cached = run(d)
            where = (seed, games, kind, i, g.plays, now, passed, cached, failed)
            assert now == run(d, "--no-cache")[0], where
            known = sum(g.reaches(k) in good for k in range(8))
            assert cached == known, (*where, known)
            good |= {g.reaches(k) for k in range(8) if f"r{k}" not in now}
            failed, edits, again = now, edits + 1, again + 8 - cached
        games += 1
print(f"seed {seed}: {edits} edits of {games} games, {again} of {edits * 8} recordings were played again, and none that failed was missed")
