"""Both builds must see their shared parent even in a fresh checkout."""
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

with tempfile.TemporaryDirectory() as folder:
    root = Path(folder)
    (root / "tests/built").mkdir(parents=True)
    (root / "examples").mkdir()
    for name in ("Cargo.toml", "tests/run.py", "tests/fuzz_output.py"):
        shutil.copy(Path(__file__).resolve().parents[1] / name, root / name)
    cargo = root / "cargo"
    cargo.write_text("""#!/bin/sh
test -d tests/built/target || { echo 'missing parent' >&2; exit 1; }
echo built
""")
    cargo.chmod(0o755)
    result = subprocess.run([sys.executable, root / "tests/run.py", "1", "code that is built into a program"],
                            env={**os.environ, "PATH": folder}, capture_output=True, text=True, timeout=20)
    assert result.returncode == 0 and "1 passed" in result.stdout, result
