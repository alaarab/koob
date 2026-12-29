"""A bad recording must fail a run, including one with a warm cache."""
from pathlib import Path
import subprocess
import sys
import tempfile

compiler = Path(sys.argv[1]).resolve()


def check(*args, failures):
    r = subprocess.run([compiler, "test", root, *args], capture_output=True, text=True, timeout=15)
    out = r.stdout + r.stderr
    assert r.returncode == int(bool(failures)), out
    for path in failures:
        assert f"FAIL {path}" in out, out
    assert f"{len(failures)} failed" in out, out
    return out


with tempfile.TemporaryDirectory() as folder:
    root = Path(folder)
    code = root / ("main." + compiler.stem)
    code.write_text("""function start(): int { return 0 }
function step(w: int, input: int): int { return w + input }
""")
    replays = root / "replays"
    replays.mkdir()
    valid = replays / "whole.play"
    valid.write_text("input 1\n1 expect world == 60\n")
    assert "1 passed" in check(failures=[])
    assert "1 cached" in check(failures=[])
    bad = {
        "empty": b"",
        "comments": b"# no commands here\n  \n",
        "cut_valid_prefix": b"# recording\ninput 1\n",
        "cut": b"input 1\n1 expect (world ==",
        "unknown": b"other recording\n",
        "foreign": b"\xff\x81\x00",
    }
    paths = []
    for name, data in bad.items():
        paths.append(replays / (name + ".play"))
        paths[-1].write_bytes(data)
    paths.append(replays / "unreadable.play")
    paths[-1].mkdir()
    assert "1 cached" in check(failures=paths)
    assert "1 passed" in check("--no-cache", failures=paths)
    for path in paths:
        path.rmdir() if path.is_dir() else path.unlink()
    valid.unlink()
    replays.rmdir()
    replays.write_text("not a folder")
    check(failures=[replays])

# Compare each failure, including its original file and line, with a run
# where the recording is alone. Neither splitting nor caching may reorder it.
with tempfile.TemporaryDirectory() as folder:
    root = Path(folder)
    (root / ("main." + compiler.stem)).write_text("""function start(): int { return 0 }
function step(w: int, input: int): int {
    if (input == -1) return [0][w + 1]
    return w + input
}
""")
    replays = root / "replays"
    replays.mkdir()
    scripts = [
        b"input 2\n1 expect world == 120",
        b"input 3\n1 expect world == 0",
        b"expect missing()",
        b"input -1\n1",
        b"other",
        b"\xff",
        b"input 7\n1 expect world == 420",
        b"input 5\n2 expect world == 5",
        b"expect world == 0",
    ]
    files = [replays / f"{i}.play" for i in range(len(scripts))]
    failures = [files[i] for i in (1, 2, 3, 4, 5, 7)]
    messages = ""
    for path, script in zip(files, scripts):
        path.write_bytes(script)
        if path in failures:
            messages += check("--no-cache", failures=[path]).split("1 failed,")[0]
        path.unlink()
    for path, script in zip(files, scripts):
        path.write_bytes(script)
    assert check(failures=failures).startswith(messages + "6 failed, 3 passed, 0 cached")
    assert check(failures=failures).startswith(messages + "6 failed, 0 passed, 3 cached")
