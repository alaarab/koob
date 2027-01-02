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

def compare_versions(before, after, command):
    with tempfile.TemporaryDirectory() as folder:
        old, new = (Path(folder) / name for name in ("old", "new"))
        for at, text in [(old, before), (new, after)]:
            (at / "replays").mkdir(parents=True)
            (at / ("main." + Path(compiler).stem)).write_text(text)
            (at / "replays" / "a.play").write_text(command)
        r = subprocess.run([compiler, "impact", new, "--against", old], capture_output=True, text=True, timeout=20)
        return r.returncode, r.stdout + r.stderr


def difference(before, after, command, tick, path, left, right):
    code, out = compare_versions(before, after, command)
    assert code == 1 and "1 of 1 replays changed" in out, out
    assert f"first difference at tick {tick}" in out and f"{path}: {left} -> {right}" in out, out


# Type names alone are not part of play. The first changed tick can be
# later than a rename, including in a payload or a list initially empty.
counter = """type World = { n: int }
function start(): World { return { n: 0 } }
function step(w: World, input: int): World { w.n += input; return w }
"""
renamed = counter.replace("World", "State")
code, out = compare_versions(counter, renamed, "input 1\n1\n")
assert code == 0 and "0 of 1 replays changed" in out, out
difference(counter, renamed.replace("+= input", "+= input * 2"), "input 1\n1\n", 1, "world.n", "1", "2")
events = """enum Event { Add(int), End }
type World = { events: Event[] }
function start(): World { return { events: [] } }
function step(w: World, input: int): World { w.events.push(Event.Add(input)); return w }
"""
renamed = events.replace("Event", "Change")
code, out = compare_versions(events, renamed, "input 1\n1\n")
assert code == 0 and "0 of 1 replays changed" in out, out
difference(events, renamed.replace("Add(input)", "Add(input + 1)"), "input 1\n1\n", 1, "world.events[0].Add[0]", "1", "2")

# An enum's first case can change its meaning while retaining the value 0.
outcome = """enum Result { Win, Lose }
type World = { result: Result }
function start(): World { return { result: Result.Win } }
function step(w: World, input: int): World { return w }
"""
difference(outcome, outcome.replace("Win, Lose", "Lose, Win").replace("Result.Win", "Result.Lose"),
           "input 0\n1\n", 0, "world.result", "Result.Win", "Result.Lose")
mode = """enum Mode { Calm, Mad }
function start(): Mode { return Mode.Calm }
function step(w: Mode, input: int): Mode { return w }
"""
difference(mode, mode.replace("Calm, Mad", "Mad, Calm").replace("Mode.Calm", "Mode.Mad"),
           "input 0\n1\n", 0, "world", "Mode.Calm", "Mode.Mad")

# A new recursive case can put an existing payload into a one-item
# box without changing its logical value. A real list is still a list.
flat = """enum World { A(State), C }
enum State { X, Y }
function start(): World { return World.A(State.X) }
function step(w: World, input: int): World { return w }
"""
deep = flat.replace("X, Y", "X, Y, Z(World)")


def payload(text, n):
    return text.replace("X, Y", "X(int), Y").replace("State.X", f"State.X({n})")


for old, new in [(flat, deep), (deep, flat)]:
    code, out = compare_versions(old, new, "input 1\n1\n")
    assert code == 0 and "0 of 1 replays changed" in out, out
    difference(old, new.replace("State.X", "State.Y"), "input 1\n1\n", 0, "world.A[0]", "State.X", "State.Y")
    code, out = compare_versions(payload(old, 43), payload(new, 43), "input 1\n1\n")
    assert code == 0 and "0 of 1 replays changed" in out, out
    difference(payload(old, 43), payload(new, 42), "input 1\n1\n", 0, "world.A[0].X[0]", "43", "42")
listed = flat.replace("A(State)", "A(State[])").replace("A(State.X)", "A([State.X])")
difference(deep, listed, "input 1\n1\n", 0, "world.A[0]", "State.X", "State[]")

# A game can expose its result separately, or only show it on the canvas.
base = source.replace("RATE", "1")
result = base + """enum Result { Win, Lose }
function result(w: int): Result { return w == 3 ? Result.Win : Result.Lose }
"""
difference(result, result.replace("Result.Win", "Result.Lose"),
           "input 1\n1\n", 3, "result", "Result.Win", "Result.Lose")
draw = base + """function draw(w: int) uses Canvas {
  clear(0)
  if (w == 4) label(10, 20, 8, 0, "Win")
}
"""
difference(draw, draw.replace("Win", "Lose"),
           "input 1\n1\n", 4, "draw[1].label.text", '"Win"', '"Lose"')
difference(draw, draw.replace("clear(0)", "clear(3)"),
           "input 1\n1 draw\n", 0, "draw[0].clear.color", "0", "3")
nested = """enum Answer { One(string), Other(int) }
type World = { table: Record<string, Answer[]> }
function start(): World { return { table: { hello: [Answer.Other(3), Answer.One("Win")] } } }
function step(w: World, input: int): World { return w }
"""
difference(nested, nested.replace("Win", "Lose"),
           "input 0\n1\n", 0, 'world.table["hello"][1].One[0]', '"Win"', '"Lose"')
number = """function start(): number { return -0.0 }
function step(w: number, input: int): number { return w }
"""
difference(number, number.replace("-0.0", "0.0"), "input 0\n1\n", 0, "world", "-0.0", "0.0")


difference(result, base, "input 1\n1\n", 0, "result", "Result.Lose", "<missing>")
difference(draw, base, "input 1\n1\n", 0, "draw[0]", "clear(0)", "<missing>")
empty = """type World = { ready: boolean }
function start(): World { return { ready: true } }
function step(w: World, input: int): World { return w }
"""
difference(nested, empty, "input 0\n1\n", 0, 'world.table["hello"][0]', 'Answer.Other', '<missing>')
recursive = """enum Tree { Leaf(int), Branch(Tree) }
function start(): Tree { return Tree.Leaf(1) }
function step(w: Tree, input: int): Tree { return Tree.Branch(w) }
"""
difference(recursive, recursive.replace("Leaf(1)", "Leaf(9)"), "input 0\n7\n", 0, "world.Leaf[0]", "1", "9")

# Of several edits, the one that changed the play is named, with its line before and now.
several = """const SPEED = 1
const LIVES = 3
type World = { x: int, lives: int }
function start(): World { return { x: 0, lives: LIVES } }
function step(w: World, input: int): World {
  w.x += input * SPEED
  if (w.x == 20) w.lives--
  return w
}
function spare(): int { return 1 }
"""
edited = several.replace("return 1", "return 2").replace("w.x == 20", "w.x == 30").replace("const LIVES", "// Hearts.\nconst LIVES")
code, out = compare_versions(several, edited, "input 1\n1\n")
assert code == 1 and ":8: changed 1 replay, 0 with another end, first " in out and "a.play at tick 20" in out, out
assert "- if (w.x == 20) w.lives--" in out and "+ if (w.x == 30) w.lives--" in out, out
assert out.count(": changed ") == 1 and "no single edit" not in out, out
# Each of two edits changes the play by itself. The one that comes first hides the other.
code, out = compare_versions(several, several.replace("SPEED = 1", "SPEED = 2").replace("lives--", "lives -= 2"), "input 1\n1\n")
assert code == 1 and ":1: changed 1 replay, 1 with another end" in out and out.count(": changed ") == 1, out
# Of two lines next to each other only one matters. They are one edit, and the right line is named.
for speed, lives, line, was, now in [("1", "4", 2, "const LIVES = 3", "const LIVES = 4"), ("2", "3 ", 1, "const SPEED = 1", "const SPEED = 2")]:
    code, out = compare_versions(several, several.replace("SPEED = 1", "SPEED = " + speed + " // Steps.").replace("LIVES = 3", "LIVES = " + lives), "input 1\n1\n")
    assert code == 1 and f":{line}: changed 1 replay" in out and out.count(": changed ") == 1 and f"- {was}" in out and f"+ {now}" in out, out
# More lines than before can't be matched one by one, so all of them are shown.
code, out = compare_versions(several, several.replace("  if (w.x == 20)", "  // Later is fairer.\n  if (w.x == 30)"), "input 1\n1\n")
assert code == 1 and ":7-8: changed 1 replay" in out, out
assert "- if (w.x == 20) w.lives--\n  + // Later is fairer.\n  + if (w.x == 30) w.lives--" in out, out
long = several.replace("  return w\n", "".join(f"  w.lives += {i}\n" for i in range(1, 10)) + "  return w\n")
code, out = compare_versions(several, long, "input 1\n1\n")
assert code == 1 and ":8-16: changed 1 replay" in out and "+ w.lives += 6\n  + and 3 more lines" in out, out
# What wasn't tried is said: edits after the first 16, and replays after the first 64.
spares = several + "".join(f"// {i}\nfunction spare{i}(): int {{ return 1 }}\n" for i in range(20))
code, out = compare_versions(spares, spares.replace("return 1", "return 2"), "input 1\n1\n")
assert code == 0 and "tried" not in out, out
late = spares + "const LATE = 1\n"  # Right below the last of them, so these two are one edit.
late = late.replace("w.lives--", "w.lives -= LATE")
code, out = compare_versions(late, late.replace("return 1", "return 2").replace("LATE = 1", "LATE = 2"), "input 1\n1\n")
assert code == 1 and "1 of 1 changed by none of the 16 edits that were tried, of 21" in out and "no single edit" not in out, out
with tempfile.TemporaryDirectory() as folder:
    old, new = (Path(folder) / name for name in ("old", "new"))
    for at, text in [(old, several), (new, edited)]:
        (at / "replays").mkdir(parents=True)
        (at / ("main." + Path(compiler).stem)).write_text(text)
        for i in range(70):
            (at / "replays" / f"{i}.play").write_text("input 1\n1\n")
    r = subprocess.run([compiler, "impact", new, "--against", old], capture_output=True, text=True, timeout=20)
    assert "changed 64 replays" in r.stdout and "only the 64 earliest of 70 changed replays were tried" in r.stdout, r.stdout
# Only both together compile.
code, out = compare_versions(several, several.replace("SPEED = 1", "PACE = 2").replace("* SPEED", "* PACE"), "input 1\n1\n")
assert code == 1 and "1 of 1 changed by no single edit" in out, out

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
            assert "idle.play" not in report and report.count("world: 1 -> 2") == 2, report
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
