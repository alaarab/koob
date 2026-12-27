"""Warm lookups must follow edits even when size and timestamps don't change."""
from pathlib import Path
import os
import subprocess
import sys
import tempfile

compiler = Path(sys.argv[1]).resolve()
ext = compiler.stem

with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp) / "project"
    root.mkdir()
    cache = root / f".{ext}-map-cache"
    game = root / f"game.{ext}"
    calls = root / f"tests.{ext}"
    game.write_text("function add(x: int): int { return x + 1 }\n"
                    "function sub(x: int): int { return x - 1 }\n" +
                    "".join(f"function f{i}(): int {{ return {i} }}\n" for i in range(5000)))
    calls.write_text('test("case", () => { expect(add(0)).toBe(1) })\n')

    def lookup(*args, error=False):
        r = subprocess.run([compiler, "map", ".", *args], cwd=root, text=True, capture_output=True, timeout=20)
        assert (r.returncode != 0) == error, r
        return r.stdout + r.stderr

    first = lookup("add", "--tests")
    assert "case" in first and cache.is_file(), first
    assert first == lookup("add", "--tests") == lookup("add", "--tests", "--no-cache")
    assert lookup() == lookup("--no-cache")
    assert "case" not in lookup("sub", "--tests")
    stamp = calls.stat()
    calls.write_text(calls.read_text().replace("add", "sub"))
    os.utime(calls, ns=(stamp.st_atime_ns, stamp.st_mtime_ns))
    assert "case" not in lookup("add", "--tests")
    assert "case" in lookup("sub", "--tests")
    cache.write_bytes(b"bad")
    assert "case" in lookup("sub", "--tests")
    calls.rename(root / f"renamed.{ext}")
    assert f"renamed.{ext}:1" in lookup("sub", "--tests")
    calls.write_text("/*")
    assert f"tests.{ext}:1" in lookup("add", error=True)
    calls.unlink()
    (root / f"renamed.{ext}").unlink()
    assert "case" not in lookup("sub", "--tests")

    # Imported files outside the directory aren't in its source digest.
    other = root.parent / f"shared.{ext}"
    other.write_text("export function shared(): int { return 3 }")
    game.write_text('import { shared } from "../shared"\n' + game.read_text())
    assert f"shared.{ext}:1" in lookup("shared")
    other.write_text("/*")
    assert f"shared.{ext}:1" in lookup("shared", error=True)
print("map verifies the complete source before reusing an index")
