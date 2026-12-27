"""Navigate checked definitions, their callers and tests without running the program."""
from pathlib import Path
import subprocess
import sys
import tempfile

compiler = Path(sys.argv[1]).resolve()
ext = compiler.stem

with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    game = root / f"rules.{ext}"
    game.write_text("""type State = { score: int }
const POINTS = 2
function step(w: State, input: int): State {
  w.score += input * POINTS
  return w
}
function play(w: State): State {
  return step(w, 1)
}
function log(ref w: State) uses Console { w = play(w); console.log(w) }
function same<T>(v: T): T { return v }
function unrelated(step: int): int { return step }
test("wins", () => { expect(play({ score: 0 }).score).toBe(same(2)) })
test("other", () => { expect(unrelated(1)).toBe(1) })
""")

    def run(*args, ok=True):
        r = subprocess.run([compiler, "map", ".", *args], cwd=root, capture_output=True, text=True, timeout=20)
        out = r.stdout + r.stderr
        assert (r.returncode == 0) == ok, out
        return out

    page = run()
    assert game.name in page and "step" in page and "2 tests" in page, page
    view = run("step", "--tests")
    assert f"{game.name}:3" in view and "step(w: State, input: int): State" in view and "no effects" in view, view
    assert f"{game.name}:8" in view and "play" in view and f"{game.name}:13" in view and "wins" in view, view
    assert "unrelated" not in view and "other" not in view and "log" not in view, view
    assert "wins" not in run("step")
    assert "log(ref w: State)" in run("log") and "uses Console" in run("log")
    assert "wins" in run("POINTS", "--tests") and "wins" in run("State", "--tests")
    assert "same<T>(v: T): T" in run("same") and "wins" in run("same", "--tests")
    assert "missing" in run("missing", ok=False)
    game.write_text("function step() { missing() }")
    assert f"{game.name}:1" in run("step", ok=False)

    # Different declarations with the same spelling, including aliases.
    game.write_text("export function step(): int { return 1 }\n")
    (root / f"second.{ext}").write_text("export function step(): int { return 2 }\n")
    (root / f"main.{ext}").write_text('import { step as move } from "./rules"\n'
        'import { step as jump } from "./second"\n'
        'test("walk", () => { expect(move()).toBe(1) })\n'
        'test("leap", () => { expect(jump()).toBe(2) })\n')
    both = run("step", "--tests")
    assert both.count("function step") == 2 and "walk" in both and "leap" in both, both
    one = run("move", "--tests")
    assert "walk" in one and "leap" not in one and game.name in one, one

    # Large projects still have a one-page overview.
    game.write_text(game.read_text() + "".join(f"function f{i}(): int {{ return {i} }}\n" for i in range(1000)))
    page = run()
    assert len(page.encode()) <= 4096 and "1002 functions" in page and page == run(), page
print("map finds declarations, effects, users and tests")
