"""Recording lines and reachability stay with the right script across batches."""
from pathlib import Path
import subprocess
import sys
import tempfile

compiler = Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    (root / f"game.{compiler.stem}").write_text("""function start(): int { return 0 }
function step(w: int, input: int): int { return w + input }
function extra(): int { return 1 }
""")
    scripts = root / "replays"
    scripts.mkdir()
    for i in range(525):
        text = f"input {i}\n1\n" if i % 2 == 0 else "expect extra() == 1\n"
        (scripts / f"{i:04}.play").write_text(text)
    for name in ["step", "extra", "start"]:
        out = subprocess.check_output([compiler, "map", ".", name, "--tests"], cwd=root, text=True, timeout=20)
        found = [row.strip().replace("\\", "/") for row in out.splitlines() if row.strip().startswith("recording ")]
        line = 2 if name == "step" else 1
        expected = [f"recording ./replays/{i:04}.play:{line}" for i in range(525)
                    if name == "start" or (i % 2 == 0) == (name == "step")]
        assert found == expected, (name, len(found), found[:3], found[-3:])
print("525 recordings with alternating paths in two batches")
