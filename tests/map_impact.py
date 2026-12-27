"""A changed or removed declaration leads back to its source, even across imports."""
from pathlib import Path
import subprocess
import sys
import tempfile

compiler = Path(sys.argv[1]).resolve()
ext = compiler.stem

with tempfile.TemporaryDirectory() as tmp:
    before = Path(tmp) / "before"
    after = Path(tmp) / "after"
    for project in [before, after]:
        (project / "replays").mkdir(parents=True)
        (project / "replays" / "round.play").write_text("input 1\n1\n")
        module = "one" if project == before else "two"
        (project / f"main.{ext}").write_text(f'import {{ RATE as gain }} from "./{module}"\n' + """function start(): int { return 0 }
function step(w: int, input: int): int { return w + input * gain }
""")
        (project / f"one.{ext}").write_text("export const RATE = 2\n")
    (before / f"two.{ext}").write_text("export const RATE = 2\nconst OLD = 1\n")
    (after / f"two.{ext}").write_text("// moved\nexport const RATE = 3\nconst NEW = 1\n")
    result = subprocess.run([compiler, "impact", ".", "--against", before], cwd=after,
                            text=True, capture_output=True, timeout=20)
    out = result.stdout + result.stderr
    assert result.returncode == 1 and "1 of 1 replays changed" in out, out
    for text in [f"main.{ext}:1: edited import gain", f"two.{ext}:2: edited const RATE",
                 f"two.{ext}:3: added const NEW", f"two.{ext}:2: removed const OLD",
                 f"{ext} map . RATE --tests", f"{ext} map . gain --tests"]:
        assert text in out, (text, out)
    assert "edited function step" not in out, out
    print("impact names additions, removals, edits and retargeted imports")
