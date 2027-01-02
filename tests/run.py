"""Runs the checks, side by side: usage: python3 tests/run.py [SECONDS OF FUZZING] [WORD]

With a word, only the checks with that in their name run."""
import concurrent.futures, os, pathlib, re, shutil, signal, subprocess, sys, tempfile, threading, time
import fuzz_output

root = pathlib.Path(__file__).resolve().parent.parent
name = re.search(r'^name = "(.+)"', (root / "Cargo.toml").read_text(), re.M)[1]
compiler = root / "target/release" / name
seconds = sys.argv[1] if len(sys.argv) > 1 else "20"
word = sys.argv[2] if len(sys.argv) > 2 else ""
seed = time.time_ns() // 10**9 % 10**6


# How many seconds a check may take. One that hangs says where, and the others go on.
LIMIT = float(os.environ.get("LIMIT", 600))
check = threading.local()
# A fault that a sanitizer finds ends the program with an exit code. On a Mac it would also make a report of a crash each time.
for checks in ("ASAN_OPTIONS", "UBSAN_OPTIONS", "TSAN_OPTIONS"):
    os.environ.setdefault(checks, "abort_on_error=0")


def start(cmd, **more):
    """Starts a program in a group of its own, so that what it starts can be found and stopped too."""
    return subprocess.Popen([str(c) for c in cmd], cwd=root, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, start_new_session=True, **more)


def finish(p, timeout=None):
    """What a program printed. If it takes longer than it may, or the check does, this says what each of its threads was doing."""
    left = max(1, check.end - time.time())
    try:
        return p.communicate(timeout=min(left, timeout or left))
    except subprocess.TimeoutExpired:
        try:
            print(f"HANGS {check.name}: {' '.join(p.args)}\n{stacks(p.pid)}", flush=True)
        finally:
            try:
                if sys.platform == "win32":
                    subprocess.run(["taskkill", "/F", "/T", "/PID", str(p.pid)], capture_output=True, timeout=30)
                else:
                    os.killpg(p.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            out, err = p.communicate(timeout=30)
        raise AssertionError(f"not done after {min(left, timeout or left):.0f} s, the stacks are above\n" + (out + err)[-1500:])


def stacks(group):
    """The processes of a group, and the stacks of all their threads. All of this together may take two minutes."""
    if sys.platform == "win32":
        return "Windows has nothing here that shows them"
    end = time.time() + 120
    ask = lambda *cmd: subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace", timeout=max(1, end - time.time())).stdout
    out = ""
    try:
        mine = [l for l in ask("ps", "-A", "-o", "pid=,pgid=,stat=,etime=,args=").splitlines() if l.split()[1] == str(group)]
        out = "\n".join(mine)
        for pid in (l.split()[0] for l in mine):
            if sys.platform == "darwin":
                out += f"\n--- {pid}\n" + ask("sample", pid, "1", "-mayDie")
            else:
                # On GitHub only root may look into a process that it didn't start.
                out += f"\n--- {pid}\n" + ask(*(["sudo", "-n"] if os.environ.get("CI") else []), "gdb", "-p", pid, "-batch", "-ex", "thread apply all bt")
    except (OSError, subprocess.TimeoutExpired) as e:
        out += f"\n--- no more stacks: {e}"
    return out


def run(*cmd, code=0, timeout=None):
    p = start(cmd)
    out, err = finish(p, timeout)
    assert p.returncode == code, (out + err)[-1500:]
    return out


def tests(path):
    return run(compiler, "test", path, "--no-cache").splitlines()[-1]


def fails():
    without_times = lambda s: re.sub(r"\. \d.*", "", s)
    got = without_times(run(compiler, "test", "tests/fails", "--no-cache", code=1))
    want = without_times((root / "tests/fails/expected.txt").read_text())
    assert got.replace("\\", "/") == want, f"got:\n{got}"
    return "every failure is reported where it should be"


def file_paths():
    """No file operation may use just the part of a path before a zero byte."""
    calls = ['writeFile("save" + tail, "new")', 'expect(readFile("save" + tail) == "old")',
             'expect(fileExists("save" + tail))', 'expect(listFiles("." + tail).length > 0)']
    with tempfile.TemporaryDirectory() as d:
        save = pathlib.Path(d) / "save"
        save.write_text("old")
        code = "".join(f'test("{mode} {i}", {{ Files: {mode} }}, () => {{ const tail = String.fromCodePoint(0) + ".backup"; {call} }})\n'
                       for mode in ("real", "fake") for i, call in enumerate(calls))
        (pathlib.Path(d) / f"main.{name}").write_text(code)
        result = subprocess.run([compiler, "test", ".", "--no-cache"], cwd=d, capture_output=True, text=True, timeout=30)
        assert save.read_text() == "old"
        assert result.returncode == 1 and result.stdout.count("a file can't be read or written") == 2 * len(calls), result.stdout + result.stderr
    return "real and fake files reject paths with a zero byte"


def closed_pipe():
    with tempfile.TemporaryDirectory() as d:
        code = pathlib.Path(d) / f"main.{name}"
        code.write_text('function main() uses Console { console.log("hello") }\ntest("ok", () => { expect(true) })')
        request = b'{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}'
        message = f"Content-Length: {len(request)}\r\n\r\n".encode() + request
        for args in (["play", code], ["run", code], ["test", code, "--no-cache"], ["editor"]):
            # Close the only reader before the command can write even its first line.
            reader, writer = os.pipe()
            os.close(reader)
            with os.fdopen(writer, "wb") as out:
                p = subprocess.run([compiler, *args], stdout=out, stderr=subprocess.PIPE, input=message, timeout=15)
            assert p.returncode == 1 and not p.stderr, (args, p.returncode, p.stderr)
        # Output can also get lost before a pause, a question or a message, and a program can go on for ever.
        for body in ("console.log(\"1\")", "console.log(\"1\")\n sleep(10)", "console.log(\"1\")\n console.readLine()",
                     "console.log(\"1\")\n console.error(\"2\")", "while (true) console.log(\"1\")"):
            code.write_text("function main() uses Console, Clock { " + body + " }")
            built = pathlib.Path(d) / "built"
            run(compiler, "build", code, "-o", built)
            for cmd in ([compiler, "run", code], [built]):
                reader, writer = os.pipe()
                os.close(reader)
                with os.fdopen(writer, "wb") as out:
                    p = subprocess.run(cmd, stdout=out, stderr=subprocess.PIPE, stdin=subprocess.DEVNULL, timeout=15)
                # Built programs can also end by the signal, as other tools do.
                assert p.returncode in (1, -13) and p.stderr in (b"", b"2\n"), (cmd, body, p)
                if os.path.exists("/dev/full"):
                    with open("/dev/full", "wb") as out:
                        p = subprocess.run(cmd, stdout=out, stderr=subprocess.PIPE, stdin=subprocess.DEVNULL, timeout=15)
                    assert p.returncode == 1 and p.stderr == b"could not write the output: No space left on device\n", (cmd, body, p)
    return "commands and programs stop when nobody can read them, and say why unless the reader has left"


def heap_dump():
    if not pathlib.Path("/proc/self/smaps").exists():
        return "skipped, needs Linux smaps"
    with tempfile.TemporaryDirectory() as d:
        code = pathlib.Path(d) / f"main.{name}"
        code.write_text('function main() uses Console { console.log(args().length)\n console.log(console.readLine()) }')
        with start([compiler, "run", code], stdin=subprocess.PIPE) as p, concurrent.futures.ThreadPoolExecutor(1) as pool:
            try:
                assert pool.submit(p.stdout.readline).result(timeout=10).strip() == "0"
                maps = pathlib.Path(f"/proc/{p.pid}/smaps").read_text()
            finally:
                p.kill()
                p.wait(timeout=10)
        regions = {}
        hi = None
        for line in maps.splitlines():
            if m := re.match(r"^([0-9a-f]+)-([0-9a-f]+) rw-p ", line):
                lo, hi = (int(x, 16) for x in m.groups())
            elif line.startswith("VmFlags:"):
                if hi:
                    regions[hi] = (lo, "dd" in line.split())
                hi = None
        for end, (start_at, excluded) in regions.items():
            if end - start_at > 63 << 30:
                assert excluded and not regions[start_at][1], (start_at, end, excluded)
                return "a dump keeps the active heap and skips the unused reservation"
        raise AssertionError("no large heap reservation")


def one_line():
    """An interactive program replies while the writer still has the pipe open."""
    with tempfile.TemporaryDirectory() as d:
        code = pathlib.Path(d) / f"main.{name}"
        code.write_text("""function main() uses Console {
  const first = args().length == 0 ? console.readLine() : readInput()
  console.log(first.length)
  const second = console.readLine()
  console.log(second.length)
  console.log(readInput().length)
  console.log(console.readLine().length)
}
""")
        run(compiler, "build", code, "-o", f"{d}/built.exe")
        for program in ([compiler, "run", code], [f"{d}/built.exe"]):
            with subprocess.Popen(program, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as p, concurrent.futures.ThreadPoolExecutor(1) as pool:
                try:
                    p.stdin.write(b"\n")
                    p.stdin.flush()
                    assert pool.submit(p.stdout.readline).result(timeout=10).rstrip() == b"1"
                    line = b"\0" + "é".encode() * 8000 + b"\n"
                    rest, _ = p.communicate(line + b"end", timeout=10)
                    assert p.returncode == 0 and rest.splitlines() == [b"16002", b"3", b"0"], rest
                finally:
                    p.kill()
            last = subprocess.check_output(program, input=b"no newline", timeout=10)
            assert last.splitlines() == [b"10", b"0", b"0", b"0"], last
            bad = subprocess.run(program, input=b"ok\na\xff\n", capture_output=True, timeout=10)
            assert bad.returncode == 1 and f"main.{name}:4: the input isn't text: byte 2".encode() in bad.stderr, bad
            if sys.platform == "linux":
                # A directory opens for reading but a read fails, even though no bytes arrive.
                fd = os.open(d, os.O_RDONLY)
                try:
                    for cmd in (program, [*program, "whole"]):
                        failed = subprocess.run(cmd, stdin=fd, capture_output=True, timeout=10)
                        assert failed.returncode == 1 and f"main.{name}:2: can't read standard input".encode() in failed.stderr, failed
                finally:
                    os.close(fd)
    return "open pipe, blank line, growth, UTF-8, final line and EOF"


def rounds_once():
    """A loop is written once for each length of a short list. The rounds that cores share in it are still one function in the C."""
    with tempfile.TemporaryDirectory() as d:
        code = pathlib.Path(d) / f"main.{name}"
        code.write_text("""function pairs(add: int, ref xs: int[]): int[] {
  const some: int = (xs.some(x => x > 3) ? 1 : 0)
  for (let i = 0; i < (3 % 100); i++) {
    let sum: int = add
    xs[(i & 1)] = ((sum - some) % 100)
  }
  for (const x of xs.slice(20)) {
    let all: int[] = xs.map(y => (y % 100))
    const more: int = (xs.some(y => y > 3) ? 1 : 0)
  }
  return xs
}
function main() uses Console {
  let xs = [2, 0 - 2, 0 - 3, 6, 1, 8]
  console.log(pairs(xs[3], xs).length, xs[0], xs[1], xs[5])
}
""")
        run(compiler, "build", code, "-o", f"{d}/built.exe")
        for program in ([compiler, "run", code], [f"{d}/built.exe"]):
            assert run(*program) == "6 5 5 8\n", program


def only_text():
    """What comes from outside and isn't UTF-8 stops a program, and says where."""
    bad = {"alone": (b"ab\n\x80c", 4, 2), "cut": (b"12345678\xe2\x82", 9, 1), "long": (b"\xc0\xaf", 1, 1), "half": (b"\n\n\xed\xa0\x80", 3, 3), "far": (b"\xf4\x90\x80\x80", 1, 1), "none": (b"a\xff", 2, 1)}
    good = {"empty": b"", "all": "aé€🍐\U0010ffff\ud7ff\ue000 and more after that, é".encode(), "mark": b"\xef\xbb\xbfx", "zero": b"a\0b"}
    with tempfile.TemporaryDirectory() as d:
        d = pathlib.Path(d)
        code = d / f"main.{name}"
        code.write_text("""function main() uses Console, Files {
  const all = args()
  if (all[0] == "input") console.log(readInput().length)
  if (all[0] == "file") console.log(readFile(all[1]).length)
  if (all[0] == "is") console.log(isTextFile(all[1]), isTextFile("."), isTextFile("nothing"))
  if (all[0] == "echo") console.log(all[1])
}
""")
        run(compiler, "build", code, "-o", d / "built.exe")
        for f, data in [*((f, data) for f, (data, *_) in bad.items()), *good.items()]:
            (d / f).write_bytes(data)
        for program in ([compiler, "run", code], [d / "built.exe"]):
            def call(*args, data=b""):
                p = subprocess.run([*program, *args], cwd=d, input=data, capture_output=True, timeout=30)
                return p.returncode, (p.stdout + p.stderr).decode().replace("\r\n", "\n")
            for f, (data, at, line) in bad.items():
                place = f" isn't text: byte {at}, in line {line}, isn't UTF-8\n"
                for got, where, what in [(call("input", data=data), 3, "the input"), (call("file", f), 4, f)]:
                    assert got[0] == 1 and got[1].endswith(f"main.{name}:{where}: {what}{place}"), got
                assert call("is", f) == (0, "false false false\n"), f
            for f, data in good.items():
                n = f"{len(data)}\n"
                assert call("input", data=data) == (0, n) and call("file", f) == (0, n), (f, call("input", data=data))
                assert call("is", f) == (0, "true false false\n"), f
            for s in ("é", "漢 🍐"):
                assert call("echo", s) == (0, s + "\n"), call("echo", s)
            assert call("input", data=b"a\x1a\xff")[0] == 1 and call("input", data=b"a\x1ab") == (0, "3\n")
            if sys.platform != "win32":
                p = subprocess.run([*program, "echo", b"ab\xff"], cwd=d, capture_output=True)
                assert p.returncode and b"argument 2 isn't text: byte 3" in p.stderr, p
        if sys.platform == "linux":
            (d / "names").mkdir()
            open(os.fsencode(d) + b"/names/a\xff", "w").close()
            code.write_text('function main() uses Console, Files { console.log(listFiles("names").length) }\n')
            assert "a name in names isn't text: byte 2 isn't UTF-8" in subprocess.run([compiler, "run", code], cwd=d, capture_output=True, text=True).stderr
    return "files, input and arguments"


def rename():
    """A name already used by another source file must leave the whole tree alone."""
    if sys.platform == "win32":
        return "skipped: rename.sh is a shell script"
    with tempfile.TemporaryDirectory() as d:
        d = pathlib.Path(d)
        shutil.copy(root / "rename.sh", d)
        (d / "Cargo.toml").write_text('name = "sample"\n')
        (d / "a.sample").write_text("Sample\n")
        (d / "lists.sample").write_text("sample\n")
        (d / "lists.rs").write_text("original\n")
        run("git", "init", "-q", d, timeout=10)
        run("git", "-C", d, "add", ".", timeout=10)
        (d / "lists.rs").write_text("uncommitted\n")
        snapshot = lambda: {p.name: p.read_bytes() for p in d.iterdir() if p.is_file()}
        before = snapshot()
        run(d / "rename.sh", "rs", code=1, timeout=10)
        assert snapshot() == before
        run(d / "rename.sh", "other", timeout=10)
        assert (d / "a.other").read_text() == "Other\n"
        assert (d / "lists.other").read_text() == "other\n"
        assert (d / "lists.rs").read_text() == "uncommitted\n"
    return "kept existing sources"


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


def keys():
    """Each temporary press lasts six steps, including across other key changes."""
    with tempfile.TemporaryDirectory() as d:
        d = pathlib.Path(d)
        (d / f"main.{name}").write_text("""
type World = { fire: int, fired: int, right: int, d: int, digit: int }
function start(): World { return { fire: 0, fired: 0, right: 0, d: 0, digit: 0 } }
function update(ref w: World, i: Input) {
  if (i.fire) w.fire++
  if (i.fired) w.fired++
  if (i.right) w.right++
  if (i.keyDown("D")) w.d++
  if (i.keyDown("3")) w.digit++
}
""")
        script = d / "keys.play"
        script.write_text("""0 press Space
0.05 hold D
0.20 expect world.fire == 6 && world.fired == 1 && world.right == 9 && world.d == 9
press Right 3
0.25 release D
press Space
0.30 expect world.fire == 9 && world.fired == 2 && world.digit == 6
until world.fire == 12
+0.02 expect world.fire == 12 && world.right == 15 && world.d == 12 && world.digit == 6
""")
        return run(compiler, "drive", d, script, timeout=15).strip()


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
    def call(*args, code=0):
        return run(compiler, *args, code=code, timeout=15)

    def broken(replay, why):
        saved = replay.read_bytes()
        cached = call("test", d, code=1)
        assert f"FAIL {replay}" in cached and why in cached, cached
        assert replay.read_bytes() == saved
        uncached = call("test", d, "--no-cache", code=1)
        # Only the summary with the pass counts and times may differ.
        assert cached.splitlines()[:-1] == uncached.splitlines()[:-1], (cached, uncached)
        assert replay.read_bytes() == saved
        return cached

    def fixed(total):
        out = call("test", d)
        counts = re.search(r"0 failed, (\d+) passed, (\d+) cached", out)
        assert counts and sum(map(int, counts.groups())) == total, out
        assert f"0 failed, 0 passed, {total} cached" in call("test", d)
        assert f"0 failed, {total} passed, 0 cached" in call("test", d, "--no-cache")
        return out

    with tempfile.TemporaryDirectory() as d:
        d = pathlib.Path(d)
        code = d / f"main.{name}"
        write = lambda line, rule: code.write_text(COUNTER.replace("LINE", line).replace("RULE", rule))
        far = 'never("too far", (s: State) => s.at > 20)'
        write("", far)
        out = call("test", d, code=1)
        # It takes seven steps of 3 to get there.
        assert 'FAIL never "too far"' in out and f"{code}:14: this was true after 7 steps" in out, out
        replay = d / "replays/too-far.play"
        assert replay.read_text().count("input") == 1 and "by: 3, jump: false" in replay.read_text(), replay.read_text()
        out = broken(replay, 'never "too far"')
        assert f"FAIL {replay}" in out and f"{code}:14: never" in out and len(list(d.glob("replays/*"))) == 1, out
        assert f"{code}:14: never" in call("drive", d, replay, code=1)
        write("s.at = Math.min(s.at, 20)", far)
        out = fixed(2)
        assert "0 failed, 2 passed" in out, out
        assert "0 failed, 0 passed, 2 cached" in call("test", d)
        # A rule about two states.
        write("s.at = Math.min(s.at, 20)", far + '\nnever("back by three", (a: State, b: State) => b.at == a.at - 3)')
        assert "this was true after 1 step\n    before: { at: 0, held: 0 }\n    after:  { at: -3, held: 0 }" in call("test", d, code=1)
        broken(d / "replays/back-by-three.play", 'never "back by three"')
        write("s.at = Math.min(s.at, 20)", far + '\nnever("back by three", (a: State, b: State) => false)')
        fixed(4)
        shutil.rmtree(d / "replays")
        # Mistakes in the game itself: a wrong index, and a loop that never ends.
        for line, at, why in [("s.at += [1, 2][s.held + 0]", 11, "there is no item 2 in a list or string of 2, after 2 steps"), ("while (s.held == 2) s.at = 0", 8, "took too long, after 2 steps")]:
            write(line, 'never("nothing", (s: State) => false)')
            out = call("test", d, code=1)
            assert why in out and f"{code}:{at}: " in out, out
            replay, = (d / "replays").glob("*.play")
            again = broken(replay, why.split(", after")[0])
            assert f"FAIL {replay}" in again and why.split(", after")[0] in again, again
            write("", 'never("nothing", (s: State) => false)')
            fixed(2)
            shutil.rmtree(d / "replays")
        # A fault in the initial state needs no input, even with a custom move type.
        write("", 'never("initial", (s: State) => s.at == 0)')
        assert "this was true after 0 steps" in call("test", d, code=1)
        replay = d / "replays/initial.play"
        assert "input" not in replay.read_text()
        out = broken(replay, 'never "initial"')
        assert f"FAIL {replay}" in out and 'never "initial", but this was true' in out, out
        write("", 'never("initial", (s: State) => s.held < 0)')
        assert "0 failed, 2 passed" in fixed(2)
        replay.write_text("+0.1 show world\n")
        assert "begin with what the player does" in call("drive", d, replay, code=1)
        shutil.rmtree(d / "replays")
        # A bot that fails itself has given no input to play again, but its seed.
        with tempfile.TemporaryDirectory() as own:
            bot = pathlib.Path(own) / f"main.{name}"
            bot.write_text('function start(): int { return 0 }\nfunction bot(s: int, seed: int): int { return [1][s] }\nfunction step(s: int, by: int): int { return s + by }\nnever("negative", (s: int) => s < 0)\n')
            out = call("test", own, code=1)
            assert f"{bot}:2: there is no item 1 in a list or string of 1, on turn 2 of game 1, with the seed 1000067" in out and not (bot.parent / "replays").exists(), out
        # A bot that fails cannot supply a move for a replay.
        write("", far)
        code.write_text(code.read_text().replace("return { by:", "expect(false); return { by:"))
        for args in [("test", d), ("test", d, "--no-cache"), ("drive", d, "--random", "1")]:
            out = call(*args, code=1)
            assert f"{code}:6: this expectation is false" in out and "To see it again" not in out, out
            assert not list((d / "replays").glob("*.play"))
        write("s.at = Math.min(s.at, 20)", far)
        fixed(1)
        for rule, why in [("", None), ('never("x", (s: int) => s > 1)', 'has to take the State after a step'), ('never("x", (s: State) => s.at)', ""), (far + "\n" + far, "there are two rules with this name")]:
            write("", rule)
            assert why is None or why in call("test", d, code=1)
        code.write_text(COUNTER.replace("LINE", "").replace("RULE", far).replace("function bot", "function other"))
        assert "`function bot(state: State, seed: int): Push`" in call("test", d, code=1)
    # A replay says all of the input exactly, and what isn't found again is no replay.
    game = "function start(): {0} {{ return {1} }}\nfunction update(w: {0}, i: {2}): {0} {{ {3} }}\n{4}\n"
    simple = "function bot(w: int, seed: int): int { return 1 }\n"
    for file, source, line in [
        ("negative", game.format("boolean", "false", "number", "return 1 / i < 0", "function bot(w: boolean, seed: int): number { return -0.0 }\nnever(\"negative\", (w: boolean) => w)"), "input -0.0"),
        ("large", game.format("number", "0.0", "number", "return i", "function bot(w: number, seed: int): number { return 1.0 / 0.0 }\nnever(\"large\", (w: number) => w > 1e300)"), "input (1.0 / 0.0)"),
        ("large", game.format("number", "0.0", "number", "return i", "function bot(w: number, seed: int): number { return 2.0 ** 63.0 }\nnever(\"large\", (w: number) => w > 1e18)"), "input 9223372036854776000.0"),
        ("inside", "interface Push { a: number, b: string }\n" + game.format("number", "0.0", "Push", "return i.a", "function bot(w: number, seed: int): Push { return { a: 0.0 / 0.0, b: \"x\\n\" } }\nnever(\"inside\", (w: number) => w != w)"), 'input { a: (0.0 / 0.0), b: "x\\n" }'),
        ("the-bots-stopped-the-game", game.format("int", "0", "int", "return i", simple + 'function draw(w: int) uses Canvas, Random { expect(randomInt(6) != 5) }\nnever("other", (w: int) => false)'), "chance "),
        ("fraction", game.format("number", "0.0", "number", "return i", "function bot(w: number, seed: int): number { return 1000000000000000.5 }\nnever(\"fraction\", (w: number) => w == 1000000000000000.5)"), "input 1000000000000000.5\n"),
        ("list", game.format("boolean", "false", "number[]", "return 1 / i[1] < 0", "function bot(w: boolean, seed: int): number[] { return [0.0 / 0.0, -0.0] }\nnever(\"list\", (w: boolean) => w)"), "input [(0.0 / 0.0), -0.0]"),
        ("case", "enum Move { Stay, By(number, string), Both(Move, Move[]) }\n" + game.format("boolean", "false", "Move", "return match (i) { Both(a, b) => 1 / part(b[0]) < 0, _ => w }", "function part(m: Move): number { return match (m) { By(x, _) => x, _ => 1.0 } }\nfunction bot(w: boolean, seed: int): Move { return Move.Both(Move.Stay, [Move.By(-0.0, \"a\")]) }\nnever(\"case\", (w: boolean) => w)"), 'input Move.Both(Move.Stay, [Move.By(-0.0, "a")])'),
        ("place", game.format("boolean", "false", "Input", "return 1 / i.x < 0", "function bot(w: boolean): Input { return { ...noInput(), x: -0.0 } }\nnever(\"place\", (w: boolean) => w)"), "x: -0.0"),
        ("moving", game.format("int", "0", "Input", 'return i.keyDown("W") ? 1 : 0', 'never("moving", (w: int) => w == 1)'), "up: true, letters: 4194304"),
        ("rule", game.format("int", "0", "int", "return i", simple + 'never("!", (w: int) => w == 1)'), "input 1"),
    ]:
        with tempfile.TemporaryDirectory() as d:
            d = pathlib.Path(d)
            (d / f"main.{name}").write_text(source)
            call("test", d, code=1)
            replay = d / f"replays/{file}.play"
            assert line in replay.read_text(), replay.read_text()
            broken(replay, "after ")
    with tempfile.TemporaryDirectory() as d:
        d = pathlib.Path(d)
        # Nothing comes before the first step, so there is nothing to compare.
        (d / f"main.{name}").write_text(game.format("int", "0", "int", "return w + 1", simple + 'never("still", (a: int, b: int) => a == b)'))
        fixed(1)
        out = call("drive", d, "--random", "1", "--seconds", "4.1", "--always", "world < 246", code=1)
        assert "after 246 steps" in out, out
        # Drawing fails without a step, and what is shown plays after `always` too.
        (d / f"main.{name}").write_text(game.format("int", "0", "int", "return w", simple + "function draw(w: int) uses Canvas, Random { expect(randomInt(100) < 0) }"))
        out = call("drive", d, "--random", "1", "--seconds", "1", "--always", "true", code=1)
        assert ", after 0 steps" in out, out
        (d / "script").write_text(out.split("play this script:\n")[1])
        assert "this expectation is false" in call("drive", d, d / "script", code=1)
        seen = set()
        for start in ("chance 7", "0s chance 7", "always true\n0.0 chance 7"):
            (d / f"main.{name}").write_text(game.format("int", "0", "int", "return w", "function draw(w: int) uses Canvas, Random, Console { console.log(randomInt(1000000)) }"))
            (d / "script").write_text(start + "\ndraw\n")
            seen.add(call("drive", d, d / "script").split("\n")[0])
        assert len(seen) == 1, seen
        # Replays also run in a game without rules.
        (d / f"main.{name}").write_text(game.format("int", "0", "int", "return w + 1", ""))
        (d / "replays").mkdir()
        (d / "replays/check.play").write_text("0 input 1\n1 expect world == 60\n")
        fixed(1)
        (d / "replays/check.play").write_text("0 input 1\n1 expect world == 0\n")
        broken(d / "replays/check.play", "this expectation is false")
    # Only the generated bot reads the dimensions.
    for dimension in ("WIDTH", "HEIGHT"):
        with tempfile.TemporaryDirectory() as d:
            d = pathlib.Path(d)
            code = d / f"main.{name}"
            code.write_text("""const WIDTH = 1
const HEIGHT = 1
function start(): number { return 0 }
function update(s: number, input: Input): number { return Math.max(input.x, input.y) }
never("outside", (s: number) => s > 1)
""")
            assert "1 passed" in call("test", d)
            assert "1 cached" in call("test", d)
            code.write_text(code.read_text().replace(f"{dimension} = 1", f"{dimension} = 100"))
            assert 'FAIL never "outside"' in call("test", d, code=1)
            broken(d / "replays/outside.play", 'never "outside"')
            code.write_text(code.read_text().replace("Math.max(input.x, input.y)", "Math.min(1.0, Math.max(input.x, input.y))"))
            fixed(2)
    return "found, simplified and played again"


def copy_coverage():
    from fuzz_copies import coverage
    # These checks run alongside other builds. Never change PIECE or the cache folder for those.
    windows = coverage(0, None, env={})
    assert windows.more(programs=19, with_checked_memory=0)
    assert not windows.more(programs=20, with_checked_memory=0)
    checked = coverage(0, "clang", env={})
    assert checked.more(programs=20, with_checked_memory=4)
    assert not checked.more(programs=20, with_checked_memory=5)
    return "require memory checks where supported"


def watch_replays(link=False):
    """Changing only a replay must update the test result."""
    import queue, threading
    with tempfile.TemporaryDirectory() as d:
        d = pathlib.Path(d)
        if link:
            shared = d / "shared"
            shared.mkdir()
            d = d / "app"
            d.mkdir()
            try:
                (d / "replays").symlink_to(shared, target_is_directory=True)
            except OSError as e:
                if sys.platform == "win32":
                    return f"skipped. Cannot make a link: {e}"
                raise
        (d / f"main.{name}").write_text(COUNTER.replace("LINE", "").replace("RULE", 'never("nothing", (s: State) => false)'))
        replay = d / "replays/check.play"
        if not link:
            replay.parent.mkdir()
        replay.write_text("expect 1 == 1\n")
        results = queue.Queue()
        with subprocess.Popen([compiler, "watch", d], stdout=subprocess.PIPE, text=True) as watcher:
            def listen():
                for line in watcher.stdout:
                    if " cached. " in line:
                        results.put(line)

            threading.Thread(target=listen, daemon=True).start()
            # Koob may show a result between the two steps of a save, emptying the file and writing it.
            try:
                wait_for(results, "0 failed, 2 passed")
                saved = replay.stat()
                replacement = replay.with_suffix(".new")
                replacement.write_text("expect 1 == 2\n")
                os.utime(replacement, ns=(saved.st_atime_ns, saved.st_mtime_ns))
                replacement.replace(replay)
                wait_for(results, "1 failed")
                replay.write_text("expect 1 == 1\n")
                os.utime(replay, ns=(saved.st_atime_ns, saved.st_mtime_ns))
                wait_for(results, "0 failed")
                replay.write_text("expect 1 == 2\n")
                os.utime(replay, ns=(saved.st_atime_ns, saved.st_mtime_ns))
                wait_for(results, "1 failed")
                replay.unlink()
                wait_for(results, "0 failed")
            finally:
                watcher.kill()
                watcher.wait(timeout=5)
    return "noticed an edited and a deleted replay"


def wait_for(results, want):
    import queue
    end = time.monotonic() + 15
    while (left := end - time.monotonic()) > 0:
        try:
            line = results.get(timeout=left)
        except queue.Empty:
            break
        assert "already" not in line, "an imported file became one of the program: " + line
        if want in line:
            return
    raise AssertionError("timed out waiting for " + want)


def watch_rest(bad):
    """A refresh should never wake its own watcher."""
    import queue
    with tempfile.TemporaryDirectory() as d:
        source = pathlib.Path(d) / f"main.{name}"
        source.write_text('test("first", () => { expect(true) })')
        results = queue.Queue()
        with subprocess.Popen([compiler, "watch", d], stdout=subprocess.PIPE, text=True) as watcher:
            def listen():
                for line in watcher.stdout:
                    results.put(line)

            threading.Thread(target=listen, daemon=True).start()
            try:
                wait_for(results, "1 passed")
                if bad:
                    source.write_bytes(b"\xff")
                    wait_for(results, "UTF-8")
                    time.sleep(2)
                    extra = results.qsize()
                    assert extra <= 3, f"{extra} more lines after one bad save"
                elif sys.platform == "linux":
                    def ticks():
                        fields = pathlib.Path(f"/proc/{watcher.pid}/stat").read_text().split()
                        return int(fields[13]) + int(fields[14])

                    time.sleep(0.2)
                    before = ticks()
                    time.sleep(2)
                    used = ticks() - before
                    assert used <= max(1, os.sysconf("SC_CLK_TCK") // 50), f"{used} CPU ticks while idle"
                source.write_text('test("next", () => { expect(true) })')
                wait_for(results, "0 failed, 1 passed")
            finally:
                watcher.kill()
                watcher.wait(timeout=5)
    if bad:
        return f"{extra} more lines after the error, saw the next save"
    if sys.platform == "linux":
        return f"{used} CPU ticks in 2 s, saw the next save"
    return "saw the next save"


def watch_sources(case):
    """A save outside the project must be enough on its own."""
    import queue
    with tempfile.TemporaryDirectory() as d:
        root = pathlib.Path(d)
        app, lib = root / "app", root / "lib"
        app.mkdir()
        if case == "parent":
            lib = root / "shared/lib"
            lib.parent.mkdir()
        elif case == "folder link":
            (root / "first").mkdir()
            try:
                lib.symlink_to(root / "first", target_is_directory=True)
            except OSError as e:
                if sys.platform == "win32":
                    return f"skipped. Cannot make a link: {e}"
                raise
        if case not in ("missing folder", "folder link"):
            lib.mkdir()
        source = lib / f"x.{name}"
        main = app / f"main.{name}"
        code = 'test("x", () => { expect(x % 2 == 1) })\n'

        def save(n):
            source.write_text(f"export const x = {n}\n")

        folder = lib.relative_to(root).as_posix()
        main.write_text(f'import {{ x }} from "../{folder}/x"\n' + code)
        if case == "link":
            save(1)
            main.write_text(code)
            try:
                (app / source.name).symlink_to(source)
            except OSError as e:
                if sys.platform == "win32":
                    return f"skipped. Cannot make a link: {e}"
                raise
        elif case == "bad import":
            source.write_bytes(b"\xff")
        elif case in ("replacement", "parent", "folder link", "bad saves", "returning folder"):
            save(1)
        elif case == "during refresh":
            # Reading the last source blocks after the missing import was looked up.
            # The pipe and the save are both outside the folder being watched.
            pipe = lib / "pipe"
            os.mkfifo(pipe)
            (app / f"z.{name}").symlink_to(pipe)

        results = queue.Queue()
        with subprocess.Popen([compiler, "watch", app], stdout=subprocess.PIPE, text=True) as watcher:
            def listen():
                for line in watcher.stdout:
                    results.put(line)

            threading.Thread(target=listen, daemon=True).start()
            try:
                if case == "during refresh":
                    import errno
                    end = time.monotonic() + 15
                    while time.monotonic() < end:
                        try:
                            writer = os.open(pipe, os.O_WRONLY | os.O_NONBLOCK)
                            break
                        except OSError as e:
                            if e.errno != errno.ENXIO:
                                raise
                            time.sleep(0.01)
                    else:
                        raise AssertionError("timed out waiting for the last source")
                    with os.fdopen(writer, "w"):
                        save(1)
                        pipe.unlink()
                        pipe.write_text("")
                    wait_for(results, "1 passed")
                elif case == "returning folder":
                    wait_for(results, "1 passed")
                    away = root / "away"
                    app.rename(away)
                    wait_for(results, "os error")
                    away.rename(app)
                    wait_for(results, "0 failed")
                elif case == "bad saves":
                    wait_for(results, "1 passed")
                    source.write_bytes(b"\xff")
                    wait_for(results, "UTF-8")
                    time.sleep(2)
                    assert results.empty(), "one save printed more than one error"
                    source.write_bytes(b"\xff")
                    wait_for(results, "UTF-8")
                    save(2)
                    wait_for(results, "1 failed")
                    source.write_bytes(b"\xff")
                    wait_for(results, "UTF-8")
                elif case in ("parent", "folder link"):
                    wait_for(results, "1 passed")
                    if case == "parent":
                        try:
                            lib.parent.rename(root / "old")
                        except PermissionError:
                            if sys.platform != "win32":
                                raise
                        else:
                            lib.mkdir(parents=True)
                    else:
                        (root / "second").mkdir()
                        lib.unlink()
                        lib.symlink_to(root / "second", target_is_directory=True)
                    save(2)
                    wait_for(results, "1 failed")
                    save(3)
                    wait_for(results, "1 passed")
                elif case == "replacement":
                    wait_for(results, "1 passed")
                    for n in (2, 4):
                        if n == 2:
                            shutil.rmtree(lib)
                        else:
                            lib.rename(root / "old")
                        wait_for(results, "there is no file")
                        lib.mkdir()
                        save(n)
                        wait_for(results, "1 failed")
                        save(n + 1)
                        wait_for(results, "1 passed")
                else:
                    wait_for(results, {"link": "1 passed", "bad import": "UTF-8"}.get(case, "there is no file"))
                    lib.mkdir(exist_ok=True)
                    save(2)
                    wait_for(results, "1 failed")
            finally:
                watcher.kill()
                watcher.wait(timeout=5)
    return "saw the outside save"


def imports():
    """What a test imports can change by its name alone, or in a file outside of the folder."""
    import queue, threading
    with tempfile.TemporaryDirectory() as d:
        d = pathlib.Path(d)
        write = lambda file, text: (d / f"{file}.{name}").write_text(text)
        (d / "app").mkdir()

        def check(want, *args, **how):
            out = subprocess.run([compiler, "test", *args], capture_output=True, text=True, timeout=60, **how)
            assert want in out.stdout, out.stdout + out.stderr

        write("lib", "export function probe(s: string, i: int): int { return 1 }\n")
        code = 'import { probe as NAME } from "../lib"\ntest("x", () => { expect("a".charCodeAt(0)).toBe("a".length) })\n'
        write("app/main", code.replace("NAME", "charCodeAt"))
        check("1 passed, 0 cached", d / "app")
        check("1 cached", d / "app")
        write("app/main", code.replace("NAME", "length"))
        check("1 failed", d / "app")
        # The same file, through its folder's parent.
        write("lib", 'import { E } from "./app/main"\nexport function get(): E { return E.A }\n')
        write("app/main", 'import { get } from "../lib"\nexport enum E { A }\ntest("x", () => { expect(get()).toBe(E.A) })\n')
        check("0 failed, 1 passed", ".", cwd=d / "app")
        # A file next to the folder can have its name.
        write("app", "export const x = 1\n")
        write("app/main", 'import { x } from "../app"\ntest("x", () => { expect(x).toBe(1) })\n')
        check("0 failed, 1 passed", ".", cwd=d / "app")
        write("lib", "export const b = 1\nconst FLOAT_BITS = 32\n")
        write("app/main", 'import { b } from "../lib"\nconst FLOAT_BITS = 32\ntest("x", () => { expect(16777217.0 == 16777216.0) })\n')
        check("0 failed, 1 passed", d / "app")

        def table(n):
            write("lib", f"type Row = {{ value: int }}\nexport const ROWS: Row[] = [{{ value: cost() }}]\nfunction cost(): int {{ return {n} }}\n")
        table(7)
        write("app/main", 'import { ROWS as DATA } from "../lib"\ntest("price", () => { expect(DATA[0].value).toBe(7) })\n')
        check("1 passed, 0 cached", d / "app")
        check("1 cached", d / "app")
        table(8)
        check("1 failed", d / "app")

        write("lib", "export const answer = 1\n")
        write("app/main", 'import { answer } from "../lib"\ntest("x", () => { expect(answer).toBe(1) })\n')
        results = queue.Queue()
        with subprocess.Popen([compiler, "watch", "."], cwd=d / "app", stdout=subprocess.PIPE, text=True) as watcher:
            threading.Thread(target=lambda: [results.put(line) for line in watcher.stdout if " cached. " in line or "UTF-8" in line or "already" in line], daemon=True).start()
            try:
                assert "0 failed" in results.get(timeout=15)
                # Saved again until it is seen, because the first can come before the folder is watched.
                for k in range(15):
                    write("lib", f"export const answer = {k + 2}\n")
                    try:
                        assert "1 failed" in results.get(timeout=2)
                        break
                    except queue.Empty:
                        pass
                else:
                    raise AssertionError("didn't see a change outside of the folder")
                # After a file that can't be read, what it imported is still no file of this program.
                (d / f"app/main.{name}").write_bytes(b"\xff\xfe")
                wait_for(results, "UTF-8")
                write("app/main", 'const answer = 1\ntest("y", () => { expect(answer).toBe(1) })\ntest("z", () => { expect(true) })\n')
                wait_for(results, "0 failed, 2 passed")
            finally:
                watcher.kill()
                watcher.wait(timeout=5)
    return "noticed other names, one file with two paths, and a change outside of the folder"


PROGRAMS = """
calendar | 2024 1 | 1 tea | 1: tea
csv | | "a,b",c | a,b\\tc
diff | OLD NEW | | +1 -1
four | 1212121 | | X wins
index | | cat cat\\nCat | cat\\t3\\t1-2
life | | ...\\n###\\n... | period 2
queue | 1 | A 0 5 0\\nB 1 2 0 | B left at 1
routes | a c | a b 3\\nb c 2 | a -> b -> c
runoff | | a\\na\\nb\\nb\\nc b | winner b
schedule | 2 | a 3\\nb 2 a | finish 5
split | | a 10 a b | b pays a 5 cents
stack | | 3 4 +\\ndup * | 49
twentyone | 12 s | | dealer 8426
warehouse | rrrlllddrrr | | Delivered!
wrap | 6 | - red blue |   blue
"""
PLAYED = {
    "four": "0 touch 280 300\n0.1 lift\n0.7 expect world.past.length == 2\n0.8 touch 70 690\n0.9 lift\n1 expect world.past.length == 0\n",
    "warehouse": "0 touch 210 294\n0.1 lift\n0.2 expect world.board.pushes == 1\n0.3 touch 160 660\n0.4 lift\n0.5 expect world.board.pushes == 0\n"
        "0.6 touch 490 660\n0.7 lift\n0.8 expect world.room == 1\n",
    "twentyone": "0.1 touch 100 660\n0.2 lift\n0.3 touch 410 662\n0.4 lift\n0.5 expect world.hands.length == 2\n0.6 touch 170 663\n0.7 lift\n"
        "0.8 expect world.stage == \"result\"\n0.9 touch 170 663\n1.0 lift\n1.1 expect world.stage == \"bet\"\n",
}


def programs():
    """Each example with arguments and input says the same with `run` and as an executable, and has the right text in it."""
    lines = [[p.strip(" ") if k < 3 else p[1:] for k, p in enumerate(l.split("|"))] for l in PROGRAMS.strip().split("\n")]
    with tempfile.TemporaryDirectory() as d:
        old, new, out = (pathlib.Path(d) / n for n in ("old", "new", "out"))
        old.write_text("a\nb\n")
        new.write_text("a\nc\n")
        for program, args, given, want in lines:
            args = [{"OLD": str(old), "NEW": str(new)}.get(a, a) for a in args.split()]
            given, want = (x.replace("\\n", "\n").replace("\\t", "\t") for x in (given, want))
            run(compiler, "build", f"examples/{program}", "-o", out)
            said = [subprocess.run([*cmd, *args], input=given, capture_output=True, text=True, timeout=30, cwd=root).stdout for cmd in ([compiler, "run", f"examples/{program}"], [out])]
            assert said[0] == said[1] and want in said[0], (program, said)
        for game, script in PLAYED.items():
            new.write_text(script)
            run(compiler, "drive", f"examples/{game}", new)
    return f"{len(lines)} programs, and {len(PLAYED)} games from a script"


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
        if game == "tests/tables":
            html = (d / "page/index.html").read_text()
            assert "<title>Costs 5</title>" in html and "WIDTH = 500, HEIGHT = 360" in html
        run(compiler, "build", d, "-o", d / "native")
        got = {run(compiler, "run", d), run(d / "native"), run("node", "tests/browser.mjs", d / "page/index.html", steps)}
    assert len(got) == 1, got
    return f"{steps} steps are the same in all three"


def save_web():
    with tempfile.TemporaryDirectory() as d:
        folder = root / "tests/save_web"
        pages = []
        for version in ("old", "new", "plain", "added", "deep", "moved"):
            path = pathlib.Path(d) / version
            run(compiler, "web", folder / version, "-o", path)
            pages.append(path / "index.html")
        run("node", folder / "names.mjs", *pages[2:])
        got = run("node", folder / "test.mjs", *pages[:2]).strip()
        assert got == (folder / "start.txt").read_text().strip(), got
        return "the same bytes as Rust, and a changed program played on"


def decimal_cache():
    """Two literals with the same 64 bits can give different answers with 32."""
    with tempfile.TemporaryDirectory() as d:
        file = pathlib.Path(d) / f"main.{name}"
        text = '''const FLOAT_BITS = 32
function Reading(x: number): Html { return <p>{x > 1 ? "up" : "down"}</p> }
function view(app: int): Html { return <Reading x={1.000000059604644775390625} /> }
function start(): int { return 0 }
test("middle", () => { expect(Page.text(view(0))).toBe("down") })
'''
        file.write_text(text)
        run(compiler, "test", d)
        file.write_text(text.replace("625}", "626}"))
        assert "FAIL middle" in run(compiler, "test", d, code=1)
    return "a change of the last digit is noticed"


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


def wrapped_builds(d, env, build, count):
    """Flags visible only when compiling must reach every object on each build."""
    clang = d / "clang"
    real = shutil.which(os.environ.get("CLANG", "clang"))
    log = d / "compiled"
    clang.write_text(f"""#!/bin/sh
case "$*" in
    *.o) echo "$OBJFLAGS" >> "{log}"; exec "{real}" "$@" $OBJFLAGS ;;
    *) exec "{real}" "$@" ;;
esac
""")
    clang.chmod(0o755)
    env["CLANG"] = str(clang)
    for flags in ("-DONE", "-DTWO"):
        env["OBJFLAGS"] = flags
        log.write_text("")
        assert build()
        compiled = log.read_text().splitlines()
        assert len(compiled) >= count and set(compiled) == {flags}, compiled
    del env["CLANG"], env["OBJFLAGS"]


def cached_runtime():
    """Two simultaneous builds, an edit and damage to the saved WebAssembly runtime."""
    with tempfile.TemporaryDirectory() as tmp:
        d = pathlib.Path(tmp)
        cache = d / "cache"
        env = dict(os.environ, XDG_CACHE_HOME=str(cache))
        src = d / f"main.{name}"
        def write(n):
            src.write_text(f"""type Game = {{ xs: int[] }}
function start(): Game {{ return {{ xs: [{n}] }} }}
function update(ref g: Game, input: Input, seconds: number) {{ g.xs.push(1) }}
function draw(g: Game) uses Canvas {{ clear(g.xs[0]) }}
""")
        def build(out="page"):
            subprocess.run([compiler, "web", src, "-o", d / out], check=True, env=env, timeout=60)
            return (d / out / "index.html").read_bytes()
        def files():
            return set(cache.glob("*/objects/*.o"))
        write(1)
        with concurrent.futures.ThreadPoolExecutor(2) as pool:
            a, b = [pool.submit(build, out) for out in ("a", "b")]
            first = a.result(timeout=90)
            assert first == b.result(timeout=90)
        piece, = files()
        data = piece.read_bytes()
        inode = piece.stat().st_ino
        write(2)
        second = build()
        assert first != second and files() == {piece} and piece.stat().st_ino == inode
        broken = [data[:10], bytes(len(data))]
        if os.name == "posix":
            env["CCC_OVERRIDE_OPTIONS"] = "# +-DOTHER"
            assert build() == second
            other, = files() - {piece}
            broken.append(other.read_bytes())
            del env["CCC_OVERRIDE_OPTIONS"]
        for bad in broken:
            piece.write_bytes(bad)
            assert build() == second and piece.read_bytes() == data
        if os.name == "posix":
            wrapped_builds(d, env, lambda: build() == second, 2)
            piece.unlink()
            piece.parent.chmod(0o555)
            try:
                assert build() == second
            finally:
                piece.parent.chmod(0o755)
        env["XDG_CACHE_HOME"] = str(src)
        assert build() == second
    return "the same page with and without a saved runtime"


def in_pieces():
    """A large executable is compiled in pieces, and only what an edit changed is compiled again."""
    with tempfile.TemporaryDirectory() as d:
        d = pathlib.Path(d)
        env = {**os.environ, "XDG_CACHE_HOME": str(d / "kept"), "PIECE": "20"}
        code, exe = d / "code", d / "native"
        code.mkdir()
        # Each of these needs more memory than there is so far, and most are in pieces of their own.
        big = [f"function big{i}(n: int): int[] {{ let xs: int[] = []; for (let i = 0; i < n; i++) xs.push(i * {i + 1}); return xs }}\n" for i in range(8)]
        funcs = [f"""function f{i}(xs: int[], n: int): int {{
  let all = 0
  for (const x of xs) {{ all = (all * {i + 3} + x) % 1000003 }}
  return n > 0 ? all + f{(i + 7) % 40}(xs, n - 1) : all
}}
""" for i in range(40)]
        def write():
            (code / f"a.{name}").write_text("".join(funcs[:20] + big[::2]))
            (code / f"b.{name}").write_text("".join(funcs[20:] + big[1::2]))
            (code / f"main.{name}").write_text("function main() uses Console { const xs = args().map(a => parseInt(a)); console.log(f3(xs, 30)); "
                "const all = [" + ", ".join(f"big{i}({200_000 * (i + 1)})" for i in range(8)) + "]; for (const b of all) console.log(b.length + b[b.length - 1]); console.log(xs[1]) }\n")
        def build():
            """How many pieces were compiled. The program has to do the same as with `run`, and fail on the same line."""
            before = {f: f.stat().st_ino for f in d.glob("kept/*/objects/*.o")}
            r = subprocess.run([compiler, "build", code, "-o", exe], env=env, capture_output=True, text=True, timeout=300)
            assert r.returncode == 0, r.stdout + r.stderr
            for given in (["5", "6", "7"], ["9"]):
                live, built = (subprocess.run([*cmd, *given], capture_output=True, text=True, timeout=60) for cmd in ([compiler, "run", code], [exe]))
                assert live.stdout == built.stdout != "" and live.returncode == built.returncode, (live, built)
                assert live.stderr.split("\n")[0].split(name)[-1] == built.stderr.split("\n")[0].split(name)[-1], (live.stderr, built.stderr)
            return sum(f not in before or before[f] != f.stat().st_ino for f in d.glob("kept/*/objects/*.o"))
        write()
        first = build()
        assert first > 10, first
        assert build() == 0
        funcs[5] = funcs[5].replace("all = 0", "all = 1")
        write()
        assert (changed := build()) == 1, changed
        # Only the piece with the lines changes, not those whose lines moved.
        funcs[0] = "\n\n" + funcs[0]
        write()
        assert (changed := build()) == 1, changed
        # A function more changes its own piece and perhaps where one ends.
        funcs[10] = "function more(n: int): int { return n * 5 % 77 }\n" + funcs[10].replace("return n > 0", "return more(n) > 0")
        write()
        assert 1 <= (changed := build()) <= 4, changed
        # A type changes in one file, and others use it: the order of its fields, what they are, and how many.
        shape = "type Shape = { a: int, b: number, name: string }\n"
        funcs[1] = shape + funcs[1]
        funcs[30] = "function made(n: int): Shape { return { a: n, b: n / 4, name: `s${n}` } }\nfunction area(s: Shape): number { return s.a * s.b + s.name.length }\n" + funcs[30].replace("return n > 0", "let list = xs.map(x => made(x)); list.push(made(n))\n  for (const s of list) all += int(area(s))\n  return n > 0")
        write()
        build()
        for new in ("{ name: string, b: number, a: int }", "{ name: string, b: number, a: number }", "{ a: int, b: number, name: string }"):
            funcs[1] = funcs[1].replace(funcs[1].split("\n")[0], "type Shape = " + new)
            write()
            assert (changed := build()) > (0 if new not in shape else -1), (new, changed)
        # What the disk damaged is made again, also if it could still be linked.
        kept = list(d.glob("kept/*/objects/*.o"))
        for k, f in enumerate(kept):
            data = bytearray(f.read_bytes())
            data[len(data) * (k % 7 + 1) // 9] ^= 1
            f.write_bytes(bytes(data) if k % 3 else b"nothing" if k % 2 else data[:len(data) // 2])
        assert build() >= first
        assert build() == 0
        # Another clang, one that adds flags of its own, or other settings: nothing of before is used.
        if sys.platform != "win32":
            env["MACOSX_DEPLOYMENT_TARGET"] = "12.0"
            assert build() >= first
            clang = d / "clang"
            wrapped_builds(d, env, lambda: build() == 0, first)
            real = shutil.which(os.environ.get("CLANG", "clang"))
            env["PATH"] = f"{d}{os.pathsep}{os.environ['PATH']}"
            for says, more in (("exec", ""), ("echo other; exec", ""), ("exec", "-DOTHER")):
                clang.write_text(f'#!/bin/sh\n[ "$1" = --version ] && {{ {says} "{real}" --version; exit; }}\nexec "{real}" {more} "$@"\n')
                clang.chmod(0o755)
                assert (changed := build()) >= first, (says, more, changed)
                assert build() == 0
            for more in ("-DONE", "-DTWO"):
                clang.write_text(f'#!/bin/sh\nexec {real} {more} "$@"\n')
                assert (changed := build()) >= first, (more, changed)
                assert build() == 0
            # A replacement driver can report identical flags and version.
            with clang.open("a") as driver:
                driver.write("# another installation\n")
            assert (changed := build()) >= first, changed
            assert build() == 0
            # What clang itself takes from the environment, and a header that changes in its place.
            env["CCC_OVERRIDE_OPTIONS"] = "# +-DTHREE"
            assert (changed := build()) >= first, changed
            env["CPATH"] = str(d / "headers")
            (d / "headers").mkdir()
            for more in ("", "#define FOUR 4\n"):
                (d / "headers" / "stdio.h").write_text("#include_next <stdio.h>\n" + more)
                assert (changed := build()) >= first or not more, changed
                assert build() == 0
        # Several builds at once, of two programs that differ in one function, with nothing kept at first.
        shutil.rmtree(d / "kept")
        shutil.copytree(code, d / "other")
        path = d / "other" / f"a.{name}"
        path.write_text(path.read_text().replace("let all = 1", "let all = 2"))
        for _ in range(2):
            at_once = [(folder, d / f"at-once-{k}", subprocess.Popen([compiler, "build", folder, "-o", d / f"at-once-{k}"], env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT))
                       for k, folder in enumerate([code, d / "other"] * 2)]
            for folder, exe_, p in at_once:
                said = p.communicate(timeout=300)[0]
                assert p.returncode == 0, said
                assert run(exe_, "5", "6", "7") == run(compiler, "run", folder, "5", "6", "7")
        # What changes while it runs is there only once. Without `static`, everything that a piece has of its own shows.
        code = run(os.environ.get("CLANG", "clang"), "-std=gnu11", "-w", "-DPIECE", "-Dstatic=", "-D_Thread_local=", "-S", "-emit-llvm", "src/runtime.c", "-o", "-")
        own = {n for n, how in re.findall(r"^@(\w+) = (.*?)\bglobal ", code, re.M) if "external" not in how}
        assert "rt_empty" in own and own <= {"rt_empty", "chars", "guesses"}, own
    return f"{first} pieces"


def out_of_stack():
    """Endless calls end with a reason, in a built program too. What was printed before is not lost, even if it runs out while printing."""
    with tempfile.TemporaryDirectory() as d:
        (pathlib.Path(d) / f"main.{name}").write_text("""
function ever(n: int): int { return ever(n + 1) + 1 }
function print(n: int): int uses Console { console.log("before"); return print(n + 1) + 1 }
function main() uses Console {
  console.log("before")
  console.log(args().length > 0 ? print(0) : ever(0))
}
""")
        run(compiler, "build", d, "-o", f"{d}/native")
        for cmd in ([compiler, "run", d], [f"{d}/native"], [compiler, "run", d, "print"], [f"{d}/native", "print"]):
            r = subprocess.run(cmd, capture_output=True, text=True, timeout=60)
            assert r.returncode == 1 and r.stdout.startswith("before\n") and "ran out of stack" in r.stderr, (r.returncode, r.stdout[-200:], r.stderr[-500:])
            assert len(cmd) > 3 or cmd[-1] == "print" or r.stdout == "before\n", r.stdout[-200:]
    return "says so in 4 ways"


def physical_memory():
    if sys.platform == "win32":
        import ctypes
        # The size of what comes back, how full it is, and then how much there is in all.
        found = (ctypes.c_uint64 * 8)(64)
        assert ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(found))
        return found[1]
    total = os.sysconf("SC_PHYS_PAGES") * os.sysconf("SC_PAGESIZE")
    return group_memory(total, pathlib.Path("/proc/self/cgroup"), pathlib.Path("/sys/fs/cgroup")) if sys.platform == "linux" else total


def group_memory(total, groups, root):
    try:
        lines = groups.read_text(errors="replace").splitlines()
    except OSError:
        return total
    for line in lines:
        _, controllers, path = line.split(":", 2)
        if controllers and "memory" not in controllers.split(","):
            continue
        folder, limit = (root / "memory", "memory.limit_in_bytes") if controllers else (root, "memory.max")
        for part in pathlib.PurePosixPath(path).parts[1:] if ".." not in path.split("/") else ():
            folder /= part
        while True:
            try:
                amount = int((folder / limit).read_text())
                if amount > 0:
                    total = min(total, amount)
            except (ValueError, OSError):
                pass
            if folder == root or controllers and folder == root / "memory":
                break
            folder = folder.parent
    return total


def workers(total):
    # Leave half for the system when possible. Even a small computer runs every check, one at a time.
    return max(1, min(4, total // (2 << 30)))


def memory():
    """A program stops before it takes all memory from the others, and says how it can get more."""
    assert [workers(n << 30) for n in (1, 2, 4, 6, 8, 16)] == [1, 1, 2, 3, 4, 4]

    def says(limit):
        gb = lambda b: f"{((b * 1000 + (1 << 29)) >> 30) / 1000:g} GB"
        more = min(2 * limit, 64 << 30)
        return f"ran out of memory. A program may use {gb(limit)}" + (f" here. MAX_MEMORY={gb(more)[:-3]} allows {gb(more)}" if limit < 64 << 30 else "")

    usual = min(physical_memory() // 2 & ~0xffff, 64 << 30)
    with tempfile.TemporaryDirectory() as d:
        (pathlib.Path(d) / f"main.{name}").write_text("""
function main() uses Console {
  // The loop asks for all of its memory at once, so it fails before any of it is touched.
  if (args().length > 0) { let xs: int[] = []; for (let i = 0; i < 20_000_000_000; i++) xs.push(i); console.log(xs.length) }
  let s = "x"
  console.log("before")
  while (s.length < 1_000_000_000) s = s + s
}
test("t", () => { let s = "x"; while (s != "") { s = s + s } })
""")
        run(compiler, "build", d, "-o", f"{d}/native")
        # A built program with a small memory limit must also start in a small address space.
        if sys.platform == "linux":
            # Set the limit in a separate interpreter. The test runner already has threads.
            limited = """import os, resource, sys
resource.setrlimit(resource.RLIMIT_AS, (512 << 20, 512 << 20))
os.execv(sys.argv[1], sys.argv[1:])
"""
            r = subprocess.run([sys.executable, "-c", limited, f"{d}/native", "much"], capture_output=True,
                               text=True, timeout=20, env={**os.environ, "MAX_MEMORY": "0.125"})
            assert (r.returncode, r.stderr.splitlines()[0]) == (1, says(1 << 27)), r
        # Each process has its own limit. Both requests fail before touching the memory.
        together = [start([*cmd, "much"], env={**os.environ, "MAX_MEMORY": limit})
                    for cmd, limit in (([compiler, "run", d], "0.125"), ([f"{d}/native"], "1"))]
        for p, limit in zip(together, (1 << 27, 1 << 30)):
            out, error = finish(p, 20)
            assert (p.returncode, out, error.splitlines()[0]) == (1, "", says(limit)), (out, error)
        for cmd in ([compiler, "run", d], [f"{d}/native"]):
            for set_, more, want in (("0.125", [], says(1 << 27)), ("0.25", [], "ran out of memory. A program may use 0.25 GB here. MAX_MEMORY=0.5 allows 0.5 GB"), ("0.5", [], says(1 << 29)), (None, ["much"], says(usual)), ("none", ["much"], says(usual)), ("512MB", ["much"], says(usual)), ("0.001", [], says(107374182)), ("0.3", [], says(322122547)), ("64", ["much"], says(64 << 30)), ("1000", ["much"], says(64 << 30))):
                env = {k: v for k, v in os.environ.items() if k != "MAX_MEMORY"} | ({"MAX_MEMORY": set_} if set_ else {})
                r = subprocess.run(cmd + more, capture_output=True, text=True, timeout=20, env=env)
                assert (r.returncode, r.stdout, r.stderr.splitlines()[0]) == (1, "" if more else "before\n", want), (cmd, set_, want, r)
        r = subprocess.run([compiler, "test", d], capture_output=True, text=True, timeout=60, env={**os.environ, "MAX_MEMORY": "0.125"})
        assert "ran out of memory. A test may use 1 GB\n" in r.stdout, r
    if sys.platform != "win32":
        cores_share_the_limit()
    return f"stops at {usual / 2**30:g} GB unless told otherwise"


def cores_share_the_limit():
    """Rounds that make lists run in a heap for each core. All of those together may not take more than the program may use."""
    with tempfile.TemporaryDirectory() as d:
        (pathlib.Path(d) / f"main.{name}").write_text("""
function round(n: int, seed: int): int {
  let xs: int[] = []
  for (let i = 0; i < n; i++) if ((i + seed) % 9 != 0) xs.push(i)
  return xs.length + xs[xs.length - 1] % 7
}
function main() uses Console {
  let t = 0
  for (let i = 0; i < 24; i++) t += round(6_000_000, i)
  console.log(t)
}
""")
        run(compiler, "build", d, "-o", f"{d}/native")
        seen = {}
        for how, cmd in (("run", [compiler, "run", d]), ("built", [f"{d}/native"])):
            for cores in ("1", "8"):
                # The limit counts for the program itself, so what the compiler takes comes on top in the first case.
                p = subprocess.Popen(cmd, stdout=subprocess.PIPE, text=True, env={**os.environ, "MAX_MEMORY": "0.5", "MAX_CORES": cores, "SHARE_ALL": "1"})
                out = p.stdout.read()
                _, status, used = os.wait4(p.pid, 0)
                p.returncode = os.waitstatus_to_exitcode(status)
                most = used.ru_maxrss * (1 if sys.platform == "darwin" else 1024)
                seen[how, cores] = (out, p.returncode, most >> 20)
        assert len({r[:2] for r in seen.values()}) == 1 and seen["built", "1"][1] == 0, seen
        assert all(r[2] < 600 for r in seen.values()), seen
        if os.environ.get("SHOW_MEMORY"): print(seen)


def filtered_memory():
    """A list that a filter makes short gives its memory back, wherever it is kept."""
    with tempfile.TemporaryDirectory() as d:
        (pathlib.Path(d) / f"main.{name}").write_text("""
type Row = { xs: int[] }
function short(n: int): int[] {
  let xs: int[] = []
  for (let j = 0; j < 100000; j++) xs.push(j)
  xs = xs.filter(x => x < n)
  return xs
}
function main() uses Console {
  for (let n = 0; n < 2; n++) {
    let rows: Row[] = []
    let kept: int[][] = []
    for (let i = 0; i < 200; i++) rows.push({ xs: [] })
    for (const row of rows) {
      for (let j = 0; j < 100000; j++) row.xs.push(j)
      row.xs = row.xs.filter(x => x < n)
      kept.push(short(n))
    }
    console.log(rows[199].xs.length, kept[199].length, rows[0].xs == kept[0])
  }
}
""")
        run(compiler, "build", d, "-o", f"{d}/native")
        for cmd in ([compiler, "run", d], [f"{d}/native"]):
            r = subprocess.run(cmd, capture_output=True, text=True, timeout=60, env={**os.environ, "MAX_MEMORY": "0.125"})
            assert (r.returncode, r.stdout) == (0, "0 0 true\n1 1 true\n"), (cmd, r)
    return "400 short lists that were long fit into 0.125 GB"


def many_arms():
    """A flat match still has a long chain of branches when the compiler emits it."""
    with tempfile.TemporaryDirectory() as folder:
        d = pathlib.Path(folder)
        file = d / f"main.{name}"
        arms = "".join(f"{i * 7} => {i},\n" for i in range(1000))
        file.write_text("function f(x: int): int { return match (x) {\n" + arms +
                        "_ => 5000\n} }\nfunction main() uses Console { console.log(f(6265), f(6266)) }\n")
        out = d / ("built.exe" if os.name == "nt" else "built")
        run(compiler, "build", file, "-o", out)
        assert run(out).strip() == "895 5000"
        return "1000 arms and a default"


def conditions():
    """A short program with exponentially many paths through its conditions."""
    with tempfile.TemporaryDirectory() as d:
        code = "function f(x: int, y: int): boolean {\n  const b0 = x > 0\n  const b1 = y > 0\n"
        code += "".join(f"  const b{i} = b{i - 2} && b{i - 1}\n" for i in range(2, 61))
        code += '  return b60 }\ntest("shared conditions", () => { expect(f(1, 1) && !f(1, 0)) })\n'
        (pathlib.Path(d) / f"main.{name}").write_text(code)
        r = subprocess.run([compiler, "test", d, "--no-cache"], capture_output=True, text=True, timeout=15)
        assert r.returncode == 0 and "1 passed" in r.stdout, r.stdout + r.stderr
        return "60 shared conditions"


def long_sum():
    """An unoptimized compiler used to exhaust an 8 MB stack before the parser's limit."""
    with tempfile.TemporaryDirectory() as d:
        path = pathlib.Path(d) / f"main.{name}"
        path.write_text("function f(): int { return " + "1+" * 999 + "1 }")
        tests(path)
        path.write_text("function f(): int { return " + "1+" * 1000 + "1 }")
        assert ":1: this expression is too long" in run(compiler, "test", path, "--no-cache", code=1)
        # Writing Array<int> as int[] in the page puts it past the same limit.
        path.write_text("function start(): int { return 0 }\nfunction view(app: Array<int>" + "[]" * 1000 + "): Html { return <main/> }")
        assert ":2: this expression is too long" in run(compiler, "test", path, "--no-cache", code=1)
    return "the last accepted sum and the first rejected one"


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


def check_command():
    """Type-check the whole program without running its tests or main."""
    with tempfile.TemporaryDirectory() as d:
        source = pathlib.Path(d) / f"main.{name}"
        source.write_text('function main() { expect(false) }\ntest("fails", () => { expect(false) })')
        run(compiler, "check", d)
        source.write_text('test("wrong type", () => { if (1) return })')
        out = run(compiler, "check", source, code=1)
        assert "the condition should be boolean" in out, out
    return "valid and invalid programs"


def short_guide():
    """Run every block and compare both sides of every correction with the compiler."""
    page = run(compiler, "guide", "--short")
    assert page == (root / "docs/cheatsheet.md").read_text()
    blocks = re.findall(r"^```js\n(.*?)^```$", page, re.M | re.S)
    assert len(blocks) >= 7 and page.count("```") == 2 * len(blocks)
    for i, block in enumerate(blocks):
        with tempfile.TemporaryDirectory() as d:
            # The imports example names each file in a comment.
            files = re.split(rf"^// (\w+\.{name})\n", block, flags=re.M)
            if len(files) == 1:
                (pathlib.Path(d) / f"main.{name}").write_text(block)
            else:
                assert not files[0]
                for path, source in zip(files[1::2], files[2::2]):
                    (pathlib.Path(d) / path).write_text(source)
            out = run(compiler, "test", d, "--no-cache", timeout=15)
            assert re.search(r"0 failed, [1-9]\d* passed", out), out
            if i == 0:
                assert run(compiler, "run", d) == "Bread [food]\n"
                assert "tag leaves the original alone" in run(compiler, "map", d, "tag", "--tests")
            if i == 2:
                assert subprocess.check_output([compiler, "run", d], input="3\n", text=True, timeout=15) == "###\n"
    rows = re.findall(r"^`([^`]+)` \| `([^`]+)` \| (.+)$", page, re.M)
    assert len(rows) == 10
    with tempfile.TemporaryDirectory() as d:
        source = pathlib.Path(d) / f"main.{name}"
        for wrong, right, message in rows:
            source.write_text(wrong)
            out = run(compiler, "check", source, code=1)
            assert out.splitlines() == [f"{source}:1: {message}", "1 error"], (wrong, out)
            source.write_text(right)
            run(compiler, "check", source)
    return f"{len(blocks)} programs and {len(rows)} corrections"


def guide():
    """Run the guide and the complete examples in the README, including their assertions."""
    text = run(compiler, "guide")
    assert text == (root / "GUIDE.md").read_text()
    sections = re.split(r"(?=^## )", text, flags=re.M)[1:]
    for word in ("Loop", "library", "numbers", "pages", "games", "and"):
        matches = [s for s in sections if word.lower() in s.splitlines()[0].lower()]
        assert matches and run(compiler, "guide", word) == "".join(matches)
    run(compiler, "guide", "no-such-heading", code=2)
    blocks = re.findall(r"```js\n(.*?)```", text, re.S)
    # Check the non-finite results as written next to the operators and library calls.
    examples = re.findall(r"`([^`\n]+)` gives `(NaN|-?Infinity)`", text)
    assert {"1 / 0", "-1 / 0", "0 / 0", 'Number("bad")'} <= {expr for expr, _ in examples}
    checks = "".join(f'  expect(String({expr})).toBe("{value}")\n' for expr, value in examples)
    blocks.append('test("non-finite numbers", () => {\n' + checks + '})\n')
    # The other README snippets are signatures or fragments of a larger program.
    readme = (root / "README.md").read_text()
    programs = [b for b in re.findall(r"```js\n(.*?)```", readme, re.S) if re.search(r"^test\(", b, re.M)]
    assert len(programs) >= 2
    for b in blocks + programs:
        with tempfile.TemporaryDirectory() as d:
            (pathlib.Path(d) / f"main.{name}").write_text(b)
            out = run(compiler, "test", d, "--no-cache", timeout=15)
            if b in programs:
                assert re.search(r"0 failed, [1-9]\d* passed", out), out
    return f"{len(blocks)} guide programs and {len(programs)} README examples"


def mingw_runtime():
    if not shutil.which("clang"):
        return "skipped, because it needs clang"
    check = ["clang", "--target=x86_64-w64-mingw32", "-fsyntax-only"]
    probe = subprocess.run([*check, "-x", "c", "-"], input=b"#include <_mingw.h>\n#include <windows.h>\n", capture_output=True, timeout=60)
    if probe.returncode:
        return "skipped, because clang needs the MinGW headers"
    for flags in ([], ["-DHOSTED"], ["-DJIT"]):
        run(*check, *flags, "src/runtime.c", timeout=60)
    return "clang accepts the Windows runtime for built programs, hosts and the JIT"


def runtime_work(test="runtime"):
    with tempfile.TemporaryDirectory() as d:
        program = pathlib.Path(d) / f"{test}.exe"
        subprocess.run(["clang", "-O2", f"tests/{test}.c", *([] if sys.platform == "win32" else ["-pthread", "-lm"]), "-o", program], cwd=root, check=True, timeout=60)
        if test == "runtime" and sys.platform == "linux":
            fixture = pathlib.Path(d)
            groups = fixture / "groups"
            for version, controllers, folder, limit in ((2, "", fixture, "memory.max"), (1, "cpu,memory", fixture / "memory", "memory.limit_in_bytes")):
                child = folder / "parent" / "child"
                child.mkdir(parents=True)
                groups.write_text(f"1:cpu:/unrelated\n{version}:{controllers}:/parent/child\n")
                (child / limit).write_text("max" if version == 2 else str(2**63 - 4096))
                (child.parent / limit).write_text(str(1 << 30))
                for cap in (2 << 30, 1 << 29):
                    (folder / limit).write_text(str(cap))
                    want = min(cap, 1 << 30)
                    assert group_memory(8 << 30, groups, fixture) == want
                    subprocess.run([program, groups, fixture, str(want)], check=True, timeout=15)
        return subprocess.check_output([program], text=True, timeout=15).strip()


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


def borrowed_rows():
    """Rust compile failures, both backends, and replay across a changed rule."""
    host = ("-q", "--release", "--manifest-path", "bench/inside/Cargo.toml", "--features", "live")
    run("cargo", "test", *host, "--lib", "--example", "targets")
    run("cargo", "test", *host, "--doc")
    check = ("cargo", "run", *host, "--example", "targets", "--")
    with tempfile.TemporaryDirectory() as folder:
        trace = pathlib.Path(folder) / "wave"
        assert "matched 100 ticks" in run(*check, "--seed", seed, "--record", trace)
        assert "matched 100 ticks" in run(*check, "--built", "--replay", trace)
        wrong = trace.with_suffix("." + name)
        wrong.write_text("function pick(a: Unit[], b: int[], i: int): int { return -2 }")
        p = start((*check, "--replay", trace, "--rule=" + str(wrong)))
        out, err = finish(p)
        assert p.returncode == 1 and "tick 0, unit 0" in err and "got -2" in err, out + err
    return "checked layouts, borrowed bounds, recovery and first difference"


def built_in():
    """Also without the optimizer, in a folder of its own, so that nothing has to be built twice."""
    built = ("cargo", "run", "-q", "--release", "--manifest-path", "tests/built/Cargo.toml", "--bin", "check")
    plain = start(built, env={**os.environ, "SKIP_OPTIMIZER": "1", "CARGO_TARGET_DIR": str(root / "tests/built/target/plain")})
    try:
        out = run(*built, "--features", "live").strip()
        # The same build has the test of values that Rust holds.
        run("cargo", "test", "-q", "--release", "--lib", "--manifest-path", "tests/built/Cargo.toml", "--features", "live")
        out += ". " + run(*built[:-1], "copies", "--features", "live", "--", str(seed), "3000").splitlines()[0].split(" moved")[0] + " moved"
    finally:
        text = "".join(finish(plain))
    assert plain.returncode == 0, "without the optimizer: " + text[-1500:]
    return out + ", and without the optimizer"


class Jobs(dict):
    """Two checks with one name would mean that one of them never runs."""
    def __setitem__(self, name, job):
        assert name not in self, f"two checks are called {name}"
        super().__setitem__(name, job)


jobs = Jobs({f"tests in {p}": (lambda p=p: tests(p)) for p in ["tests/language." + name, "tests/single." + name, "tests/lists." + name, "tests/trees." + name, "tests/change." + name, "tests/generics." + name, "tests/functions." + name, "tests/components." + name, "tests/texts." + name, "tests/control." + name, "tests/numbers." + name, "tests/modules", "tests/own/language", "tests/own/imports", "tests/own/names", "tests/own/compare", "tests/own/page", "tests/own/game", "tests/seen", *(f"examples/{e.name}" for e in sorted((root / "examples").iterdir()))]})
jobs["failure messages"] = fails
jobs["calls on failure"] = lambda: run(sys.executable, "tests/traces.py", compiler).strip()
jobs["profiler"] = lambda: run(sys.executable, "tests/profiler.py", compiler).strip()
jobs["samples at the end of the stack"] = lambda: runtime_work("profile")
jobs[f"lines of a profile {seed}"] = lambda: run(sys.executable, "tests/fuzz_profile.py", compiler, seed, seconds).strip()
jobs["zero bytes in file paths"] = file_paths
jobs["tests in tests/tables"] = lambda: tests("tests/tables")
jobs["constant tables in the browser"] = lambda: browser("tests/tables", 12)
jobs["tests in tests/wide"] = lambda: tests("tests/wide")
jobs["wide state in the browser"] = lambda: browser("tests/wide", 12)
jobs["wide recursive calls in the browser"] = lambda: browser("tests/wide-call", 12)
jobs["draw and sound get copies in the browser"] = lambda: browser("tests/browser", 3)
jobs["subnormal remainder in the browser"] = lambda: browser("tests/limits", 1)
jobs["reading decimals"] = lambda: browser("tests/decimals", 1)
jobs["cached decimals"] = decimal_cache
for e in sorted((root / "examples").iterdir()):
    if any("function draw(" in f.read_text() for f in e.glob(f"*.{name}")):
        jobs[f"{e.name} in the browser"] = lambda e=e: browser(f"examples/{e.name}", 12000)
# At the minimum of 60 random programs these both produce just three overflows.
for s in (32, 115):
    jobs[f"counting loop coverage {s}"] = lambda s=s: run(sys.executable, "tests/fuzz_counts.py", compiler, s, 0).strip()
jobs[f"limits of an int {seed}"] = lambda: run(sys.executable, "tests/fuzz_bounds.py", compiler, seed, seconds).strip()
jobs[f"lengths of lists {seed}"] = lambda: run(sys.executable, "tests/fuzz_length.py", compiler, seed, seconds).strip()
jobs[f"loops that count {seed}"] = lambda: run(sys.executable, "tests/fuzz_counts.py", compiler, seed, seconds).strip()
jobs[f"small choices {seed}"] = lambda: run(sys.executable, "tests/fuzz_choices.py", compiler, seed, seconds).strip()
jobs[f"order and names {seed}"] = lambda: run(sys.executable, "tests/fuzz_order.py", compiler, seed, seconds).strip()
for s in (seed, seed + 1):
    jobs[f"random programs {s}"] = lambda s=s: run(sys.executable, "tests/fuzz_values.py", compiler, s, seconds).strip()
jobs[f"remembered recordings {seed}"] = lambda: run(sys.executable, "tests/replay_cache.py", compiler, seed, seconds).strip()
jobs[f"cached results {seed}"] = lambda: run(sys.executable, "tests/fuzz_cache.py", compiler, seed, seconds).strip()

for s in (seed, seed + 1):
    jobs[f"broken source {s}"] = lambda s=s: run(sys.executable, "tests/fuzz_source.py", compiler, s, seconds).strip()
jobs[f"random maps {seed}"] = lambda: run(sys.executable, "tests/fuzz_maps.py", compiler, seed, seconds).strip()
jobs[f"random texts {seed}"] = lambda: run(sys.executable, "tests/fuzz_texts.py", compiler, seed, seconds).strip()
jobs[f"stable sorts and nested lists {seed}"] = lambda: run(sys.executable, "tests/fuzz_collections.py", compiler, seed, seconds).strip()
jobs[f"results across builds {seed}"] = lambda: run(sys.executable, "tests/fuzz_results.py", compiler, seed).strip()
jobs[f"numbers at both precisions {seed}"] = lambda: run(sys.executable, "tests/fuzz_numbers.py", compiler, seed, seconds).strip()
jobs["comparing fuzz results"] = fuzz_output.check
jobs["Python test discovery"] = lambda: run(sys.executable, "tests/review.py").strip()
jobs["runner without Node"] = lambda: run(sys.executable, "tests/without_node.py").strip()
if os.name == "posix":
    jobs["runner prepares the build folder"] = lambda: run(sys.executable, "tests/check_build_dirs.py").strip()
    jobs["runner catches incomplete optimized output"] = lambda: run(sys.executable, "tests/check_fuzz_opt.py").strip()
jobs["first failure before allocation"] = lambda: run(sys.executable, "tests/first_failure.py", compiler).strip()
jobs["copy coverage limits"] = copy_coverage
jobs["clang finishes"] = lambda: run(sys.executable, "tests/clang_ends.py", compiler).strip()
jobs["hundreds of copies between variables"] = lambda: run(sys.executable, "tests/many_copies.py", compiler).strip()
jobs["published numbers"] = lambda: run(sys.executable, "bench/claims.py", "--check").strip()
def needs_node(job):
    return job if shutil.which("node") else lambda: "skipped, because it needs node"


jobs[f"nested values across builds and web pages {seed}"] = needs_node(lambda: run(sys.executable, "tests/fuzz_torture.py", compiler, seed).strip())
jobs[f"contact counts {seed}"] = lambda: run(sys.executable, "tests/fuzz_contacts.py", compiler, seed).strip()
jobs[f"neighbor rows {seed}"] = lambda: run(sys.executable, "tests/fuzz_neighbors.py", compiler, seed).strip()
jobs[f"loops on several cores {seed}"] = lambda: run(sys.executable, "tests/fuzz_cores.py", compiler, seed, seconds).strip()
jobs[f"rounds that make lists on several cores {seed}"] = lambda: run(sys.executable, "tests/fuzz_alone.py", compiler, seed, seconds).strip()
jobs[f"functions that call themselves on several cores {seed}"] = lambda: run(sys.executable, "tests/fuzz_trees.py", compiler, seed, seconds).strip()
jobs[f"rows that change before they are added {seed}"] = lambda: run(sys.executable, "tests/fuzz_rows.py", compiler, seed, seconds).strip()
jobs[f"lists of lists that are made first {seed}"] = lambda: run(sys.executable, "tests/fuzz_made_first.py", compiler, seed, seconds).strip()
jobs[f"changed parameters {seed}"] = lambda: run(sys.executable, "tests/fuzz_parameters.py", compiler, seed).strip()
jobs[f"type parameters and copies {seed}"] = lambda: run(sys.executable, "tests/fuzz_generics.py", compiler, seed, seconds).strip()
jobs[f"functions as arguments {seed}"] = lambda: run(sys.executable, "tests/fuzz_functions.py", compiler, seed, seconds).strip()
jobs["own functions with the library's names"] = lambda: run(sys.executable, "tests/own_names.py", compiler).strip()
jobs[f"ref arguments and callbacks {seed}"] = lambda: run(sys.executable, "tests/fuzz_calls.py", compiler, seed, seconds).strip()
jobs[f"match and loops in each other {seed}"] = lambda: run(sys.executable, "tests/fuzz_match.py", compiler, seed, seconds).strip()
jobs[f"programs split into files {seed}"] = lambda: run(sys.executable, "tests/fuzz_modules.py", compiler, seed, seconds).strip()
jobs[f"saved values in changed code {seed}"] = lambda: run(sys.executable, "tests/fuzz_save.py", seed, seconds).strip()
jobs[f"watch {seed}"] = lambda: run(sys.executable, "tests/fuzz_watch.py", compiler, seed, seconds).strip()
for s in (seed, seed + 1):
    jobs[f"copies stay copies {s}"] = lambda s=s: run(sys.executable, "tests/fuzz_copies.py", compiler, s, seconds).splitlines()[0]
jobs[f"small lists off the heap {seed}"] = lambda: run(sys.executable, "tests/fuzz_tables.py", compiler, seed, seconds).strip()
jobs["changing a game while it runs"] = lambda: play("examples/squeeze")
for s in (seed, seed + 1):
    jobs[f"with and without the optimizer {s}"] = lambda s=s: run(sys.executable, "tests/fuzz_opt.py", compiler, s, seconds).strip()
    jobs[f"the same as in Python {s}"] = lambda s=s: run(sys.executable, "tests/fuzz_reference.py", compiler, s, seconds).splitlines()[0]
for kind in ("deep", "large", "long", "wrong"):
    jobs[f"at the edge: {kind} {seed}"] = lambda kind=kind: run(sys.executable, "tests/stress.py", compiler, seed, seconds, kind).splitlines()[0]
jobs["renaming the language"] = rename
jobs["playing without a window"] = drive
jobs["overlapping key presses"] = keys
jobs["rules that bots try to break"] = bots
jobs["closed pipe"] = closed_pipe
jobs["heap in a crash dump"] = heap_dump
jobs["one line of console input"] = one_line
jobs["only text from outside"] = only_text
jobs["shared rounds are written once"] = rounds_once
jobs["programs with input"] = programs
jobs["recording a random start"] = needs_node(lambda: run("node", "tests/random_start.mjs", compiler).strip())
jobs["scripts with keys and own input"] = lambda: run(sys.executable, "tests/drive_input.py", compiler).strip()
jobs["late orders"] = lambda: run(sys.executable, "tests/late_orders.py", compiler).strip()
for case in sorted((root / "tests").glob("map*.py")):
    jobs[case.stem] = lambda case=case: run(sys.executable, case, compiler).strip()
jobs["invalid replay recordings"] = lambda: run(sys.executable, "tests/replay_files.py", compiler).strip()
jobs["replay impact"] = lambda: run(sys.executable, "tests/impact.py", compiler).strip()
jobs["watch rests after a bad save"] = lambda: watch_rest(True)
jobs["watch rests between saves"] = lambda: watch_rest(False)
jobs["watching replays"] = watch_replays
jobs["watching replays through a link"] = lambda: watch_replays(True)
jobs["imports that change"] = imports
for case in ("missing file", "missing folder", "bad import", "replacement", "link", "parent", "folder link", "bad saves", "returning folder"):
    jobs["watch sources " + case] = lambda case=case: watch_sources(case)
if sys.platform == "linux":
    jobs["watch sources during refresh"] = lambda: watch_sources("during refresh")


def page(path, script="page.cjs"):
    """Clicks on a page at random, or does what the script says."""
    if not os.environ.get("PLAYWRIGHT"):
        return "skipped, like the other tests with a browser"
    with tempfile.TemporaryDirectory() as d:
        run(compiler, "web", path, "-o", d)
        return run("node", f"tests/{script}", d + "/index.html", seconds).strip()


def page_cache():
    """Reading T in the handler makes a cycle for the cache, but not for evaluation."""
    code = '''type App = { n: int }
function start(): App { return { n: 0 } }
function view(app: App): Html { return <button onClick={() => app.n = T.length}>Add</button> }
const T = Page.text(view(start()))
test("constant", () => { expect(T.length > 0) })
test("view", () => { expect(Page.text(view(start())).length > 0) })
test("handler", () => { expect(Page.click(start(), Page.text(view(start()))).n > 0) })
'''
    with tempfile.TemporaryDirectory() as d:
        src = pathlib.Path(d) / f"main.{name}"
        for old, new in [("Add", "Add"), ("Add", "More"), ("T.length}", "T.length + 1}"), ("const T = ", 'const T = "!" + ')]:
            code = code.replace(old, new)
            src.write_text(code)
            assert "3 passed, 0 cached" in run(compiler, "test", src)
            assert "0 passed, 3 cached" in run(compiler, "test", src)
    return "the view, the handler and the constant each change all three hashes"


def page_errors():
    """Page.click failures should point to the call in the program."""
    with tempfile.TemporaryDirectory() as d:
        src = pathlib.Path(d) / f"main.{name}"
        page = '''function start(): int { return 0 }
function view(app: int): Html {
  return <button onClick={() => {
    app = Page.click(app, "Nope")
  }}>Add</button>
}
'''
        for cmd, body, line in [
            ("test", 'test("bad", () => { const n = Page.click(start(), "Nope") })', 7),
            ("run", 'function main() { const n = Page.click(start(), "Nope") }', 7),
            ("test", 'test("inside", () => { const n = Page.click(start(), "Add") })', 4),
        ]:
            src.write_text(page + body)
            result = start([compiler, cmd, src])
            text = "".join(finish(result))
            assert result.returncode == 1 and "page:" not in text, text
            if sys.platform == "win32":
                # A failure inside the runtime has no callers on Windows.
                message = "this expectation is false: the left side is Nope, and the right is Add"
                if cmd == "run":
                    assert text.splitlines() == [message], text
                else:
                    assert text.splitlines()[1:-1] == [f"  {src}:7: {message}"], text
            else:
                assert f"{src.name}:{line}: this expectation is false" in text, text
        other = src.with_name(f"other.{name}")
        src.write_text(page)
        other.write_text('\nconst N = Page.click(start(), "Nope")')
        text = run(compiler, "test", d, code=1)
        assert f"{other.name}:2: while computing `N`" in text and "page:" not in text, text
        src.write_text('import { Z } from "./other"\n' + page)
        other.write_text("\nexport const Z = [1][3]")
        text = run(compiler, "test", src, code=1)
        assert f"{other.name}:2: while computing `Z`" in text and text.count("while computing") == 1, text
    return "page failures point to the call or the imported constant"


jobs["page cache"] = page_cache
jobs["page errors"] = page_errors


def page_constants():
    """The handler reads the constant later, when the button is clicked."""
    import queue
    with tempfile.TemporaryDirectory() as d:
        root = pathlib.Path(d)
        src = root / f"main.{name}"
        pages = []
        for value, read in [("view(start())", "Page.text(P)"), ("Page.text(view(start()))", "P")]:
            code = f'''type App = {{ text: string }}
function start(): App {{ return {{ text: "" }} }}
function view(app: App): Html {{
  if (app.text != "") return <p>{{app.text}}</p>
  const suffix = "!"
  return <button onClick={{() => app.text = {read} + suffix}}>Add</button>
}}
const P = {value}
test("the title", () => {{ expect({read}).toBe("Add") }})
'''
            src.write_text(code)
            results = queue.Queue()
            with subprocess.Popen([compiler, "watch", src], stdout=subprocess.PIPE, text=True) as watcher:
                def listen(stream, results):
                    for line in stream:
                        results.put(line)

                threading.Thread(target=listen, args=(watcher.stdout, results), daemon=True).start()
                try:
                    wait_for(results, "1 passed")
                    for label in ("Add", "More"):
                        if label == "More":
                            src.write_text(code.replace(">Add<", ">More<"))
                            wait_for(results, "the left side is More")
                        if os.environ.get("PLAYWRIGHT"):
                            site = root / str(len(pages))
                            run(compiler, "web", src, "-o", site)
                            pages.append(site / "index.html")
                finally:
                    watcher.kill()
                    watcher.wait(timeout=10)
        if pages:
            run("node", "tests/page-constants.cjs", *pages)
    return "watch and Chromium saw both titles" if pages else "watch saw both titles"


jobs["constants in a page"] = page_constants


def page_memo():
    with tempfile.TemporaryDirectory() as d:
        code = f"tests/page-memo.{name}"
        run(compiler, "web", code, "-o", d)
        run(compiler, "build", code, "-o", f"{d}/native")
        got = {run(compiler, "run", code), run(f"{d}/native"), run("node", "tests/page-memo.mjs", f"{d}/index.html")}
        assert got == {"0,Infinity\n0,-Infinity\nNaN,NaN\nInfinity,0\n-Infinity,0\n"}, got
    return "component arguments survive between renders"


jobs["lists kept by a page"] = needs_node(page_memo)
jobs["tests in tests/page"] = lambda: tests("tests/page")
jobs["tests in tests/page-import"] = lambda: tests("tests/page-import")
jobs["a page that changes"] = lambda: page("tests/page")
jobs["tests in tests/page-events"] = lambda: tests("tests/page-events")
jobs["events of a page"] = lambda: page("tests/page-events", "page-events.cjs")
jobs["the example page"] = lambda: page("examples/todo")
for f in ("trees", "change", "generics", "functions", "numbers"):
    jobs[f"optimized {f}"] = lambda f=f: optimized(f)
jobs["the guide"] = guide
jobs["short guide"] = short_guide
jobs["check command"] = check_command
jobs["what errors say"] = errors
jobs["long sum"] = long_sum
jobs["shared conditions"] = conditions
jobs["a match with many arms"] = many_arms
jobs["cached runtime"] = cached_runtime
jobs["cached live game"] = needs_node(lambda: run("node", "tests/live_cache.mjs", compiler).strip())
jobs[f"live replacements {seed}"] = needs_node(lambda: run("node", "tests/fuzz_live.mjs", compiler, seed).strip())
if sys.platform == "linux":
    jobs["cached live game without wasm-ld in PATH"] = needs_node(lambda: run("env", "-u", "CLANG", "node", "tests/live_cache.mjs", compiler, "--without-linker").strip())
jobs["an executable in pieces"] = in_pieces
jobs["a program that runs out of stack"] = out_of_stack
jobs["a program that runs out of memory"] = memory
jobs["memory of filtered lists"] = filtered_memory
def new():
    with tempfile.TemporaryDirectory() as d:
        run(compiler, "new", f"{d}/app")
        assert (pathlib.Path(d) / "app/AGENTS.md").read_text() == run(compiler, "guide", "--short")
        return run(compiler, "test", f"{d}/app", "--no-cache").strip()
jobs["a new program"] = new
jobs["a new game"] = lambda: run(sys.executable, "tests/new_game.py", compiler).strip()
jobs["tests that run out of time or stack"] = lambda: run(sys.executable, "tests/ends.py", compiler).strip()
def windows_lines():
    """Git can give each file the line breaks of Windows."""
    with tempfile.TemporaryDirectory() as d:
        for f in ("language", "change"):
            text = (root / f"tests/{f}.{name}").read_bytes().replace(b"\r\n", b"\n").replace(b"\n", b"\r\n")
            (pathlib.Path(d) / f"{f}.{name}").write_bytes(text)
        return [run(compiler, "test", f"{d}/{f}.{name}", "--no-cache").strip() for f in ("language", "change")][1]
jobs["line breaks of Windows"] = windows_lines
jobs["speed of an executable"] = speed
jobs["runtime work"] = runtime_work
jobs["MinGW runtime"] = mingw_runtime
jobs["saving in a web page"] = needs_node(save_web)
jobs["numbers as text"] = needs_node(lambda: run("node", "tests/numbers.mjs", compiler, name).strip())
jobs["Rust documentation examples"] = lambda: run("cargo", "test", "-q", "--release", "--doc").strip().splitlines()[-1]
jobs["typing in an editor"] = lambda: run(sys.executable, "tests/editor.py", compiler).strip()
jobs["shared rename"] = lambda: run(sys.executable, "tests/shared_rename.py", compiler).strip()
jobs["member completion"] = lambda: run(sys.executable, "tests/completion.py", compiler).strip()
jobs["borrowed rows"] = borrowed_rows
built_check = "code that is built into a program"
jobs[built_check] = built_in
jobs["scripts on several threads"] = lambda: run("cargo", "run", "-q", "--release", "--features", "live", "--manifest-path", "tests/built/Cargo.toml", "--bin", "threads", seed + 1).strip()
jobs["loading from Rust"] = lambda: run("cargo", "test", "-q", "--release", "--no-fail-fast", "--lib", "--test", "script", "--test", "boundary", "--test", "engine", "--test", "single", "--test", "fields", "--test", "reload", "--test", "lists", "--test", "state", "--test", "panic", "--test", "alarm", "--test", "border", "--test", "save", "--test", "review", "--test", "steps", "--test", "small", "--test", "hashes", "--test", "no_memory").strip().splitlines()[-1]


def timed(name, job):
    check.name, check.end = name, time.time() + LIMIT
    print(f"      {name} starts", flush=True)
    return job()


failed = skips = 0
# Like each test, each program we start gets 1 GB. Four simultaneous programs can't each take half the
# computer, and tests on small computers get the same allowance. memory() also checks the actual default.
os.environ["MAX_MEMORY"] = "1"
# Other loops over small lists each time. The test names its seed if it fails.
os.environ.setdefault("LOOPS_SEED", str(seed))
# The live build can replace an empty target while the other build creates target/plain.
# Make the parent before any of the builds start.
if word in built_check:
    (root / "tests/built/target").mkdir(exist_ok=True)
with concurrent.futures.ThreadPoolExecutor(workers(physical_memory())) as pool:
    todo = {pool.submit(timed, n, j): n for n, j in jobs.items() if word in n}
    for f in concurrent.futures.as_completed(todo):
        failed += f.exception() is not None
        skipped = not f.exception() and str(f.result()).startswith("skipped")
        skips += skipped
        print("FAIL" if f.exception() else "skip" if skipped else "ok  ", f"{todo[f]}: {f.exception() or f.result()}", flush=True)
print(f"{len(todo) - failed - skips} passed, {failed} failed, {skips} skipped")
# Nothing that passed is no success.
sys.exit(failed > 0 or skips == len(todo))
