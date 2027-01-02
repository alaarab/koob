"""Median wall time for a fresh test command with cached replay results.
Usage: python3 bench/cached_replays.py COMPILER [ROUNDS]"""
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile
import time

import conditions

compiler = Path(sys.argv[1]).resolve()
rounds = int(sys.argv[2]) if len(sys.argv) > 2 else 15
conditions.show({"Koob": conditions.all_threads()}, sys.argv[1])

with tempfile.TemporaryDirectory() as folder:
    root = Path(folder)
    (root / f"main.{compiler.stem}").write_text("""function start(): int { return 0 }
function step(w: int, input: int): int { return w + input }
""")
    replays = root / "replays"
    replays.mkdir()
    previous = 0

    def run():
        start = time.perf_counter_ns()
        out = subprocess.check_output([compiler, "test", root], text=True, timeout=30)
        return (time.perf_counter_ns() - start) / 1e6, out

    for size in (1, 10, 100):
        for i in range(previous, size):
            (replays / f"{i}.play").write_text(f"input {i}\n1 expect world == {60 * i}\n")
        _, out = run()
        assert f"0 failed, {size - previous} passed, {previous} cached" in out, out
        previous = size
        elapsed = []
        for _ in range(rounds):
            ms, out = run()
            assert f"0 failed, 0 passed, {size} cached" in out, out
            elapsed.append(ms)
        print(f"{size:3} cached, {rounds} runs, median {statistics.median(elapsed):.2f} ms")
