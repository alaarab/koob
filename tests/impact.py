"""A passing replay can still change, even when the last tick agrees."""
from pathlib import Path
import queue
import subprocess
import sys
import tempfile
import threading

compiler = sys.argv[1]
source = """function start(): int { return 0 }
function step(w: int, input: int): int {
  if (input == 0) return 0
  return w + input * RATE
}
"""

with tempfile.TemporaryDirectory() as folder:
    root = Path(folder)
    code = root / ("main." + Path(compiler).stem)
    replays = root / "replays"
    replays.mkdir()
    (replays / "idle.play").write_text("input 0\n1\n")
    (replays / "reset.play").write_text("input 0\n0.5 input 1\n1 input 0\n2 expect world == 0\n")
    (replays / "run.play").write_text("input 1\n1 expect world > 0\n")

    def save(rate):
        tmp = code.with_suffix(".new")
        tmp.write_text(source.replace("RATE", rate))
        tmp.replace(code)

    save("1")
    with subprocess.Popen([compiler, "impact", root], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True) as watcher:
        lines = queue.Queue()
        def listen():
            for line in watcher.stdout:
                lines.put(line)
            lines.put(None)

        threading.Thread(target=listen, daemon=True).start()

        def until(end):
            out = ""
            while True:
                line = lines.get(timeout=15)
                assert line is not None, out
                out += line
                if end in line:
                    return out

        try:
            until("baseline: 3 replays")
            save("2")
            report = until("2 of 3 replays changed")
            assert "reset.play: first difference at tick 31, same final state" in report, report
            assert "run.play: first difference at tick 1, different final state" in report, report
            assert "idle.play" not in report, report
            save("missing")
            until("missing")
            save("1")
            until("0 of 3 replays changed")
        finally:
            watcher.kill()
            watcher.wait(timeout=5)

    # Compare two trees once, without changing the baseline or writing pictures.
    old = root / "old"
    old.mkdir()
    (old / code.name).write_text(source.replace("RATE", "1"))
    (old / "replays").mkdir()
    for path in replays.iterdir():
        (old / "replays" / path.name).write_text(path.read_text())

    def compare(status, expected):
        r = subprocess.run([compiler, "impact", code, "--against", old], capture_output=True, text=True, timeout=20)
        out = r.stdout + r.stderr
        assert r.returncode == status and expected in out, out
        return out

    compare(0, "0 of 3 replays changed")
    save("2")
    out = compare(1, "2 of 3 replays changed")
    assert f"{code}:2: edited function step" in out, out
    save("0")
    out = compare(2, "1 not compared")
    assert "FAIL " in out
    assert "run.play: first difference at tick 1, replay failed" in out, out
    save("1")
    (replays / "run.play").unlink()
    (replays / "reset.play").write_text("input 1\n1\n")
    (replays / "new.play").write_text("input 2\n1\n")
    out = compare(2, "3 not compared")
    assert "replay removed" in out and "new or edited replay" in out, out

    draw = source.replace("RATE", "1") + "function draw(w: int) uses Canvas { clear(0) }\n"
    code.write_text(draw)
    (old / code.name).write_text(draw)
    for directory in (replays, old / "replays"):
        (directory / "idle.play").write_text("picture missing_extension\n")
    compare(2, "has to end in .png")

    for directory in (replays, old / "replays"):
        (directory / "idle.play").write_text("input 1\n1092.25 picture frame.png\n")
    compare(2, "3 not compared")
    assert not Path("frame.png").exists() and not (root / "frame.png").exists()
    (old / "replays" / "idle.play").write_text("input 1\n1092.27\n")
    compare(2, "too many samples")

    # The second script can fail in generated code. Its source line, clock
    # and partial trace must belong to it. The third starts clean either way.
    for directory in (replays, old / "replays"):
        for path in directory.glob("*.play"):
            path.unlink()
        (directory / "a.play").write_text("input 1\n1 show world\n")
        (directory / "b.play").write_text("input 1\n0.5 show world\nexpect world == 30\n")
        (directory / "c.play").write_text("input 0\n1 expect world == 0\n")
    (old / code.name).write_text(source.replace("RATE", "1"))
    save("2")
    out = compare(2, "1 of 2 replays changed, 1 not compared")
    assert "b.play:3: this expectation is false" in out and "after 0.50 s" in out, out
    assert "b.play: first difference at tick 1, replay failed" in out, out

    # A compilation error cannot suppress or duplicate either neighbour.
    (old / "replays" / "b.play").write_text("input 1\nexpect ghostValue\n")
    (old / "replays" / "c.play").write_text("input 7\n1 show world\n")
    out = compare(2, "no baseline, 1 failed")
    assert "b.play:2: there is no variable `ghostValue`" in out, out
    assert out.count("1.00 s  60") == out.count("1.00 s  420") == 1, out

    # Overflow inside the shared random input helper has the same location
    # whether a recording is played alone or with others.
    (old / code.name).write_text("function start(): int { return 0 }\n"
                                 "function step(x: int, i: Input): int { return x + 1 }\n")
    for path in (old / "replays").glob("*.play"):
        path.write_text("random 9223372036854775807\n0.1\n")
    out = compare(2, "no baseline, 3 failed")
    assert out.count("page:1: integer overflow") == 3, out
