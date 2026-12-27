"""A generic body is a caller before anything needs a specialization."""
from pathlib import Path
import subprocess
import sys
import tempfile

compiler = Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory() as tmp:
    path = Path(tmp) / f"main.{compiler.stem}"
    path.write_text("""function delta(): int { return 1 }
function size<T>(xs: T[]): int {
  return xs.length + delta()
}
function count<T>(xs: T[]): int { return size(xs) }
function unused<T>(xs: T[], delta: int): int { return delta }
test("direct", () => { expect(delta()).toBe(1) })
""")

    def lookup(name):
        return subprocess.check_output([compiler, "map", tmp, name, "--tests"], text=True, timeout=10)

    view = lookup("delta")
    assert "used by size" in view and f"{path}:3" in view and "unused" not in view, view
    assert "used by count" in lookup("size"), lookup("size")
    with path.open("a") as code:
        code.write('test("indirect", () => { expect(count([1])).toBe(2) })\n')
    view = lookup("delta")
    assert view.count("used by size") == 1 and 'test "indirect"' in view, view
print("unused and instantiated generic callers")
