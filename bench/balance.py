"""Compare fresh processes on the complete grid, including startup and the printed report.

Usage from the repository root after building both executables (see examples/balance):
    python3 bench/balance.py target/release/koob target/balance target/reference [ROUNDS]
"""
import os
from statistics import median
import subprocess
import sys
from time import perf_counter_ns

import conditions

compiler, built, rust = sys.argv[1:4]
rounds = int(sys.argv[4]) if len(sys.argv) > 4 else 9
conditions.show({"Koob": conditions.all_threads(), "Rust": conditions.all_threads()}, compiler)
assert rounds > 0
live = [compiler, "run", "examples/balance"]
programs = {"live": live, "built": [built], "Rust": [rust]}
cores = int(os.environ.get("MAX_CORES", os.cpu_count() or 1))
assert 1 <= cores <= 64


def run(cmd, **env):
    environment = {**os.environ, **env}
    start = perf_counter_ns()
    out = subprocess.check_output(cmd, env=environment, text=True, timeout=15)
    return out, (perf_counter_ns() - start) / 1e6


def check_replays(game, report):
    # Both turn logs must end with the margins that put this pair in the report.
    lines = report.splitlines()
    assert len(lines) == 6 and lines[0].startswith("wins over 1000 of 1000 pairs,"), report
    for row in lines[3:]:
        _, seed, _, opponent, old, _, new = row.split()
        assert (int(old) > 0) != (int(new) > 0), row
        turns, _ = run([built, game, seed, opponent])
        assert [line.split("/")[-1] for line in turns.splitlines()] == [old, new], (row, turns)


# Agreement on total wins alone could hide offsetting mistakes. Check
# another 250 seeds as well, outside the timing loop.
reference, _ = run([rust, "margins"])
margins, _ = run([compiler, "run", "bench/balance.koob"])
assert len(reference.splitlines()) == 4000
if reference != margins:
    for row, (expected, got) in enumerate(zip(reference.splitlines(), margins.splitlines()), 1):
        if expected != got:
            raise AssertionError((row, expected, got))
    raise AssertionError("incomplete or extra rows in the margin comparison")
print("8,000 margins and recorded endings agree")

for game in ("volley", "race"):
    expected, _ = run([rust, game], MAX_CORES="1")
    print(game, expected, sep="\n", end="")
    check_replays(game, expected)
    for n in sorted({1, cores}):
        times = {name: [] for name in programs}
        for i in range(rounds):
            order = list(programs)
            # Rotate the first program and reverse the order every three rounds.
            order = order[i % 3:] + order[:i % 3]
            for name in reversed(order) if i % 6 >= 3 else order:
                cmd = [*programs[name], game]
                if name != "Rust":
                    cmd.append("full")
                got, ms = run(cmd, MAX_CORES=str(n))
                assert got == expected, (cmd, got, expected)
                times[name].append(ms)
        for name, samples in times.items():
            print(f"{n:2} cores {name:5} median {median(samples):.3f} ms, max {max(samples):.3f} ms",
                  " ".join(f"{x:.3f}" for x in samples), flush=True)
