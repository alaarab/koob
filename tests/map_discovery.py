"""Map and test see the same unregistered cases and saved recordings."""
from pathlib import Path
import subprocess
import sys
import tempfile

compiler = sys.argv[1]
ext = Path(compiler).stem

with tempfile.TemporaryDirectory() as folder:
    root = Path(folder)
    cases = root / "nested"
    plays = root / "replays"
    cases.mkdir()
    plays.mkdir()
    (root / f"game.{ext}").write_text("""export function start(): int { return 0 }
export function step(w: int, input: int): int { return w + scale(input) }
function scale(n: int): int { return n * RATE }
const RATE = 2
function bonus(): int { return 1 }
""")
    case = cases / f"case.{ext}"
    case.write_text('import { step as move } from "../game"\n'
                    'test("through alias", () => { expect(move(0, 1)).toBe(2) })\n')
    (cases / f"other.{ext}").write_text('import { start } from "../game"\n'
                                       'test("first state", () => { expect(start()).toBe(0) })\n')
    (plays / "first.play").write_text("# advance on line three\ninput 1\n1 expect world == 120\n")
    (plays / "instant.play").write_text("# start only\n0.00\n")
    (plays / "again.play").write_text("input 1\nuntil world >= 2\n")
    (plays / "still.play").write_text("# step and scale in a comment\nexpect bonus() == 1\n")

    def run(*args):
        r = subprocess.run([compiler, args[0], root, *args[1:]], capture_output=True, text=True, timeout=20)
        assert r.returncode == 0, r.stdout + r.stderr
        return r.stdout

    tests = run("test", "--no-cache", "--list")
    assert "pass through alias" in tests and "pass first state" in tests, tests
    for symbol in ("step", "scale", "RATE"):
        view = run("map", symbol, "--tests")
        assert any('test "through alias"' in line and line.endswith(f"{case}:2") for line in view.splitlines()), view
        assert "first.play:3" in view and "again.play:2" in view, view
        assert "still.play" not in view and "first state" not in view, view

    view = run("map", "bonus", "--tests")
    assert "still.play:2" in view and "again.play" not in view and "first.play" not in view, view
    # A deliberately false assertion must never execute during lookup.
    with (root / f"game.{ext}").open("a") as code:
        code.write("function draw(w: int) uses Canvas { clear(0) }\n")
        code.write("function update(w: int, input: int): int { return input }\n")
    (plays / "still.play").write_text("# no ticks\nexpect false\ndraw\n")
    view = run("map", "draw", "--tests")
    assert "still.play:3" in view and "first.play" not in view, view
    view = run("map", "update", "--tests")
    assert "first.play:3" in view and "again.play:2" in view and "still.play" not in view, view
    assert "first.play" not in run("map", "step", "--tests")
    view = run("map", "start", "--tests")
    assert "still.play:2" in view and "instant.play:2" in view, view

    (plays / "still.play").write_text("expect missing()\n")
    result = subprocess.run([compiler, "map", root, "step", "--tests"], capture_output=True, text=True, timeout=20)
    assert "still.play:1" in result.stderr + result.stdout, result

print("map follows nested tests, imported names and checked recording expressions")
