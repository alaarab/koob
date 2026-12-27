"""Makes random programs and random edits, and checks after each edit that a cached run
reports the same failures as a run without the cache.

usage: fuzz_cache.py COMPILER SEED SECONDS"""
import pathlib, random, re, subprocess, sys, tempfile, time
from enough import Enough

compiler, seed, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
rng = random.Random(seed)
N, FILES, CONSTS = 40, 4, 6
ENDS = ["return ", "return; ", "return\n", ""]


def expr(i, clock, depth=0):
    """An expression for function i. It may call any function, itself included, with n - 1."""
    r = rng.random()
    if depth > 2 or r < 0.3:
        return rng.choice(["n", str(rng.randrange(10)), f"K{rng.randrange(CONSTS)}", "{ a: n, b: 1 }.a", "own(n)"])
    if r < 0.55:
        # Clock users may call anything, and the others only each other.
        j = rng.randrange(N) if clock else rng.randrange(N // 2)
        return f"f{j}(n - 1)"
    if r < 0.62 and clock:
        return "Date.now()"
    if r < 0.8:
        x, y = expr(i, clock, depth + 1), expr(i, clock, depth + 1)
        if rng.random() < 0.3:
            return f"pick([{x}], [{y}], n)[0]"
        if rng.random() < 0.3:
            # Which of several functions in one place is which has to stay clear.
            return f"apply(n, v => ({x} + v) % 1000) + apply(n, {'own' if rng.random() < 0.5 else f'v => ({y} + v) % 1000'})"
        return f'pick({x}, {y}, n)' if rng.random() < 0.7 else f'pick("a" + {x}, "", n).length'
    op = rng.choice(["+", "-", "*"])
    return f"({expr(i, clock, depth + 1)} {op} {expr(i, clock, depth + 1)}) % 1000"


def func(i):
    clock = i >= N // 2
    uses = " uses Clock" if clock else ""
    a, b = expr(i, clock), expr(i, clock)
    # What follows `return` on its line belongs to it, and what comes after a `;` or on the next line never runs.
    end = f"function up{i}(ref x: int) {{ x++ }}\nfunction end{i}(ref x: int) {{ {rng.choice(ENDS)}up{i}(x) }}\n"
    return end + f"function f{i}(n: int): int{uses} {{ if (n <= 0) return {rng.randrange(9)}; const a = {a}; let b = {b}; end{i}(b); return (a + b) % 1000 }}"


def test(i):
    fake = f"{{ Clock: {rng.randrange(5)} }}, " if i >= N // 2 else ""
    return f'test("t{i}", {fake}() => {{ expect(f{i}(4) % 2 == 0) }})'


def generic():
    """It is compiled for ints, strings and lists, and each has to notice a change."""
    return f"function pick<T>(a: T, b: T, n: int): T {{ return n % {rng.randrange(2, 5)} == {rng.randrange(2)} ? {rng.choice(['a : b', 'b : a', 'twice([a, b]) : a'])} }}"


def imported(k, own, files):
    """The imports that file `k` needs to see what the others define."""
    text, out = " ".join(own), ""
    for j, other in enumerate(files):
        names = [n for n in re.findall(r"^(?:function|const|type) (\w+)", "\n".join(other), re.M) if n != "own" and re.search(rf"\b{n}\b", text)]
        if j != k and names:
            out += f'import {{ {", ".join(names)} }} from "./m{j}"\n'
    return out + re.sub(r"^(?=function|const|type)", "export ", "\n".join(own), flags=re.M)


def failures(d, *flags):
    r = subprocess.run([compiler, "test", d, *flags], capture_output=True, text=True)
    m = re.search(r"(\d+) failed, (\d+) passed, (\d+) cached", r.stdout)
    assert m, r.stdout + r.stderr
    return set(re.findall(r"^FAIL (\S+)", r.stdout, re.M)), int(m[3])


# Both a function and a test infer P and call a specialization. Neither spells P.
# Reordering its fields changes the printed value. The independent test stays cached.
with tempfile.TemporaryDirectory() as d:
    path = pathlib.Path(d, f"points.{pathlib.Path(compiler).name}")
    body = """
function first<T>(x: T, y: T): T { return x }
function point(): string {
    const p = { a: first(1, 3), b: 2 }
    return String(p)
}
test("indirect", () => { expect(point()).toBe("{ a: 1, b: 2 }") })
test("direct", () => {
    const p = { a: first(1, 3), b: 2 }
    expect(String(p)).toBe("{ a: 1, b: 2 }")
})
test("plain", () => { expect(1 == 1) })
"""
    path.write_text("type P = { a: int, b: int }" + body)
    assert failures(d) == (set(), 0)
    assert failures(d) == (set(), 3)
    for changed in ("type P = { b: int, a: int }" + body,
                    "type P = { a: int, b: int }" + body.replace("return x", "return y")):
        path.write_text(changed)
        assert failures(d) == ({"indirect", "direct"}, 1)
        assert failures(d, "--no-cache")[0] == {"indirect", "direct"}


# The initializer has no type annotation. An edit to the inferred
# record can round a constant even though its source hasn't changed.
with tempfile.TemporaryDirectory() as d:
    path = pathlib.Path(d, f"constant.{pathlib.Path(compiler).name}")
    body = """
const POINT = { x: 9007199254740993 }
test("precision", () => { expect(POINT.x != 9007199254740992) })
test("plain", () => { expect(1 == 1) })
"""
    path.write_text("type P = { x: int }" + body)
    assert failures(d) == (set(), 0)
    assert failures(d) == (set(), 2)
    path.write_text("type P = { x: number }" + body)
    assert failures(d) == ({"precision"}, 1)
    assert failures(d, "--no-cache")[0] == {"precision"}


edits = reused = flips = 0
enough = Enough(seconds, edits=80)
while enough.more(edits=edits):
    with tempfile.TemporaryDirectory() as d:
        funcs, tests = [func(i) for i in range(N)], [test(i) for i in range(N)]
        consts = [rng.randrange(10) for _ in range(CONSTS)]
        home = [rng.randrange(FILES) for _ in range(N)]
        previous = None
        apply = "function apply(n: int, f: (n: int) => int): int { return f(n) }"
        pick, picks, owns = generic(), 0, [rng.randrange(9) for _ in range(FILES)]
        # With imports, each file has an `own` that only it sees.
        modules = rng.random() < 0.5
        for _ in range(40):
            files = []
            for k in range(FILES):
                own = [funcs[i] for i in range(N) if home[i] == k]
                own += [tests[i] for i in range(N) if i % FILES == k]
                own += [f"const K{i} = {v}" for i, v in enumerate(consts) if i % FILES == k]
                own += ["type P = { a: int, b: int }"] if k == 0 else []
                own += [pick, "function twice<T>(xs: T[]): T { return xs[xs.length - 1] }", apply] if k == picks else []
                own += [f"function own(n: int): int {{ return n + {owns[k]} }}"] if modules or k == 0 else []
                rng.shuffle(own)
                files.append(own)
            for k, own in enumerate(files):
                if modules:
                    own = [imported(k, own, files)]
                gap = "\n" * rng.randrange(1, 4)
                pathlib.Path(d, f"m{k}.{pathlib.Path(compiler).name}").write_text(gap.join(own) + " // end\n")
            got, cached = failures(d)
            want, _ = failures(d, "--no-cache")
            if got != want:
                keep = pathlib.Path(tempfile.mkdtemp(prefix="lang-fuzz-"))
                for f in pathlib.Path(d).iterdir():
                    (keep / f.name).write_bytes(f.read_bytes())
                sys.exit(f"seed {seed}, edit {edits}: cached {sorted(got)}, full {sorted(want)}, kept in {keep}")
            edits += 1
            reused += cached
            flips += previous is not None and previous != want
            previous = want
            i = rng.randrange(N)
            kind = rng.randrange(9)
            if kind == 0:
                funcs[i] = func(i)
            elif kind == 1:
                funcs[i] = re.sub(r"return \d", f"return {rng.randrange(9)}", funcs[i], count=1)
            elif kind == 2:
                tests[i] = test(i)
            elif kind == 3:
                consts[i % CONSTS] = rng.randrange(10)
            elif kind == 4:
                pick = generic()
                apply = f"function apply(n: int, f: (n: int) => int): int {{ return {rng.choice(['f(n)', 'f(f(n) % 5)', 'f(n + 1)'])} }}"
            elif kind == 5:
                picks = rng.randrange(FILES)
            elif kind == 8:
                funcs[i] = re.sub(r"(function end.*?\{ )(return[; \n]+)?(?=up)", lambda m: m[1] + rng.choice(ENDS), funcs[i], flags=re.S)
            elif kind == 6:
                owns[i % FILES] = rng.randrange(9)
            else:
                home[i] = rng.randrange(FILES)
print(f"seed {seed}: {edits} edits, no mismatch. {flips} edits changed which tests fail. {reused / edits:.0f} of {N} results reused on average {enough}")
