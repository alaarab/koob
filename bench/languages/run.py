"""Compares Koob with Rust and Blood: how soon tests answer after a change, a clean build, running time on one core and on all, and size.

usage, from the folder of the repository:
    docker build -t koob-languages -f bench/languages/Dockerfile bench
    docker run --rm --network none --cap-drop ALL --security-opt no-new-privileges --cpuset-cpus 0-7 \\
        --tmpfs /work:exec,size=8g koob-languages [speed|cores|edits|builds|sizes]... [--turns N] > results.md

One part at a time gives each table a file of its own, with every run in it. `cores` uses all that --cpuset-cpus gives.

The compilers take turns, in a new order each time, so whatever else the computer does slows all of them down.
The tables have the median and, in brackets, the range. What each run took stands below them as JSON."""
import json, os, pathlib, shutil, statistics, subprocess, sys, time

here = pathlib.Path(__file__).resolve().parent
sys.path.insert(0, str(here))
import project

WORK = pathlib.Path(os.environ["HOME"])
PROGRAMS = 19
# Nobody has released a built compiler for Rattle, and its README says that making one takes four to six hours on 12 cores. So it has no times.
MISSING = ["Rattle"]
raw, notes, repeated = {}, [], []


def run(cmd, cwd=None, env={}, ok=True):
    start = time.perf_counter()
    r = subprocess.run([str(c) for c in cmd], cwd=cwd, env={**os.environ, **env}, capture_output=True, text=True)
    took = (time.perf_counter() - start) * 1e3
    assert not ok or r.returncode == 0, (cmd, r.stdout[-3000:], r.stderr[-3000:])
    return took, r


def timed(cmd, env):
    """What a program with the 19 writes, how long each of them took, and where its own times are wrong. It only writes whole milliseconds, and some
    languages read the time of day for them, which the system can set meanwhile. So this looks when each result comes, with a clock that only goes
    forward, and uses the program's own time to check that. They write to a terminal, where each line comes at once."""
    last, lines, times, wrong = time.perf_counter(), [], [], ""
    ours, theirs = os.openpty()
    p = subprocess.Popen([str(c) for c in cmd], env={**os.environ, **env}, stdout=theirs)
    os.close(theirs)
    rest = b""
    while True:
        try:
            got = os.read(ours, 65536)
        except OSError:
            # Linux says this when the other side is closed.
            break
        now = time.perf_counter()
        *new, rest = (rest + got).split(b"\n")
        for line in new:
            lines.append(line.decode().strip())
            if len(lines) % 2:
                took = (now - last) * 1e3
            else:
                # The first one has the start of the program in it.
                off = took - int(lines[-1])
                if not -2 < off < (30 if len(lines) == 2 else 3):
                    wrong = wrong or f"{lines[-2].split()[0]} by {off:.0f} ms"
                # So the first one has only its own time.
                times.append(round(took, 2) if len(lines) > 2 else int(lines[-1]))
                last = now
    os.close(ours)
    assert p.wait() == 0, (cmd, lines)
    return " ".join(lines).split(), times, wrong


def turns(n, ways):
    for i in range(n):
        order = list(ways)
        order = order[i % len(order):] + order[: i % len(order)]
        yield i, order[::-1] if i % 2 else order


def cell(samples, best=False):
    whole = max(samples) >= 20 or all(isinstance(x, int) for x in samples)
    shown = lambda x: f"{x:,.0f}" if whole else f"{x:.1f}"
    text = f"{shown(statistics.median(samples))} ({shown(min(samples))} to {shown(max(samples))})"
    return f"**{text}**" if best else text


def table(title, unit, times, ways):
    """One row for each thing that was measured. The fastest is bold."""
    raw[title] = {"unit": unit, "samples": times}
    print(f"\n### {title}\n\n| {unit} | " + " | ".join(ways + MISSING) + " |\n|" + "---|" * (len(ways + MISSING) + 1))
    for row, by in times.items():
        least = min(statistics.median(by[w]) for w in ways if w in by)
        print(f"| {row} | " + " | ".join(cell(by[w], statistics.median(by[w]) == least) if w in by else "–" for w in ways + MISSING) + " |", flush=True)


# What each language's own guide names for an optimized executable. All may use the same instructions, x86-64-v2, except where it says so.
def build_suite():
    out = WORK / "suite"
    shutil.copytree(here.parent / "suite", out)
    shutil.copytree(here / "blood", out / "blood")
    run(["koob", "build", out / "lang", "-o", out / "koob"])
    for name, flags in (("rust", ""), ("checked", " -Coverflow-checks=on")):
        run(["cargo", "build", "-q", "--release", "--manifest-path", out / "Cargo.toml", "--target-dir", out / name], env={"RUSTFLAGS": "-Ctarget-cpu=x86-64-v2" + flags})
    for name, cpu in (("blood2", {"BLOOD_CPU": "x86-64-v2"}), ("blood3", {})):
        run(["blood", "build", "suite.main", "-o", out / name], cwd=out / "blood", env=cpu)
    return {"Koob": out / "koob", "Rust": out / "rust/release/suite", "Rust, checked": out / "checked/release/suite", "Blood": out / "blood2", "Blood, AVX2": out / "blood3"}


# These two can't get faster that way, see ../suite/suite.rs, so they stand on one core in every language.
ONE_CORE = {"gravity", "shapes"}


def speed(n, built, all_cores=False):
    times, results, cores = {}, {}, len(os.sched_getaffinity(0))
    for _, order in turns(n, built):
        for way in order:
            cmd = [built[way]] + ["cores"] * (all_cores and way != "Koob")
            if not all_cores:
                cmd = ["taskset", "-c", str(sorted(os.sched_getaffinity(0))[:3][-1])] + cmd
            for _ in range(9):
                out, took, wrong = timed(cmd, {k: str(cores if all_cores else 1) for k in ("MAX_CORES", "RAYON_NUM_THREADS", "BLOOD_THREADS")})
                if not wrong:
                    break
                repeated.append(f"{way}: {wrong}")
            else:
                sys.exit(f"the clocks don't agree: {repeated}")
            assert len(out) == 3 * PROGRAMS, (way, out)
            for name, result, ms in zip(out[::3], out[1::3], took, strict=True):
                # The languages write a fraction differently, so this compares numbers.
                assert results.setdefault(name, float(result)) == float(result), (way, name, result, results[name])
                times.setdefault(name + ", on one core" * (all_cores and name in ONE_CORE), {}).setdefault(way, []).append(ms)
    table(f"Running time on all cores, {cores} threads" if all_cores else "Running time on one core", "milliseconds", times, list(built))
    against = {name: statistics.median(by["Koob"]) / statistics.median(by["Rust"]) for name, by in times.items()}
    print("\nKoob's time divided by Rust's, the largest loss first: " + ", ".join(f"{name} {r:.2f}" for name, r in sorted(against.items(), key=lambda x: -x[1])) + ".")


class Watch:
    """`koob watch`, which stays and tests each time a file is saved."""
    def __init__(self, root):
        self.p = subprocess.Popen(["koob", "watch", "."], cwd=root, stdout=subprocess.PIPE, text=True)
        self.result()

    def result(self):
        failed = 0
        while line := self.p.stdout.readline():
            failed += line.startswith("FAIL")
            if " cached. " in line:
                return failed
        sys.exit("koob watch stopped")


TESTS = {
    "Koob": ["koob", "test", "."],
    "Rust": ["cargo", "test", "-q", "--lib"],
    "Rust, 12 packages": ["cargo", "test", "-q", "--workspace", "--lib"],
    "Blood": ["blood", "test", "--all-reaching"],
}
KINDS = {"number leaf": "a number, one test reaches it", "rule leaf": "a rule, one test reaches it", "number hub": "a number, many tests reach it",
         "rule hub": "a rule, many tests reach it", "field": "a new field in a type that 100 files use"}


def edits(n):
    roots, times, watch = {}, {"first time, nothing kept": {}, "nothing changed": {}}, None
    for way in TESTS:
        roots[way] = WORK / "edits" / way.replace(", ", "-").replace(" ", "-")
        project.write(roots[way], way)
    notes.append("lines: " + ", ".join(f"{way} {project.lines(root):,}" for way, root in roots.items()))
    for way, cmd in TESTS.items():
        times["first time, nothing kept"][way] = [run(cmd, roots[way])[0]]
    shutil.copytree(roots["Koob"], WORK / "edits/watched")
    roots["Koob watch"] = WORK / "edits/watched"
    watch = Watch(roots["Koob watch"])
    for i, order in turns(n, TESTS):
        for way in order:
            times["nothing changed"].setdefault(way, []).append(run(TESTS[way], roots[way])[0])
    for k, (kind, label) in enumerate(KINDS.items()):
        row = times.setdefault(label, {})
        for i, order in turns(n, roots):
            for way in order:
                language = way.removesuffix(" watch")
                # First a change that has to fail, so that an old answer can't pass for a new one. Then the one that counts.
                for broken in (True, False):
                    turn = (k * n + i) * 2 + broken
                    time.sleep(0.05)
                    start = time.perf_counter()
                    project.edit(roots[way], language, kind, turn, broken)
                    failed = watch.result() > 0 if way.endswith("watch") else run(TESTS[way], roots[way], ok=False)[1].returncode != 0
                    took = (time.perf_counter() - start) * 1e3
                    assert failed == broken, (way, kind, turn, broken)
                row.setdefault(way, []).append(took)
    watch.p.kill()
    table("From saving a change to the answer of the tests", "milliseconds", times, ["Koob watch", *TESTS])


def clear(*folders):
    for f in folders:
        shutil.rmtree(f, ignore_errors=True)


def builds(n):
    times, roots, sums = {"everything": {}, "one number changed": {}, "nothing changed": {}}, {}, {}
    commands = {}
    for way in TESTS:
        root = roots[way] = WORK / "builds" / way.replace(", ", "-").replace(" ", "-")
        project.write(root, way)
        out, cache = root.parent / (root.name + "-out"), root.parent / (root.name + "-cache")
        commands[way] = {
            "Koob": (["koob", "build", ".", "-o", out], {"XDG_CACHE_HOME": cache}, out),
            "Blood": (["blood", "build", "project.main", "-o", out], {"XDG_CACHE_HOME": cache, "BLOOD_CPU": "x86-64-v2"}, out),
        }.get(way, (["cargo", "build", "-q", "--release"], {"CARGO_TARGET_DIR": cache, "RUSTFLAGS": "-Ctarget-cpu=x86-64-v2"}, cache / "release/project")) + (cache,)
    for i, order in turns(n, TESTS):
        for what in times:
            for way in order:
                cmd, env, out, cache = commands[way]
                if what == "everything":
                    clear(cache)
                if what == "one number changed":
                    project.edit(roots[way], way, "number leaf", i, False)
                times[what].setdefault(way, []).append(run(cmd, roots[way], {k: str(v) for k, v in env.items()})[0])
                # Every language has to give the same sum, and a changed number another one.
                answer = run([out])[1].stdout.strip()
                key = (i - (what == "everything"), what == "everything" and i == 0)
                assert sums.setdefault(key, answer) == answer, (way, what, i, answer, sums)
        assert i == 0 or sums[(i, False)] != sums[(i - 1, False)]
    table("An optimized build of the same project", "milliseconds", times, list(TESTS))
    return {way: commands[way][2] for way in TESTS}


HELLO = {
    "Koob": ("main.koob", 'function main() uses Console { console.log("Hello") }\n'),
    "Rust": ("main.rs", 'fn main() {\n    println!("Hello");\n}\n'),
    "Blood": ("main.blood", 'namespace hello\n\npub fn main() fails { std.sys.IoError } {\n    provide { std.sys.Host } { std.sys.Stdio.write_out("Hello\\n")? }\n}\n'),
}


def sizes(built, projects):
    rows, root = {}, WORK / "hello"
    for way, (name, text) in HELLO.items():
        project.save(root / way / name, text)
        out = root / f"{way}-out"
        if way == "Blood":
            project.save(root / way / "package.blood", 'Package {\n    name: "hello"\n    src: "."\n    entry: "hello.main"\n}\n')
        run({"Koob": ["koob", "build", ".", "-o", out], "Rust": ["rustc", "-O", name, "-o", out], "Blood": ["blood", "build", "hello.main", "-o", out]}[way], root / way, {"BLOOD_CPU": "x86-64-v2"})
        assert run([out])[1].stdout == "Hello\n"
        for what, exe in (("a program that says hello", out), ("the 19 programs", built[way]), ("the project of 2,000 functions", projects[way])):
            bare = root / "bare"
            run(["strip", "-o", bare, exe])
            rows.setdefault(what, {})[way] = [exe.stat().st_size / 1024]
            rows.setdefault(what + ", stripped", {})[way] = [bare.stat().st_size / 1024]
    raw["sizes"] = rows
    print("\n### Size of the executable\n\n| KiB | " + " | ".join(HELLO) + " |\n|" + "---|" * (len(HELLO) + 1))
    for what, by in rows.items():
        least = min(v[0] for v in by.values())
        print(f"| {what} | " + " | ".join(f"**{v[0]:,.0f}**" if v[0] == least else f"{v[0]:,.0f}" for v in by.values()) + " |")


args = sys.argv[1:]
n = None
if "--turns" in args:
    at = args.index("--turns")
    n = int(args[at + 1])
    del args[at : at + 2]
parts = args or ["edits", "builds", "speed", "cores", "sizes"]
assert set(parts) <= {"edits", "builds", "speed", "cores", "sizes"}, parts
cpu = next(line.split(":")[1].strip() for line in open("/proc/cpuinfo") if line.startswith("model name"))
version = lambda *cmd: run(cmd)[1].stdout.splitlines()[0]
notes += [f"{cpu}, {len(os.sched_getaffinity(0))} threads", f"load at the start {os.getloadavg()[0]:.2f}", version("cargo", "install", "--list", "--root", "/opt/koob").rstrip(":"), version("rustc", "--version"), version("blood", "--version"), version("clang", "--version"), f"{n} turns" if n else "5 turns, 15 for the running times",
          time.strftime("%Y-%m-%d"), "cores for each language: " + ("1" if parts == ["speed"] else str(len(os.sched_getaffinity(0))) + ", and 1 in the table for one core" * ("speed" in parts)),
          "`run.py " + " ".join(sys.argv[1:]) + "`"]
built = build_suite() if {"speed", "cores", "sizes"} & set(parts) else {}
if "edits" in parts:
    edits(n or 5)
projects = builds(n or 5) if {"builds", "sizes"} & set(parts) else {}
if "speed" in parts:
    speed(n or 15, built)
if "cores" in parts:
    speed(n or 15, built, True)
if "sizes" in parts:
    sizes(built, projects)
notes.append(f"{len(repeated)} runs repeated because a time was wrong, as when the system sets its clock" + f" ({', '.join(repeated)})" * bool(repeated))
notes.append(f"load at the end {os.getloadavg()[0]:.2f}")
print("\n" + "; ".join(notes) + ".\n\n<details><summary>Every run</summary>\n\n```json\n" + json.dumps(raw) + "\n```\n</details>")
