"""Time the first baseline and each save through the last verdict on 500 distinct recordings.
Usage: python3 bench/impact_many.py COMPILER [SAVES] [rocks]
"""
from pathlib import Path
import subprocess
import sys
import tempfile
import time

import conditions

compiler = Path(sys.argv[1])
saves = int(sys.argv[2]) if len(sys.argv) > 2 else 5
rocks = sys.argv[3:] == ["rocks"]
conditions.show({"Koob": conditions.all_threads()}, compiler)
game = """function start(): int { return 0 }
function step(w: int, input: int): int {
  if (input == 0) return 0
  return w SIGN input
}
"""

with tempfile.TemporaryDirectory() as folder:
    root = Path(folder)
    code = root / ("main." + compiler.stem)
    replays = root / "replays"
    replays.mkdir()
    if rocks:
        source = Path(__file__).resolve().parents[1] / "examples" / "rocks" / ("rocks." + compiler.stem)
        (root / source.name).symlink_to(source)
        game = "const BONUS = SIGN1\n"
    for i in range(500):
        if rocks:
            reset = "set world.score = 0" if i % 2 else ""
            (replays / f"{i:03}.play").write_text(f"random {i}\nset world.score = BONUS\n2 {reset}\n")
            continue
        reset = "1 input 0\n" if i % 2 else ""
        (replays / f"{i:03}.play").write_text(f"input 0\n0.5 input {i + 1}\n{reset}2\n")

    def save(sign):
        tmp = code.with_suffix(".new")
        tmp.write_text(game.replace("SIGN", "" if rocks and sign == "+" else sign))
        tmp.replace(code)

    save("+")
    start = time.perf_counter()
    with subprocess.Popen([compiler, "impact", root], stdout=subprocess.PIPE, text=True) as watcher:
        try:
            assert watcher.stdout.readline().strip() == "baseline: 500 replays"
            print(f"baseline {(time.perf_counter() - start) * 1000:.1f} ms", flush=True)
            for i in range(saves):
                start = time.perf_counter()
                save("+" if i % 2 else "-")
                if not i % 2:
                    assert "edited " in watcher.stdout.readline()
                changed = 0 if i % 2 else 500
                for j in range(changed):
                    end = "same" if j % 2 else "different"
                    line = watcher.stdout.readline().strip()
                    assert line.endswith(f"{j:03}.play: first difference at tick {0 if rocks else 31}, {end} final state"), line
                    detail = watcher.stdout.readline().strip()
                    expected = "world.score: 1 -> -1" if rocks else f"world: {j + 1} -> {-j - 1}"
                    assert detail == expected, detail
                if changed:
                    # Which edit it was.
                    line = watcher.stdout.readline()
                    assert ": changed 500 replays, " in line, line
                    # The lines before and after that edit are indented.
                    while (line := watcher.stdout.readline()).startswith("  "):
                        pass
                else:
                    line = watcher.stdout.readline()
                assert line.strip() == f"{changed} of 500 replays changed, 0 not compared"
                print(f"save {i + 1}: {(time.perf_counter() - start) * 1000:.1f} ms", flush=True)
        finally:
            watcher.kill()
            watcher.wait()
