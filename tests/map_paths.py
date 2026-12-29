"""Calls through cycles, generic instances, callback arguments and rules."""
from pathlib import Path
import subprocess
import sys
import tempfile

compiler = Path(sys.argv[1]).resolve()
ext = compiler.stem

with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    source = root / f"main.{ext}"
    source.write_text("""function helper(): int { return 2 }
function f(): int { return 1; helper() }
test("through f", () => { expect(f() == 1) })
function action() {}
test("direct", () => { return; action() })
test("in an arm", () => { const x = match (1) { 0 => { return; helper() }, _ => 1 } })
function change(x: int): int { return x + 1 }
function other(x: int): int { return x - 1 }
function apply(x: int, f: (x: int) => int): int { return f(x) }
function via(x: int): int { return apply(x, change) }
function left(x: int): int { return x > 1 ? right(x-1) : via(x) }
function right(x: int): int { return left(x-1) }
function start(): int { return 1 }
function step(w: int, input: int): int { return right(input) }
never("a negative step", (w: int) => left(w) < 0)
test("positive", () => { expect(step(0, 2)).toBe(2) })
test("negative", () => { expect(apply(1, other)).toBe(0) })
""")

    def view(*args):
        return subprocess.check_output([compiler, "map", root, *args], text=True, timeout=10)

    helper = view("helper", "--tests")
    assert "used by f" in helper and '"through f"' in helper, helper
    assert '"in an arm"' in helper, helper
    assert '"direct"' in view("action", "--tests")
    change = view("change", "--tests")
    assert "positive" in change and '"negative"' not in change, change
    assert "used by via" in change and "used by function " not in change, change
    callers = view("left", "--tests")
    assert 'rule "a negative step"' in callers and "Play.rule_" not in callers, callers
    assert "right" in callers and "positive" in callers, callers
    assert "negative" in view("other", "--tests") and "positive" not in view("other", "--tests")
    # A page should identify the entry points even after hundreds of helpers.
    source.write_text("".join(f"function item{i}(): int {{ return {i} }}\n" for i in range(250)) + source.read_text())
    page = view()
    assert "start" in page and "step" in page and "1 file " in page and "Play.rule_" not in page, page
    assert len(page.encode()) <= 4096 and len(page.splitlines()) <= 32, page
print("map follows callback arguments, recursive calls and named rules")
