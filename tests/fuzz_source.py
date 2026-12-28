"""Feeds broken and random source to the compiler. It has to answer each one, with an error that has
a line or with the results of the tests, and never crash or hang.

usage: fuzz_source.py COMPILER SEED SECONDS"""
import concurrent.futures, os, pathlib, random, re, subprocess, sys, tempfile, threading, time
from enough import Enough

compiler, seed, seconds = pathlib.Path(sys.argv[1]).resolve(), int(sys.argv[2]), float(sys.argv[3])
name = compiler.stem
root = pathlib.Path(__file__).parent.parent
rnd = random.Random(seed)

sources = [p.read_text() for d in ("tests", "examples") for p in sorted((root / d).rglob(f"*.{name}")) if "fails" not in p.parts]
sources += [c.split("\n=> ")[0] for c in (root / "tests/errors.txt").read_text().split("\n---\n")]
# Only cuts sources into pieces to put together again, so it doesn't have to be right.
pieces = [re.findall(r"\w+|\s+|[^\w\s]+", s) for s in sources]
words = sorted({w for p in pieces for w in p})
NASTY = ["`", "${", "}", "{", "\\", '"', "'", "/*", "*/", "//", "<", "</", "<a", ">", "<>", "</>", "=>", "...", "\n", "\r\n", "\0", "é", "😀", "\u2028", "\ufeff",
    "0x", "1e", "1e999", "9223372036854775808", "-", "&", "&#x110000;", "\\u{", "\\u{110000}", "\\x", "ref ", "match ", "in ", "of ", "type ", "type", "test", "test(", "function ", "[", "]", "(", ")", ";", ",", ".", "?", ":", "??"]
# What can be inside of itself, with what goes in the middle.
NESTS = [("(", "1", ")"), ("[", "", "]"), ("`${", "1", "}`"), ("<a>", "x", "</a>"), ("<a>{", "1", "}</a>"), ("-", "1", ""), ("!", "true", ""), ("1 + ", "1", ""), ("1 ** ", "1", ""),
    ("", "x", ".y"), ("", "x", "[0]"), ("", "f", "()"), ("{ a: ", "1", " }"), ("true ? 1 : ", "2", ""), ("x => ", "1", ""), ("() => { ", "", " }"), ("f(", "1", ")"), ("match (1) { _ => ", "1", " }"),
    ('"a" + ', '"b"', ""), ("[1].map(x => ", "x", ")[0]"), ("{ ...", "x", " }"), ("1 ?? ", "1", ""), ("true && ", "true", ""), ("[1].at(-", "1", ")"), ("[1].sort((a, b) => ", "1", ")[0]"),
    ("f<int>(", "1", ")"), ("f<", "1", ">(1)"), ("g(", "1", ")"), ("G.Some(", "1", ")"), ("h(() => ", "1", ")"), ("h(() => { return ", "1", " })"), ("i(1, x => ", "x", ")"), ("i(1, x => i(x, y => y) + ", "1", ")"), ("(x: int) => ", "1", "")]
BLOCKS = [("if (true) {", "}"), ("while (true) {", "}"), ("for (;;) {", "}"), ("for (const x of [1]) {", "}"), ("for (const of of of) {", "}"), ("for (const type of type) {", "}"), ("for (let test = 0; test <type; test++) {", "}"), ("for (let of = 0; of <of; of++) {", "}"), ("{", "}"), ("if (true) {} else ", "{}"), ("if (true) ", "return"), ("match (1) { _ => {", "} }")]


def nest():
    n = rnd.choice([3, 50, 99, 150, 1000, 20000])
    k = rnd.random()
    if k < 0.6:
        a, b, c = rnd.choice(NESTS)
        if rnd.random() < 0.2:
            return f"const TABLE: int[] = [{a * n}{b}{c * rnd.choice([0, n, n - 1])}]\n"
        # A part of it, so that some have no end.
        return f'enum G<T> {{ None, Some(T) }}\nfunction g<T>(x: T): T[] {{ return [x] }}\nfunction h<T>(f: () => T): T {{ return f() }}\nfunction i(x: int, f: (x: int) => int): int {{ return f(x) }}\nfunction f(x: int): int {{ return 1 }}\ntest("a", () => {{\n  const v = {a * n}{b}{c * rnd.choice([n, n, n, 0, n - 1])}\n}})\n'
    if k < 0.9:
        a, b = rnd.choice(BLOCKS)
        return f'test("a", () => {{\n{a * n}\n{b * n}\n}})\n'
    if k < 0.91:
        return "function f(row: int" + "[1]" * n + rnd.choice(["[", "[1", "[Bad", ""]) + ") {}\n"
    if k < 0.92:
        return f"type G<T> = {{ x: T }}\nfunction f(x: {'G<' * n}int{'>' * n}) {{}}\n"
    if k < 0.93:
        return f"function f(x: {'(x: int) => ' * n}int) {{}}\nfunction g(x: {'(x: ' * n}int{') => int' * n}) {{}}\n"
    if k < 0.94:
        return rnd.choice([f"type G<T> = {{ x: G<{'G<' * n}T{'>' * n}>[] }}\nfunction f(x: G<int>) {{}}\n", f"function f<{', '.join(f'T{i}' for i in range(n))}>(x: T0) {{}}\n", f"import {{ {'a, ' * n} }} from './main'\n"])
    if k < 0.96:
        return f"function f(x: int{'[]' * n}) {{}}\n"
    return f"function f(x: {'Record<int, ' * n}int{'>' * n}) {{}}\n"


def change(p):
    p = p[:]
    for _ in range(rnd.choice([1, 1, 1, 2, 3, 8])):
        i, j = rnd.randrange(len(p) + 1), rnd.randrange(len(p) + 1)
        near = min(len(p), i + rnd.randrange(1, 6))
        k = rnd.randrange(8)
        if k == 0:
            del p[i:near]
        elif k == 1:
            p.insert(i, rnd.choice(words))
        elif k == 2:
            p.insert(i, rnd.choice(NASTY))
        elif k == 3:
            p[i:near] = [rnd.choice(rnd.choice([words, NASTY]))]
        elif k == 4:
            p[j:j] = p[i:near]
        elif k == 5:
            other = rnd.choice(pieces)
            at = rnd.randrange(len(other) + 1)
            p[i:i] = other[at : at + rnd.randrange(1, 40)]
        elif k == 6 and i < len(p) and p[i]:
            at = rnd.randrange(len(p[i]))
            p[i] = p[i][:at] + p[i][at + 1 :]
        elif k == 7 and rnd.random() < 0.3:
            del p[i:]
    return "".join(p)


def make():
    k = rnd.random()
    if k < 0.8:
        return change(rnd.choice(pieces)).encode()
    if k < 0.9:
        return nest().encode()
    if k < 0.98:
        return "".join(rnd.choice(rnd.choice([words, NASTY, NASTY])) for _ in range(rnd.randrange(1, 60))).encode()
    return bytes(rnd.randrange(256) for _ in range(rnd.randrange(1, 60)))


def wrong(source, path, env):
    path.write_bytes(source)
    try:
        r = subprocess.run([compiler, "test", path, "--no-cache"], capture_output=True, timeout=20, env=env)
    except subprocess.TimeoutExpired:
        return "it hangs"
    out = (r.stdout + r.stderr).decode(errors="replace")
    if r.returncode not in (0, 1, 2) or "panicked" in out or "RUST_BACKTRACE" in out:
        return f"exit code {r.returncode}\n{out[-1500:]}"
    lines = source.count(b"\n") + 1
    for line in re.findall(rf"^{re.escape(str(path))}:(\d+): ", out, re.M):
        if not 1 <= int(line) <= lines:
            return f"line {line} of {lines}\n{out[-1500:]}"
    if "passed" not in out and not re.search(rf"{re.escape(path.name)}(:\d+)?: ", out):
        return f"no answer\n{out[-1500:]}"


lock, count = threading.Lock(), 0


def work(k):
    global count
    path = pathlib.Path(d) / f"{k}.{name}"
    while True:
        with lock:
            # Enough changes PIECE for each example. A concurrent exec needs
            # its own snapshot, even when the next example is ready already.
            if not enough.more(programs=count):
                return
            env = enough.env.copy()
            source = make()
            count += 1
            n = count
        why = wrong(source, path, env)
        if why:
            keep = pathlib.Path(tempfile.gettempdir()) / f"fuzz_source_{seed}_{n}.{name}"
            keep.write_bytes(source)
            return f"{keep}: {why}"


enough = Enough(seconds, programs=300, env=dict(os.environ))
with tempfile.TemporaryDirectory() as d, concurrent.futures.ThreadPoolExecutor(2) as pool:
    bad = [b for b in pool.map(work, range(2)) if b]
if bad:
    sys.exit("\n\n".join(bad))
print(f"seed {seed}: the compiler answered all of {count} broken or random programs {enough}")
