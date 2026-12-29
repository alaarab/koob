"""Judge one finished project, without writing into the writer's directory."""
import argparse
import difflib
import os
import platform
import shutil
import subprocess
import tempfile
from pathlib import Path

here = Path(__file__).resolve().parent
parser = argparse.ArgumentParser()
parser.add_argument("language", choices=["koob", "rust"])
parser.add_argument("project", type=Path)
args = parser.parse_args()
cases = sorted(here.glob("*.in"))
if not cases:
    raise SystemExit("no cases")

with tempfile.TemporaryDirectory() as temp:
    root = Path(temp) / "game"
    shutil.copytree(args.project, root, ignore=shutil.ignore_patterns("target", ".git"))
    if args.language == "rust":
        host = platform.machine() + "-unknown-linux-gnu"
        cmd = ["cargo", "build", "--offline", "--target", host]
        binary = Path(temp) / host / "debug/frost"
    else:
        binary = Path(temp) / "frost"
        cmd = [os.environ.get("KOOB", "koob"), "build", ".", "-o", binary]
    subprocess.run(cmd, cwd=root, env=dict(os.environ, CARGO_TARGET_DIR=temp), check=True, timeout=90)
    failures = 0
    for case in cases:
        expected = case.with_suffix(".out").read_text()
        result = subprocess.run([binary], input=case.read_text(), cwd=root,
                                capture_output=True, text=True, timeout=5)
        if result.returncode or result.stdout != expected:
            failures += 1
            print(case.name, "exit", result.returncode, result.stderr[:500])
            diff = difflib.unified_diff(expected.splitlines(True), result.stdout.splitlines(True))
            print("".join(diff)[:800])
    print(f"{len(cases) - failures}/{len(cases)} cases passed")
    raise SystemExit(bool(failures))
