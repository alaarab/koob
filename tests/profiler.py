"""Where time goes after small functions are copied into their caller. usage: profiler.py COMPILER"""
import os, pathlib, platform, re, subprocess, sys, tempfile

compiler = pathlib.Path(sys.argv[1]).resolve()
name = compiler.stem


def run(*args, code=0, cores=None):
    p = subprocess.run([compiler, *args], capture_output=True, text=True, timeout=120, cwd=folder,
                       env={**os.environ, "CHECK_PROFILE": "1", **({"MAX_CORES": str(cores)} if cores else {})})
    assert p.returncode == code, (args, p.returncode, p.stdout, p.stderr)
    return p.stdout, p.stderr


def samples(text):
    header = re.search(r"(\d+\.\d+) s, ([\d,]+) samples", text)
    assert header, text
    return int(header[2].replace(",", ""))


def profile(n, least, *more, **how):
    """The output of the program in the folder, its profile, and how many samples that has. It gets more to do until these are enough for
    the limits below: a share of a half is less than three points off, most of the time, if there are 300. Some systems take 100 a second."""
    while True:
        out, report = run("run", "--profile", ".", str(n), *more, **how)
        count = samples(report)
        if count >= least:
            return out, report, count
        n *= min(least * 5 // 4 // max(count, 1) + 1, 8)


# Programs whose time is on the lines that end with `// hot`, and that once showed others. One with a line that ends with `// once` has
# loops that begin with an `if` on a variable, which has no place of its own. So it only has to show nothing on the wrong lines.
LEAVE = """function leave(d: int, s: string, u: string): int {
  if (d == 0) return s == u ? 1 : 0
  const r = leave(d - 1, s, u)
  return (s == u ? 1 : 0) + r
}
"""
MAIN = """function main() uses Console {
  const n = parseInt(args()[0])
  const u = args()[0]
  const v = u + "x"
  let xs: int[] = []
  for (let i = 0; i < 300; i++) xs.push(i * 7919 % 1000)
  let t = 0
"""
LISTS = """function main() uses Console {
  const n = parseInt(args()[0])
  let a = [[n], [1]]
  let b = [[n], [2]]
"""
VARIABLES = range(24)
PLACES = {
    "a repeated push inside an inlined call": (5000000, """function fill(n: int): int {
  let a: int[] = []
  for (let i = 0; i < n; i++) { // hot
    a.push(i); if (a.length > 99) a = [] // hot
  }
  return a.length
}
function main() uses Console { console.log(fill(parseInt(args()[0]))) }
"""),
    "a loop starts by counting who holds a list": (1000000, LISTS + """  let k = n
  const cold = n * 3 % 7
  while (true) { // hot
    const c = a // hot
    a = b // hot
    b = c // hot
    k-- // hot
    if (k == 0) break // hot
  }
  console.log(a, cold)
}
"""),
    "the same for a struct with many of them": (1000000, """type P = { a: string, b: string, c: string, d: string, e: int[], f: int[], g: int[] }
function main() uses Console {
  const n = parseInt(args()[0])
  const s = args()[0]
  let ps: P[] = []
  for (let i = 0; i < 8; i++) ps.push({ a: s + "1", b: s + "2", c: s + "3", d: s + "4", e: [n], f: [n], g: [n] })
  let p = ps[1]
  let q = ps[2]
  let k = 0
  const cold = n * 3 % 7
  while (true) { // hot
    const o = p // hot
    p = q // hot
    q = o // hot
    if (k == n) break // hot
    k++ // hot
  }
  console.log(p.a, k, cold)
}
"""),
    "a loop starts with an `if` on a variable from before it": (1000000, LISTS + """  const flag = n > 5 // once
  let k = n
  while (true) { // hot
    const c = a // hot
    a = b // hot
    b = c // hot
    if (flag) { // hot
      k-- // hot
      if (k == 0) break // hot
    }
  }
  console.log(a, flag)
}
"""),
    "a loop writes to an item whose address was found before it": (1000000, """type P = { x: int, y: int }
""" + LISTS + """  let ps: P[] = [{ x: n, y: 0 }]
  ps[0].y = n
  let k = n
  while (true) { // hot
    k-- // hot
    ps[0].x = k // hot
    const c = a // hot
    a = b // hot
    b = c // hot
    if (k == 0) break // hot
  }
  console.log(a, ps)
}
"""),
    "after an `if` that is rarely true": (1000000, LISTS + """  let odd = 0
  for (let k = 0; k < n; k++) { // hot
    if (k % 1000 == 999) { // hot
      odd = (odd * 31 + k) % 1000003
    }
    const c = a // hot
    a = b // hot
    b = c // hot
  }
  console.log(a, odd)
}
"""),
    "a short text that grows, and a line for each hundredth round": (4000000, """function work(n: int): int {
  let x = 1
  let s = "abc"
  let cold = 0
  for (let k = 0; k < 9; k++) {
    cold += k * x
  }
  for (let i = 0; i < n; i++) { // hot
    if (i % 100 == 99) { // hot
      cold += 1
    } else {
      s = s + "d"; if (s.length > 50) s = "abc" // hot
    }
  }
  if (s.length == 12345) cold += 1
  return x + cold
}
function main() uses Console { console.log(work(parseInt(args()[0]))) }
"""),
    "a computed comparison uses the line of sort": (30000, """function main() uses Console {
  const n = parseInt(args()[0])
  let xs: int[] = []
  for (let q = 0; q < 60; q++) xs.push(q)
  for (let i = 0; i < n; i++) { // hot
    xs.sort((a, b) => (a * 7 + i) % 61 - (b * 7 + i) % 61) // hot
  }
  console.log(xs)
}
"""),
    # Calls that ended leave their return addresses on the stack, where a later one has room that it hasn't used yet.
    "a sort after deep calls": (2000, LEAVE + MAIN + """  for (let k = 0; k < n; k++) {
    t += leave(20, u, v)
    t += xs.sortBy(x => x)[0] // hot
  }
  console.log(t)
}
"""),
    "the same in a function with many variables": (1000, LEAVE + "".join(["""function wide(xs: int[], n: int): int {
  let t = 0
  if (n < 0) return wide(xs, n + 1)
""", *(f"  const a{i} = n * {i + 3} ^ {i}\n" for i in VARIABLES), """  for (let k = 0; k < 3; k++) {
    t += xs.sortBy(x => x)[0] // hot
""", *(f"    t += a{i} & k\n" for i in VARIABLES), "  }\n  return t\n}\n"]) + MAIN + """  for (let k = 0; k < n; k++) {
    t += leave(20, u, v)
    t += wide(xs, k)
  }
  console.log(t)
}
"""),
}


# Letting go of a list has no line. It takes 42 % in the first of these with x86-64, and other processors can need longer for it.
# The lowest share on the right lines was 49.2 % with x86-64, and with arm64 46.1 % on Linux and 41.5 % on a Mac (GitHub run 51996512146).
# With 300 samples, three standard errors are less than 9 points. An older mistake, a wrong name, was 24 points off, and has to fail.
GOOD = 40 if platform.machine() in ("x86_64", "AMD64") else 33


def places():
    found = []
    for what, (n, source) in PLACES.items():
        path.write_text(source)
        hot = {i + 1 for i, line in enumerate(source.splitlines()) if line.endswith("// hot")}
        _, report, count = profile(n, 300)
        once = {i + 1 for i, line in enumerate(source.splitlines()) if line.endswith("// once")}
        good = bad = release = cold = 0
        for row in report.splitlines()[1:]:
            if match := re.search(r"([\d.]+) %  release +in the library$", row):
                release = float(match[1])
            shares = [(int(l), float(s)) for l, s in re.findall(r"line (\d+): ([\d.]+) %", row)]
            if caller := re.search(r"called from .*:(\d+)$", row):
                shares.append((int(caller[1]), float(row.split()[0])))
            good += sum(s for l, s in shares if l in hot)
            bad += sum(s for l, s in shares if l not in hot)
            cold += sum(s for l, s in shares if l in once)
        assert (once or good > GOOD and good + release > 80) and bad < 20 and cold < 5, f"{what}: {good:.0f} % on the lines that take the time, {release:.0f} % on `release`, {bad:.0f} % on others\n{report}\n{source}"
        found.append(f"{what}: {good:.1f} % on its lines, {release:.1f} % on release, {bad:.1f} % on others, {count} samples")
    return found


def packed():
    """The vector loop and its scalar tail have the same source line."""
    path.write_text("""function scale(ref xs: number[]) {
  for (let i = 0; i < xs.length; i++) xs[i] = xs[i] * 0.999 + 0.25
}
function main() uses Console {
  const n = parseInt(args()[0])
  let xs: number[] = []
  for (let i = 0; i < 262145; i++) xs.push(i * 0.5)
  for (let j = 0; j < n; j++) scale(xs)
  console.log(hash(xs))
}
""")
    _, report, count = profile(6000, 300, cores=1)
    row = re.search(r"([\d.]+) %  scale .*   line 2: ([\d.]+) %", report)
    assert row and float(row[2]) > 80, report
    return f"packed arithmetic: {row[2]} % on its line, {count} samples"


def calls():
    """A function that does little but call itself spends much of its time where each call begins, before its first line."""
    path.write_text("""function fib(n: int): int { return n < 2 ? n : fib(n - 1) + fib(n - 2) }
function main() uses Console { console.log(fib(parseInt(args()[0]))) }
""")
    n = 36
    while samples(report := run("run", "--profile", ".", str(n))[1]) < 300:
        n += 2
    row = re.search(r"([\d.]+) %  fib .*   line 1: ([\d.]+) %", report)
    assert row and float(row[1]) > 95 and float(row[2]) > 80, report
    return f"a function that calls itself: {row[1]} % on it, {row[2]} % on its line"


def failures():
    """Sampling and failure reports share the source locations of calls, also after inlining."""
    for expression in ("10 % n", "[7][n + 1]", 'parseInt("bad" + String(n))'):
        path.write_text(f"""function inner(n: int): int {{ return {expression} }}
function outer(n: int): int {{ return inner(n) }}
function main() uses Console {{ console.log(outer(parseInt(args()[0]))) }}
test("fails", () => {{ expect(outer(0) == 1) }})
""")
        _, plain = run("run", ".", "0", code=1)
        _, measured = run("run", "--profile", ".", "0", code=1)
        assert "in inner, called from" in plain and "in outer, called from" in plain, plain
        assert measured.startswith(plain), (plain, measured)
        samples(measured[len(plain):])
        plain, _ = run("test", ".", "--no-cache", code=1)
        measured, report = run("test", "--profile", ".", code=1)
        assert "in inner, called from" in plain and "in outer, called from" in plain, plain
        assert plain.splitlines()[:-1] == measured.splitlines()[:-1], (plain, measured)
        samples(report)
    return "failure lines and calls agree with and without profiling"


def shared():
    """Cores that share a loop are in different calls at the same time. If they had one number for that, nearly all of the time would go to
    the call that is made more often. `same` is too long to be copied into the loop, so it runs on all cores too."""
    # Processors differ in how long the two calls take, so this looks for a program that needs time in both.
    for often in (50, 150, 15):
        path.write_text("".join(["function same(s: string, u: string, i: int): int {\n  let x = i\n", "  x = (x * 31 + i) % 1000003\n" * 24, """  return s == u ? x : 0
}
function main() uses Console {
  const n = parseInt(args()[0])
  const s = args()[0].padStart(40000)
  const u = args()[0].padStart(40000)
  let t = 0
  for (let i = 0; i < n; i++) {
    let d = 0
    if (i % 3000 < OFTEN) d = same(s, u, i)
    else d = Math.trunc(Math.sin(i) * 10)
    t += d
  }
  console.log(t)
}
""".replace("OFTEN", str(often))]))
        eq, sin, report = both(1)
        if min(eq, sin) > 15 and eq + sin > 60:
            break
    else:
        sys.exit(f"the test needs time in both calls\n{report}")
    eq4, sin4, report = both(4)
    assert abs(eq - eq4) < 15 and abs(sin - sin4) < 15, f"text_eq and sin have {eq} and {sin} % on one core, {eq4} and {sin4} % on four\n{report}"
    return f"text_eq and sin: {eq:.1f} and {sin:.1f} % on one core, {eq4:.1f} and {sin4:.1f} % on four"


def both(cores):
    """The shares of the two calls, and the profile."""
    report = profile(4000000, 400, cores=cores)[1]
    return *(sum(float(x) for x in re.findall(rf"^ *([\d.]+) %  {name} .*called from", report, re.M)) for name in ("text_eq", "sin")), report


with tempfile.TemporaryDirectory() as folder:
    path = pathlib.Path(folder) / f"loops.{name}"
    functions = [("longest", 60), ("middle", 30), ("shortest", 10)]
    # The same dependent operations in each loop, so the work is in the ratio 6:3:1.
    path.write_text("".join(f"""function {f}(n: int): int {{
  let x = 1
  for (let i = 0; i < n; i++) {{
    x = (x * 31 + i) % 1000003
  }}
  return x
}}
""" for f, _ in functions) + """
function main(): int uses Console {
  const n = parseInt(args()[0])
  console.log(args()[1], longest(6 * n) + middle(3 * n) + shortest(n))
  return 7
}
test("early", () => { expect(false) })
test("later", () => { expect(longest(1000000) >= 0) })
""")
    if sys.platform == "win32":
        assert "not available" in run("run", "--profile", ".", code=2)[1]
        print("profiling unavailable on Windows")
        sys.exit(0)
    out, report, count = profile(20000000, 300, "--profile", code=7)
    assert out.startswith("--profile "), out
    shares = []
    for i, (f, expected) in enumerate(functions):
        row = re.search(rf"([\d.]+) %\s+{f}\s+.*{path.name}:{7*i+1}\s+.*line {7*i+4}: [\d.]+ %", report)
        assert row, report
        share = float(row[1])
        assert abs(share - expected) < 20, report
        shares.append(share)
    assert re.search(rf"Try .*longest .*{path.name}:4 ", report), report
    plain, err = run("run", ".", "10", "--profile", code=7)
    assert plain.startswith("--profile ") and not err, (plain, err)
    # `--profile` isn't one of the arguments that this counts.
    p = subprocess.run([compiler, "run", "--profile", ".", "10", b"ab\xff"], cwd=folder, capture_output=True, timeout=120)
    assert p.returncode == 2 and b"argument 2 isn't text: byte 3" in p.stderr, p
    # Cache the passing test. Profiling should run both, even after a failure.
    run("test", ".", code=1)
    tests, report = run("test", "--profile", ".", "--list", code=1)
    assert "FAIL early" in tests and "pass later" in tests and "0 cached" in tests, tests
    samples(report)
    path.write_text("function main() {}\n")
    assert samples(run("test", "--profile", ".")[1]) == 0
    _, short = run("run", "--profile", ".")
    assert samples(short) < 100 and "longer" in short, short
    found = [failures(), *places(), calls(), shared(), packed()]
    print(f"{count} samples, shares {shares}, exit code and failed test preserved, and the right lines:", *found, sep="\n      ")
