"""Runs the checks, side by side: usage: python3 tests/run.py [SECONDS OF FUZZING] [WORD]

With a word, only the checks with that in their name run."""
import concurrent.futures, os, pathlib, re, shutil, signal, subprocess, sys, tempfile, threading, time

root = pathlib.Path(__file__).resolve().parent.parent
name = re.search(r'^name = "(.+)"', (root / "Cargo.toml").read_text(), re.M)[1]
compiler = root / "target/release" / name
seconds = sys.argv[1] if len(sys.argv) > 1 else "20"
word = sys.argv[2] if len(sys.argv) > 2 else ""
seed = time.time_ns() // 10**9 % 10**6


# How many seconds a check may take. One that hangs says where, and the others go on.
LIMIT = float(os.environ.get("LIMIT", 600))
check = threading.local()


def start(cmd, **more):
    """Starts a program in a group of its own, so that what it starts can be found and stopped too."""
    return subprocess.Popen([str(c) for c in cmd], cwd=root, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, start_new_session=True, **more)


def finish(p):
    """What a program printed. If the check takes too long, it says what each of its threads was doing."""
    try:
        return p.communicate(timeout=max(1, check.end - time.time()))
    except subprocess.TimeoutExpired:
        print(f"HANGS {check.name}: {' '.join(p.args)}\n{stacks(p.pid)}", flush=True)
        try:
            os.killpg(p.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        out, err = p.communicate(timeout=30)
        raise AssertionError(f"not done after {LIMIT:.0f} s, the stacks are above\n" + (out + err)[-1500:])


def stacks(group):
    """The processes of a group, and the stacks of all their threads."""
    ask = lambda *cmd: subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace", timeout=120).stdout
    lines = ask("ps", "-A", "-o", "pid=,pgid=,stat=,etime=,args=").splitlines()
    mine = [l for l in lines if l.split()[1] == str(group)]
    out = "\n".join(mine)
    for pid in (l.split()[0] for l in mine):
        try:
            if sys.platform == "darwin":
                out += f"\n--- {pid}\n" + ask("sample", pid, "1", "-mayDie")
            else:
                # On GitHub only root may look into a process that it didn't start.
                out += f"\n--- {pid}\n" + ask(*(["sudo", "-n"] if os.environ.get("CI") else []), "gdb", "-p", pid, "-batch", "-ex", "thread apply all bt")
        except (OSError, subprocess.TimeoutExpired) as e:
            out += f"\n--- {pid}: {e}"
    return out


def run(*cmd, code=0):
    p = start(cmd)
    out, err = finish(p)
    assert p.returncode == code, (out + err)[-1500:]
    return out


def tests(path):
    return run(compiler, "test", path, "--no-cache").splitlines()[-1]


def fails():
    without_times = lambda s: re.sub(r"\. \d.*", "", s)
    got = without_times(run(compiler, "test", "tests/fails", "--no-cache", code=1))
    want = without_times((root / "tests/fails/expected.txt").read_text())
    assert got == want, f"got:\n{got}"
    return "every failure is reported where it should be"


def drive():
    """A script plays a game, and a check that fails tells how to see it again."""
    with tempfile.TemporaryDirectory() as d:
        path = pathlib.Path(d) / "script.txt"
        path.write_text(f"0 hold D\n0.5 release D\n1 touch 700 100\nalways world.score >= 0\n3 picture {d}/a.png\n"
            f"until world.score >= 2\n+0.5 show world.score\npress Space\nset world.score = 100\n+1 expect world.score >= 100\nexpect world.score == 1\n")
        out = run(compiler, "drive", "examples/rocks", path, code=1)
        assert f"{path}:11: this expectation is false" in out, out
        assert (pathlib.Path(d) / "a.png").read_bytes()[:4] == b"\x89PNG"
        path.write_text("1 show wrold.score\n")
        assert f"{path}:1: there is no variable `wrold`" in run(compiler, "drive", "examples/rocks", path, code=1)
        out = run(compiler, "drive", "examples/rocks", "--random", "50", "--always", "world.score < 60", code=1)
        path.write_text(out.split("script:\n")[1])
        again = run(compiler, "drive", "examples/rocks", path, code=1)
        steps, seconds = re.search(r"after (\d+) steps", out)[1], re.search(r"after (.*) s of", again)[1]
        assert f"{int(steps) / 60:.2f}" == seconds, out + again
        return run(compiler, "drive", "examples/rocks", "--random", "300").strip()


COUNTER = """
type State = { at: int, held: int }
type Push = { by: int, jump: boolean, name: string }
function start(): State { return { at: 0, held: 0 } }
function bot(s: State, seed: int): Push {
  return { by: Math.floor(noise(seed) * 7) - 3, jump: noise(seed + 1) < 0.02, name: "x" }
}
function step(s: State, push: Push): State {
  s.held = push.jump ? s.held + 1 : 0
  s.at += push.by
  LINE
  return s
}
RULE
"""


def bots():
    """Bots find what breaks a rule, and what is left of their game is as short as it can be."""
    with tempfile.TemporaryDirectory() as d:
        d = pathlib.Path(d)
        code = d / f"main.{name}"
        write = lambda line, rule: code.write_text(COUNTER.replace("LINE", line).replace("RULE", rule))
        far = 'never("too far", (s: State) => s.at > 20)'
        write("", far)
        out = run(compiler, "test", d, code=1)
        # It takes seven steps of 3 to get there.
        assert 'FAIL never "too far"' in out and f"{code}:14: this was true after 7 steps" in out, out
        replay = d / "replays/too-far.play"
        assert replay.read_text().count("input") == 1 and "by: 3, jump: false" in replay.read_text(), replay.read_text()
        out = run(compiler, "test", d, code=1)
        assert f"FAIL {replay}" in out and f"{code}:14: never" in out and len(list(d.glob("replays/*"))) == 1, out
        assert f"{code}:14: never" in run(compiler, "drive", d, replay, code=1)
        write("s.at = Math.min(s.at, 20)", far)
        out = run(compiler, "test", d)
        assert "0 failed, 2 passed" in out, out
        assert "0 failed, 0 passed, 2 cached" in run(compiler, "test", d)
        # A rule about two states.
        write("s.at = Math.min(s.at, 20)", far + '\nnever("back by three", (a: State, b: State) => b.at == a.at - 3)')
        assert "this was true after 1 step\n    before: { at: 0, held: 0 }\n    after:  { at: -3, held: 0 }" in run(compiler, "test", d, code=1)
        shutil.rmtree(d / "replays")
        # Mistakes in the game itself: a wrong index, and a loop that never ends.
        for line, at, why in [("s.at += [1, 2][s.held + 0]", 11, "there is no item 2 in a list or string of 2, after 2 steps"), ("while (s.held == 2) s.at = 0", 8, "took too long, after 2 steps")]:
            write(line, 'never("nothing", (s: State) => false)')
            out = run(compiler, "test", d, code=1)
            assert why in out and f"{code}:{at}: " in out, out
            shutil.rmtree(d / "replays")
        for rule, why in [("", None), ('never("x", (s: int) => s > 1)', 'has to take the State after a step'), ('never("x", (s: State) => s.at)', ""), (far + "\n" + far, "there are two rules with this name")]:
            write("", rule)
            assert why is None or why in run(compiler, "test", d, code=1)
        code.write_text(COUNTER.replace("LINE", "").replace("RULE", far).replace("function bot", "function other"))
        assert "`function bot(state: State, seed: int): Push`" in run(compiler, "test", d, code=1)
    return "found, simplified and played again"


def bot_errors():
    """A bot that fails before giving its input cannot be replayed."""
    with tempfile.TemporaryDirectory() as d:
        code = pathlib.Path(d) / f"main.{name}"
        code.write_text("""function start(): int { return 0 }
function bot(s: int, seed: int): int { return [1][s] }
function step(s: int, by: int): int { return s + by }
never("negative", (s: int) => s < 0)
""")
        for args in [("test", d), ("drive", d, "--random", "1", "--seconds", "1")]:
            out = run(compiler, *args, code=1)
            assert f"{code}:2: there is no item 1 in a list or string of 1" in out, out
            assert "turn 2 of game 1 (bot seed 1000067)" in out, out
            assert "To see it again" not in out and not (code.parent / "replays").exists(), out
    return "reported the location, turn and seed"


def bot_size():
    """The random input changes with screen size, even if the game never reads it."""
    for dimension, coordinate in [("WIDTH", "x"), ("HEIGHT", "y")]:
        with tempfile.TemporaryDirectory() as d:
            code = pathlib.Path(d) / f"main.{name}"
            game = f"""const {dimension} = 100
function start(): number {{ return 0 }}
function update(world: number, input: Input): number {{ return input.{coordinate} }}
never("over 100", (w: number) => w > 100)
"""
            code.write_text(game)
            assert "1 passed" in run(compiler, "test", d)
            assert "1 cached" in run(compiler, "test", d)
            code.write_text(game.replace("= 100", "= 200"))
            out = run(compiler, "test", d, code=1)
            assert 'FAIL never "over 100"' in out, out
    return "checked both dimensions after resizing"


def browser(game, steps):
    """A game's state has to be the same, bit for bit, inside the compiler, in a native
    program and in WebAssembly."""
    if not shutil.which("node"):
        return "skipped, because it needs node"
    with tempfile.TemporaryDirectory() as d:
        d = pathlib.Path(d)
        for f in (root / game).glob(f"*.{name}"):
            shutil.copy(f, d)
        play = (root / "tests/browser.txt").read_text()
        if "function update(ref " in "".join(f.read_text() for f in d.iterdir()):
            play = play.replace("w = update(", "update(")
        (d / f"main.{name}").write_text(play + f"const STEPS = {steps}\n")
        run(compiler, "web", d, "-o", d / "page")
        run(compiler, "build", d, "-o", d / "native")
        got = {run(compiler, "run", d), run(d / "native"), run("node", "tests/browser.mjs", d / "page/index.html", steps)}
    assert len(got) == 1, got
    return f"{steps} steps are the same in all three"


def optimized(file):
    """The tests in a file also hold in optimized code, both kinds of it."""
    text = (root / f"tests/{file}.{name}").read_text()
    count = text.count('\ntest("')
    for i in range(count):
        text = re.sub(r'\ntest\(".*?", \(\) => \{(.*?)\n\}\)', lambda m: f"\nfunction check{i}() {{{m[1]}\n}}", text, count=1, flags=re.S)
    text += "function main() uses Console {\n" + "".join(f"  check{i}()\n" for i in range(count)) + '  console.log("done")\n}\n'
    with tempfile.TemporaryDirectory() as d:
        (pathlib.Path(d) / f"main.{name}").write_text(text)
        run(compiler, "build", d, "-o", f"{d}/native")
        assert run(compiler, "run", d) == run(f"{d}/native") == "done\n"
    return f"{count} tests"


def errors():
    """What the compiler says about programs with a mistake."""
    all_of_it = (root / "tests/errors.txt").read_text().split("\n---\n")[1:]
    for case in all_of_it:
        code, want = case.rsplit("\n=> ", 1)
        with tempfile.TemporaryDirectory() as d:
            path = pathlib.Path(d) / f"main.{name}"
            # `--- b` starts another file, called b.
            code, *more = re.split(r"\n--- (\w+)\n", code)
            path.write_text(code + "\n")
            for file, text in zip(more[::2], more[1::2]):
                (pathlib.Path(d) / f"{file}.{name}").write_text(text + "\n")
            got = finish(start([compiler, "test", d if more else path]))[0]
        assert f":{want.strip()}" in got, f"{code}\ngives\n{got}"
    return f"{len(all_of_it)} programs"


def guide():
    """The programs in the guide work."""
    blocks = re.findall(r"```js\n(.*?)```", run(compiler, "guide"), re.S)
    for b in blocks:
        with tempfile.TemporaryDirectory() as d:
            (pathlib.Path(d) / f"main.{name}").write_text(b)
            run(compiler, "test", d)
    return f"{len(blocks)} programs"


def speed():
    """An executable that isn't optimized is about three times as slow as `run`."""
    with tempfile.TemporaryDirectory() as d:
        run(compiler, "build", "bench/speed/lang", "-o", f"{d}/native")
        times = [], []
        # Other checks run at the same time, so only the fastest of a few runs says something.
        for _ in range(5):
            for all, out in zip(times, (run(f"{d}/native"), run(compiler, "run", "bench/speed/lang"))):
                # Every second line is a time in milliseconds.
                all.append([int(n) for n in out.split()[1::2]])
            built, now = [[min(t) for t in zip(*all)] for all in times]
            if sum(built) < 1.5 * sum(now):
                return f"{built} ms, and {now} ms with `run`"
    raise AssertionError(f"{built} ms, and {now} ms with `run`")


def play(game):
    if not os.environ.get("PLAYWRIGHT"):
        return "skipped. Set PLAYWRIGHT to the folder of the playwright package, and BROWSER to a Chromium, to run it"
    with tempfile.TemporaryDirectory() as d:
        shutil.copytree(root / game, d, dirs_exist_ok=True)
        return run("node", "tests/play.cjs", compiler, d).strip().replace("\n", "\n      ")


def built_in():
    """Also without the optimizer, in a folder of its own, so that nothing has to be built twice."""
    built = ("cargo", "run", "-q", "--release", "--manifest-path", "tests/built/Cargo.toml", "--bin", "check")
    plain = start(built, env={**os.environ, "SKIP_OPTIMIZER": "1", "CARGO_TARGET_DIR": str(root / "tests/built/target/plain")})
    try:
        out = run(*built, "--features", "live").strip()
        # The same build has the test of values that Rust holds.
        out += ". " + run(*built[:-1], "copies", "--features", "live", "--", str(seed), "3000").splitlines()[0].split(" moved")[0] + " moved"
    finally:
        text = "".join(finish(plain))
    assert plain.returncode == 0, "without the optimizer: " + text[-1500:]
    return out + ", and without the optimizer"


jobs = {f"tests in {p}": (lambda p=p: tests(p)) for p in ["tests/language." + name, "tests/single." + name, "tests/lists." + name, "tests/trees." + name, "tests/change." + name, "tests/generics." + name, "tests/functions." + name, "tests/components." + name, "tests/modules", *(f"examples/{e.name}" for e in sorted((root / "examples").iterdir()))]}
jobs["failure messages"] = fails
for e in sorted((root / "examples").iterdir()):
    if any("function draw(" in f.read_text() for f in e.glob(f"*.{name}")):
        jobs[f"{e.name} in the browser"] = lambda e=e: browser(f"examples/{e.name}", 12000)
for s in (seed, seed + 1):
    jobs[f"random programs {s}"] = lambda s=s: run(sys.executable, "tests/fuzz_values.py", compiler, s, seconds).strip()
jobs[f"cached results {seed}"] = lambda: run(sys.executable, "tests/fuzz_cache.py", compiler, seed, seconds).strip()

for s in (seed, seed + 1):
    jobs[f"broken source {s}"] = lambda s=s: run(sys.executable, "tests/fuzz_source.py", compiler, s, seconds).strip()
jobs[f"random maps {seed}"] = lambda: run(sys.executable, "tests/fuzz_maps.py", compiler, seed, seconds).strip()
jobs[f"loops on several cores {seed}"] = lambda: run(sys.executable, "tests/fuzz_cores.py", compiler, seed, seconds).strip()
jobs[f"type parameters and copies {seed}"] = lambda: run(sys.executable, "tests/fuzz_generics.py", compiler, seed, seconds).strip()
jobs[f"functions as arguments {seed}"] = lambda: run(sys.executable, "tests/fuzz_functions.py", compiler, seed, seconds).strip()
jobs[f"programs split into files {seed}"] = lambda: run(sys.executable, "tests/fuzz_modules.py", compiler, seed, seconds).strip()
jobs[f"watch {seed}"] = lambda: run(sys.executable, "tests/fuzz_watch.py", compiler, seed, seconds).strip()
for s in (seed, seed + 1):
    jobs[f"copies stay copies {s}"] = lambda s=s: run(sys.executable, "tests/fuzz_copies.py", compiler, s, seconds).splitlines()[0]
jobs["changing a game while it runs"] = lambda: play("examples/squeeze")
for s in (seed, seed + 1):
    jobs[f"with and without the optimizer {s}"] = lambda s=s: run(sys.executable, "tests/fuzz_opt.py", compiler, s, seconds).strip()
    jobs[f"the same as in Python {s}"] = lambda s=s: run(sys.executable, "tests/fuzz_reference.py", compiler, s, seconds).splitlines()[0]
jobs["playing without a window"] = drive
jobs["drive with custom input"] = lambda: run(sys.executable, "tests/drive_regression.py", compiler).strip()
jobs["rules that bots try to break"] = bots
jobs["errors in bots"] = bot_errors
jobs["bots after resizing"] = bot_size


def page(path):
    """Clicks on a page at random."""
    if not os.environ.get("PLAYWRIGHT"):
        return "skipped, like the other tests with a browser"
    with tempfile.TemporaryDirectory() as d:
        run(compiler, "web", path, "-o", d)
        return run("node", "tests/page.cjs", d + "/index.html", seconds).strip()


jobs["tests in tests/page"] = lambda: tests("tests/page")
jobs["a page that changes"] = lambda: page("tests/page")
jobs["the example page"] = lambda: page("examples/todo")
for f in ("trees", "change", "generics", "functions"):
    jobs[f"optimized {f}"] = lambda f=f: optimized(f)
jobs["the guide"] = guide
jobs["what errors say"] = errors
def new():
    with tempfile.TemporaryDirectory() as d:
        run(compiler, "new", f"{d}/app")
        return run(compiler, "test", f"{d}/app", "--no-cache").strip()
jobs["a new program"] = new
def windows_lines():
    """Git can give each file the line breaks of Windows."""
    with tempfile.TemporaryDirectory() as d:
        for f in ("language", "change"):
            text = (root / f"tests/{f}.{name}").read_bytes().replace(b"\r\n", b"\n").replace(b"\n", b"\r\n")
            (pathlib.Path(d) / f"{f}.{name}").write_bytes(text)
        return [run(compiler, "test", f"{d}/{f}.{name}", "--no-cache").strip() for f in ("language", "change")][1]
jobs["line breaks of Windows"] = windows_lines
jobs["speed of an executable"] = speed
if shutil.which("node"):
    jobs["numbers as text"] = lambda: run("node", "tests/numbers.mjs", compiler, name).strip()
jobs["typing in an editor"] = lambda: run(sys.executable, "tests/editor.py", compiler).strip()
jobs["code that is built into a program"] = built_in
jobs["scripts on several threads"] = lambda: run("cargo", "run", "-q", "--release", "--features", "live", "--manifest-path", "tests/built/Cargo.toml", "--bin", "threads", seed + 1).strip()
jobs["loading from Rust"] = lambda: run("cargo", "test", "-q", "--release", "--test", "script", "--test", "engine", "--test", "single", "--test", "fields", "--test", "reload", "--test", "lists", "--test", "state").strip().splitlines()[-1]


def timed(name, job):
    check.name, check.end = name, time.time() + LIMIT
    print(f"      {name} starts", flush=True)
    return job()


failed = skips = 0
with concurrent.futures.ThreadPoolExecutor(4) as pool:
    todo = {pool.submit(timed, n, j): n for n, j in jobs.items() if word in n}
    for f in concurrent.futures.as_completed(todo):
        failed += f.exception() is not None
        skipped = not f.exception() and str(f.result()).startswith("skipped")
        skips += skipped
        print("FAIL" if f.exception() else "skip" if skipped else "ok  ", f"{todo[f]}: {f.exception() or f.result()}", flush=True)
print(f"{len(todo) - failed - skips} passed, {failed} failed, {skips} skipped")
# Nothing that passed is no success.
sys.exit(failed > 0 or skips == len(todo))
