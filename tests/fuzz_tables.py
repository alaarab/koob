"""Small lists of numbers that stay in one function, which the compiler keeps without a place on the heap. Random programs make
them, copy them, change one of the two, let them grow past any small size, make them again in each round, give them to
functions, hand them out, and use indexes that are sometimes wrong. The same program without the optimizer says what is right,
to the line of a failure. Some are built with checks for memory that is used after its time or never given back.
It fails if the compiler rarely finds such a list.
Usage: python3 tests/fuzz_tables.py COMPILER SEED SECONDS"""
import os, pathlib, random, re, subprocess, sys, tempfile
from enough import Enough
from fuzz_copies import checking
from fuzz_output import same

HEAD = """type P = { a: int, w: number, on: boolean }
type Box = { n: int, xs: int[], ps: P[] }
function sumInt(xs: int[]): int { let s = xs.length; for (const x of xs) s = (s * 31 + x) % 1000003; return s }
function sumP(xs: P[]): int { let s = xs.length; for (const x of xs) s = (s * 31 + x.a + int(x.w * 4) + (x.on ? 1 : 0)) % 1000003; return s }
function atInt(xs: int[], i: int): int { return xs[i] }
function bumpInt(ref xs: int[], i: int) { xs[i] = (xs[i] * 3 + 1) % 1009; if (xs.length < 90) xs.push(i) }
function keepInt(xs: int[]): int[] { return xs }
function againInt(xs: int[], n: int): int { let own = xs; if (own.length > 0) own[0] = n; return n > 0 ? againInt(own, n - 1) + sumInt(xs) : sumInt(own) }
function bumpP(ref xs: P[], i: int) { xs[i].a = (xs[i].a * 3 + 1) % 1009 }
"""


class Program:
    def __init__(self, rnd):
        self.rnd, self.count, self.lines = rnd, 0, []

    def put(self, depth, line):
        self.lines.append("  " * depth + line)

    def name(self, kind):
        self.count += 1
        return f"{kind}{self.count}"

    def index(self, v, ints):
        r = self.rnd.random()
        i = self.rnd.choice(ints + ["seen", str(self.rnd.randrange(20))])
        if r < 0.04:
            return i
        return f"{i} % {v}.length" if r < 0.9 else f"({i} & 3)"

    def value(self, t, ints, lists):
        r, i = self.rnd, self.rnd.choice(ints + ["seen"])
        if t == "P":
            return f"{{ a: {i} % 50, w: {r.randrange(9)}.5, on: {i} % 2 == 0 }}"
        some = [v for v, k in lists if k == "int"]
        if some and r.random() < 0.4:
            v = r.choice(some)
            return r.choice([f"{v}.length", f"sumInt({v})", f"againInt({v}, 2)", f"({v}.length > 2 ? {v}[{r.randrange(3)}] : 5)"])
        return f"({i} * {r.randrange(1, 9)} + {r.randrange(50)}) % 97"

    def make(self, t, ints, lists):
        r = self.rnd
        same_kind = [v for v, k in lists if k == t]
        if same_kind and r.random() < 0.45:
            v = r.choice(same_kind)
            return r.choice([v, v, v, f"{v}.slice(0)", f"{v}.map(x => x)"] + [f"keepInt({v})"] * (t == "int"))
        n = r.choice([0, 1, 3, 4, 4, 8, 16, 16, 17, 40])
        if t == "int" and r.random() < 0.3:
            return "[" + ", ".join(str(r.randrange(99)) for _ in range(n)) + "]"
        return "[" + ", ".join(self.value(t, ints, []) for _ in range(min(n, 16))) + "]"

    def block(self, depth, ints, lists, loop):
        r, lists = self.rnd, list(lists)
        for _ in range(r.randrange(2, 7)):
            t = r.choice(["int", "int", "P"])
            mine = [v for v, k in lists if k == t]
            what = r.random()
            if not mine or what < 0.16:
                v = self.name("v")
                self.put(depth, f"let {v}: {t}[] = {self.make(t, ints, lists)}")
                lists.append((v, t))
                continue
            v = r.choice(mine)
            i = self.index(v, ints)
            full = f"if ({v}.length > 0) "
            if what < 0.38:
                place = f"{v}[{i}]" + (".a" if t == "P" and r.random() < 0.6 else "")
                self.put(depth, full + (f"{place} = {self.value('int' if place.endswith('.a') else t, ints, lists)}" if r.random() < 0.6 or t == "P" and not place.endswith(".a") else f"{place} += {r.randrange(9)}"))
            elif what < 0.46:
                self.put(depth, f"{v} = {self.make(t, ints, lists)}")
            elif what < 0.56:
                self.put(depth, f"if ({v}.length < {r.choice([5, 20, 70, 300])}) {v}.push({self.value(t, ints, lists)})")
            elif what < 0.62:
                self.put(depth, full + r.choice([f"{v}.pop()", f"{v}.shift()", f"{v}.splice(0, 1)", f"{v}.reverse()"]))
            elif what < 0.68:
                self.put(depth, full + f"bump{'Int' if t == 'int' else 'P'}({v}, {i})")
            elif what < 0.73:
                o = r.choice(mine)
                self.put(depth, f"if ({v} == {o}) seen = (seen * 7 + 1) % 10007")
            elif what < 0.78:
                b = r.choice(["box = { n: box.n + 1, xs: %s, ps: box.ps }" if t == "int" else "box = { n: box.n, xs: box.xs, ps: %s }", "box.xs = %s" if t == "int" else "box.ps = %s"])
                self.put(depth, b % v)
            elif what < 0.82 and loop:
                self.put(depth, f"if (seen % 11 == {r.randrange(11)}) {r.choice(['break', 'continue'])}")
            elif what < 0.90 and depth < 4:
                k = self.name("k")
                n = r.choice([2, 4, 16, 16, 70])
                self.put(depth, f"for (let {k} = 0; {k} < {n if depth < 3 else 4}; {k}++) {{")
                self.block(depth + 1, ints + [k], lists, True)
                self.put(depth, "}")
            elif what < 0.95 and depth < 4:
                self.put(depth, f"if (seen % 3 == {r.randrange(3)}) {{")
                self.block(depth + 1, ints, lists, loop)
                self.put(depth, "} else {")
                self.block(depth + 1, ints, lists, loop)
                self.put(depth, "}")
            else:
                self.put(depth, f"for (const x of {v}) seen = (seen + {'x' if t == 'int' else 'x.a'}) % 10007")
        for v, t in lists:
            if r.random() < 0.6:
                self.put(depth, f"seen = (seen * 5 + sum{'Int' if t == 'int' else 'P'}({v})) % 10007")

    def text(self):
        r = self.rnd
        for f in range(3):
            self.put(0, f"function f{f}(n: int, given: int[]): int[] {{")
            self.put(1, "let seen = n")
            self.put(1, "let box: Box = { n: 0, xs: [1, 2], ps: [] }")
            self.block(1, ["n"], [], False)
            self.put(1, "return [seen, box.n, sumInt(box.xs), sumP(box.ps), sumInt(given)]")
            self.put(0, "}")
        self.put(0, "function main() uses Console {")
        self.put(1, "let rows: Box[] = []")
        xs = ", ".join(str(r.randrange(50)) for _ in range(r.choice([1, 8, 32, 65])))
        self.put(1, f"for (let i = 0; i < 3; i++) rows.push({{ n: i, xs: [i, {xs}], ps: [] }})")
        self.put(1, f"for (const row of rows) row.ps = row.xs.map(x => ({{ a: x, w: x * 0.25, on: x % 2 == 0 }}))")
        shared = r.choice([True, False])
        if shared:
            self.put(1, "const before = rows")
        self.put(1, f"for (const row of rows) row.xs = row.xs.filter(x => x > {r.randrange(50)})")
        self.put(1, "for (const row of rows) console.log(sumInt(row.xs))")
        if shared:
            self.put(1, "for (const row of before) console.log(sumInt(row.xs))")
        limit = r.choice([-1, 50, r.randrange(50)])
        self.put(1, f"for (const row of rows) row.ps = row.ps.filter(p => p.a > {limit})")
        self.put(1, "for (const row of rows) console.log(sumP(row.ps))")
        if shared:
            self.put(1, "for (const row of before) console.log(sumP(row.ps))")
        for f in range(3):
            self.put(1, f"for (let n = 0; n < 6; n++) console.log({f}, n, sumInt(f{f}(n, [n, 2, 3])), f{f}(n, []).length)")
        self.put(0, "}")
        return HEAD + "\n".join(self.lines) + "\n"


def run(*cmd, **env):
    return subprocess.run([str(c) for c in cmd], capture_output=True, text=True, timeout=60, env={**os.environ, **env})


def main():
    compiler, seed, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
    rnd = random.Random(seed)
    count = failed = built = with_places = places = 0
    invalid = ""
    with tempfile.TemporaryDirectory() as d:
        d = pathlib.Path(d)
        clang = None if sys.platform == "win32" else checking(d)
        enough = Enough(seconds, programs=30, failed=1, **({"built": 3} if clang else {}))
        path = d / f"main.{pathlib.Path(compiler).name}"
        while enough.more(programs=count, failed=failed, built=built):
            path.write_text(Program(rnd).text())
            want = run(compiler, "run", path, SKIP_OPTIMIZER="1")
            assert not re.search(r"\d+ errors?\n$", want.stdout + want.stderr), (path.read_text(), want.stdout + want.stderr)
            count += 1
            failed += want.returncode != 0
            shown = run(compiler, "run", path, SHOW_CODE="1")
            assert '"reuse"' in shown.stderr, "the filter never tries to reuse its list"
            n = shown.stderr.count("Stack {")
            places, with_places = places + n, with_places + (n > 0)
            ways = {"live": run(compiler, "run", path), "on several cores": run(compiler, "run", path, SHARE_ALL="1"),
                    "backwards": run(compiler, "run", path, SHARE_ALL=f"backwards{count}", MAX_CORES="4")}
            if clang and count % 6 == 1:
                out = run(compiler, "build", path, "-o", d / "built", CLANG=str(clang))
                assert out.returncode == 0, out
                ways["built"] = run(d / "built")
                built += 1
            for how, got in ways.items():
                if not same(want, got, how == "built"):
                    keep = pathlib.Path(tempfile.gettempdir()) / f"fuzz_tables_{seed}_{count}{path.suffix}"
                    keep.write_text(path.read_text())
                    sys.exit(f"{how} differs for {keep}\nwithout the optimizer:\n{want.returncode} {(want.stdout + want.stderr)[-500:]}\n{how}:\n{got.returncode} {(got.stdout + got.stderr)[-900:]}")
    print(f"seed {seed}: {count} programs with small lists did the same with the optimizer. {with_places} had {places} lists without a place on the heap, {failed} stopped with a failure, {built} ran with checked memory {enough}")
    assert with_places > count / 2, "the compiler rarely keeps a small list off the heap"
    assert failed < count * 0.8, "too many programs fail"


if __name__ == "__main__":
    main()
