"""Times save-to-results for a one-line edit, on the project that generate.py wrote.

usage: edit_loop.py COMPILER PROJECT ROUNDS [--watch-only]"""
import os, pathlib, re, statistics, subprocess, sys, time

import conditions

compiler, root, rounds = os.path.abspath(sys.argv[1]), pathlib.Path(sys.argv[2]).resolve(), int(sys.argv[3])
NAME = pathlib.Path(compiler).name
TOOLS = {
    f"{NAME} test": ([compiler, "test", "lang"], "lang/m{}." + NAME),
    "go test": (["go", "test", "-C", "go", "./..."], "go/m{}/m.go"),
    "cargo test": (["cargo", "test", "-q", "--lib", "--offline", "--manifest-path", "rust/Cargo.toml"], "rust/src/m{}.rs"),
}
# The last function of a chain is a leaf that one test reaches. The hub's first function
# is reached from a good part of the program.
EDITS = {"leaf": (50, 4), "hub": (0, 0)}


def run(cmd):
    t = time.perf_counter()
    r = subprocess.run(cmd, cwd=root, capture_output=True, text=True, env={**os.environ, **conditions.NO_CACHE})
    t = time.perf_counter() - t
    assert r.returncode == 0, r.stdout[-2000:] + r.stderr[-2000:]
    return t * 1e3, r.stdout


def edit(path, func, value):
    """Changes the constant on the first line of the func-th function's body."""
    text = path.read_text()
    spots = list(re.finditer(r"%\s?1000 \+ (-?\d+)", text))
    s = spots[func]
    path.write_text(text[: s.start(1)] + str(value) + text[s.end(1) :])


threads = len(os.sched_getaffinity(0)) if hasattr(os, "sched_getaffinity") else os.cpu_count()
conditions.show({"Koob": threads, "Rust": threads, "Go": threads}, compiler)
print("`watch` keeps running. Everything else starts anew each time.")
lines = {k: sum(len(p.read_text().splitlines()) for p in (root / k).rglob(e)) for k, e in (("lang", "*." + NAME), ("rust", "*.rs"), ("go", "*.go"))}
print("lines", lines)
for name, (cmd, path) in ({} if "--watch-only" in sys.argv else TOOLS).items():
    print(f"{name:11} first run      {run(cmd)[0]:9.1f} ms")
    ts = [run(cmd)[0] for _ in range(rounds)]
    print(f"{name:11} no change      {statistics.median(ts):9.1f} ms")
    for kind, (m, f) in EDITS.items():
        ts = []
        for r in range(rounds):
            # Go remembers results across runs, so every value has to be new.
            edit(root / path.format(m), f, time.time_ns() // 1000 % 10**9)
            t, out = run(cmd)
            ts.append(t)
        note = out.strip().splitlines()[-1] if name == f"{NAME} test" else ""
        print(f"{name:11} {kind} edit      {statistics.median(ts):9.1f} ms   (min {min(ts):.1f}, max {max(ts):.1f})  {note}")

# The same edits with the compiler left running, timed from just before the write. Every
# other edit breaks a test, so a stale or skipped result can't go unnoticed.
w = subprocess.Popen([compiler, "watch", "lang"], cwd=root, stdout=subprocess.PIPE, text=True)


def result():
    failed = 0
    while line := w.stdout.readline():
        failed += line.startswith("FAIL")
        if " cached. " in line:
            return failed, line.strip()
        assert line.startswith(("FAIL", "  ")), line
    sys.exit("watch stopped")


result()
time.sleep(0.3)
for kind, (m, f) in EDITS.items():
    ts = {False: [], True: []}
    # An even count, so that the last edit repairs the test.
    for r in range(rounds * 4):
        broken = r % 2 == 0
        value = time.time_ns() // 1000 % 10**9 + 10**9
        t = time.perf_counter()
        edit(root / TOOLS[f"{NAME} test"][1].format(m), f, -value if broken else value)
        failed, out = result()
        ts[broken].append((time.perf_counter() - t) * 1e3)
        assert (failed > 0) == broken, out
        time.sleep(0.05)
    ts = ts[False]
    print(f"{NAME} watch    {kind} edit      {statistics.median(ts):9.1f} ms   (min {min(ts):.1f}, max {max(ts):.1f})  {out}")
w.kill()
