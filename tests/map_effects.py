"""A callback may add effects to a particular use of a function."""
from pathlib import Path
import subprocess
import sys
import tempfile

compiler = Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory() as tmp:
    source = Path(tmp) / f"main.{compiler.stem}"
    source.write_text("""function apply(f: () => void) { f() }
function announce() uses Console { console.log("hello") }
function main() uses Console { apply(announce) }
test("quiet", () => { apply(() => {}) })
""")
    out = subprocess.check_output([compiler, "map", tmp, "apply", "--tests"], text=True)
    assert "Console" in out and "no effects" not in out and "callback" in out and "quiet" in out, out
    out = subprocess.check_output([compiler, "map", tmp, "announce", "--tests"], text=True)
    assert "uses Console" in out and "quiet" not in out, out
print("callbacks can add effects")
