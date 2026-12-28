"""Run with python3 tests/without_node.py. Missing Node should show up in the skip count."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

runner = Path(__file__).with_name("run.py")
with tempfile.TemporaryDirectory() as empty:
    for check in ("saving in a web page", "nested values across builds", "numbers as text"):
        result = subprocess.run([sys.executable, runner, "6", check], env={**os.environ, "PATH": empty},
                                text=True, capture_output=True, timeout=20)
        assert "1 skipped" in result.stdout, (check, result.stdout, result.stderr)
