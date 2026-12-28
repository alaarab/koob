"""Small programs that a review found going wrong. Each case runs by itself, also if one before it failed.

python3 tests/review.py COMPILER [WORD]"""
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import threading

compiler = pathlib.Path(sys.argv[1]).resolve()
word = sys.argv[2] if len(sys.argv) > 2 else ""
root = pathlib.Path(__file__).resolve().parent.parent
kind = compiler.stem


def run(*args, **more):
    p = subprocess.run([str(a) for a in args], capture_output=True, text=True, timeout=60, **more)
    return p.returncode, p.stdout + p.stderr


def constant_in_the_library(folder):
    """A constant that fails inside of a library function is a mistake in the user's file."""
    source = folder / f"main.{kind}"
    source.write_text("\nconst Z = (5.5).toFixed(40)\nfunction main() uses Console { console.log(Z) }\n")
    code, out = run(compiler, "run", source)
    assert code == 1 and f"main.{kind}:2:" in out, out


def swapped_cases(folder):
    """Two cases that change places keep their numbers, but the state is another one."""
    old, new = folder / "old", folder / "new"
    text = """enum Mode { CASES }
function start(): Mode { return Mode.FIRST }
function step(w: Mode, input: int): Mode { return w }
"""
    for at, cases, first in (old, "Calm, Mad", "Calm"), (new, "Mad, Calm", "Mad"):
        (at / "replays").mkdir(parents=True)
        (at / f"main.{kind}").write_text(text.replace("CASES", cases).replace("FIRST", first))
        (at / "replays" / "a.play").write_text("input 0\n1\n")
    code, out = run(compiler, "impact", new, "--against", old)
    assert "1 of 1 replays changed" in out, out


# Large enough to be built in pieces, with PIECE.
PIECES = "\n".join(f"function f{i}(n: int): int {{ let t = n; for (let i = 0; i < n; i++) t = (t * {i + 3} + i) % 1009; return t }}" for i in range(12))
PIECES += "\nfunction main() uses Console { console.log(" + " + ".join(f"f{i}(9)" for i in range(12)) + ") }\n"


def replaced_compiler(folder):
    """A new compiler with the same version text makes new objects, wherever the build was started."""
    if sys.platform != "linux":
        return "only on Linux"
    clang = shutil.which("clang")
    assert clang, "needs clang"
    tool = folder / "tool" / "bin"
    tool.mkdir(parents=True)
    real = pathlib.Path(clang).resolve()
    shutil.copy2(real, tool / "clang")
    lib = real.parent.parent / "lib"
    (folder / "tool" / "lib").symlink_to(lib)
    source = folder / f"main.{kind}"
    source.write_text(PIECES)
    for name, start in ("elsewhere", root), ("a folder around it", folder):
        cache = folder / name.replace(" ", "_")
        env = {**os.environ, "PATH": f"{tool}:{os.environ['PATH']}", "XDG_CACHE_HOME": str(cache), "PIECE": "1"}
        count = []
        for _ in range(2):
            code, out = run(compiler, "build", source, "-o", folder / "exe", env=env, cwd=start)
            assert code == 0, out
            count.append(sum(1 for f in cache.rglob("*.o")))
            with open(tool / "clang", "ab") as f:
                f.write(b"x")
        assert count[0] > 0 and count[1] == 2 * count[0], f"started in {name}: {count[0]} objects, then {count[1]}"


def killed_build(folder):
    """A build killed together with its compiler leaves files that clang had not finished. The next build removes them."""
    source = folder / f"main.{kind}"
    source.write_text(PIECES)
    temp = folder / "temp"
    left = temp / f"{kind}-1-2"
    left.mkdir(parents=True)
    (left / ".building-pieces").write_bytes(b"\0")
    (left / "0.c").write_text("")
    (left / "0-39f7a5d6.o.tmp").write_text("half")
    env = {**os.environ, "TMPDIR": str(temp), "TEMP": str(temp), "TMP": str(temp), "PIECE": "1"}
    code, out = run(compiler, "build", source, "-o", folder / "exe", env=env)
    assert code == 0, out
    assert not left.exists(), sorted(p.name for p in left.iterdir())


def every_test_runs(folder):
    """A test that nothing calls can't fail."""
    callers = [root / "tests/run.py", *(root / ".github/workflows").glob("*.yml")]
    called = "\n".join(p.read_text() for p in callers)
    globs = re.findall(r'glob\("([^"]+\.py)"\)', called)
    # This one compares two compilers, so it is for a person who has both.
    by_hand = ["run.py", "review.py", "impact_compare.py"]
    missing = []
    for path in sorted((root / "tests").glob("*.py")):
        others = "".join(p.read_text() for p in (root / "tests").glob("*.py") if p not in (path, pathlib.Path(__file__).resolve()))
        used = path.name in called or f"import {path.stem}" in others or f"from {path.stem} import" in others
        used |= any(path.match(g) for g in globs)
        if not used and path.name not in by_hand:
            missing.append(path.name)
    assert not missing, f"nothing calls {', '.join(missing)}"


def enum_that_starts_to_hold_itself(folder):
    """A value that is the same before and after is no change, also when its type gets a case that holds the enum around it."""
    text = """enum World { A(State), C }
enum State { CASES }
function start(): World { return World.A(State.X) }
function step(w: World, input: int): World { return w }
"""
    flat, deep = folder / "flat", folder / "deep"
    for at, cases in (flat, "X, Y"), (deep, "X, Y, Z(World)"):
        (at / "replays").mkdir(parents=True)
        (at / f"main.{kind}").write_text(text.replace("CASES", cases))
        (at / "replays" / "a.play").write_text("input 1\n1\n")
    for new, old in (deep, flat), (flat, deep):
        code, out = run(compiler, "impact", new, "--against", old)
        assert "0 of 1 replays changed" in out, out


def editor_after_a_type_changed(folder):
    """An object can get its type from its fields alone. Its file names no type, but a change to the type still breaks it."""
    files = {"types": "type P = { x: int }\n", "use": "function f(): int { const p = { x: 1 }; return p.x }\n"}
    changed = {"types": "type P = { y: int }\n"}
    paths = {f: (folder / f"{f}.{kind}").resolve() for f in files}
    for f, text in files.items():
        paths[f].write_text(text)
    p = subprocess.Popen([str(compiler), "editor"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, cwd=folder)
    marks = {}

    def send(**message):
        body = json.dumps({"jsonrpc": "2.0", **message}).encode()
        p.stdin.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
        p.stdin.flush()

    def ask(n, method, params):
        send(id=n, method=method, params=params)
        while True:
            size = int(p.stdout.readline().split(b":")[1])
            p.stdout.readline()
            answer = json.loads(p.stdout.read(size))
            if answer.get("method") == "textDocument/publishDiagnostics":
                marks[answer["params"]["uri"]] = [d["message"] for d in answer["params"]["diagnostics"]]
            if answer.get("id") == n:
                return

    # An answer comes after everything that was sent before it.
    look = {"textDocument": {"uri": paths["types"].as_uri()}, "position": {"line": 0, "character": 0}}
    stop = threading.Timer(60, p.kill)
    stop.start()
    try:
        ask(1, "initialize", {"rootUri": folder.resolve().as_uri(), "capabilities": {}})
        send(method="initialized", params={})
        for f, text in files.items():
            send(method="textDocument/didOpen", params={"textDocument": {"uri": paths[f].as_uri(), "languageId": kind, "version": 1, "text": text}})
        ask(2, "textDocument/hover", look)
        assert not any(marks.values()), marks
        for f, text in changed.items():
            paths[f].write_text(text)
            send(method="textDocument/didChange", params={"textDocument": {"uri": paths[f].as_uri(), "version": 2}, "contentChanges": [{"text": text}]})
        ask(3, "textDocument/hover", look)
    finally:
        stop.cancel()
        p.kill()
        p.wait()
    code, out = run(compiler, "run", folder)
    assert code and f"use.{kind}:1:" in out, out
    assert marks.get(paths["use"].as_uri()), "the editor shows nothing, but a run says: " + out


def renamed_type(folder):
    """A type's name is no part of the state. Its new name must not hide what really changed either."""
    text = """type World = { n: int }
function start(): World { return { n: 0 } }
function step(w: World, input: int): World { w.n += input; return w }
"""
    named = text.replace("World", "State")
    for at, code in ("old", text), ("renamed", named), ("changed", named.replace("+= input", "+= input * 2")):
        (folder / at / "replays").mkdir(parents=True)
        (folder / at / f"main.{kind}").write_text(code)
        (folder / at / "replays" / "a.play").write_text("input 1\n1\n")
    code, out = run(compiler, "impact", folder / "changed", "--against", folder / "old")
    assert "world.n: 1 -> 2" in out, out
    code, out = run(compiler, "impact", folder / "renamed", "--against", folder / "old")
    assert "0 of 1 replays changed" in out, out


failed = 0
for case in constant_in_the_library, swapped_cases, replaced_compiler, killed_build, every_test_runs, \
        enum_that_starts_to_hold_itself, editor_after_a_type_changed, renamed_type:
    if word not in case.__name__:
        continue
    with tempfile.TemporaryDirectory() as folder:
        try:
            print("ok  ", case.__name__, case(pathlib.Path(folder)) or "")
        except AssertionError as e:
            failed += 1
            print("FAIL", case.__name__, str(e).strip().replace(folder, "")[:400], sep=" ")
sys.exit(failed > 0)
