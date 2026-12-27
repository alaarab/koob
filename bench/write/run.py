"""Check the six pairs. Add --runs 5 on Linux to count instructions and measure elapsed time."""
import argparse
import os
from pathlib import Path
import platform
import re
from statistics import median
import subprocess
import tempfile
from time import perf_counter_ns

here = Path(__file__).resolve().parent
root = here.parents[1]
name = re.search(r'^name = "(.+)"', (root / "Cargo.toml").read_text(), re.M)[1]
compiler = root / "target/release" / name
env = {**os.environ, "MAX_CORES": "1"}
programs = ("fight", "shop", "ball", "chat", "units", "bot")


def workload(case, scale):
    if case == "fight":
        return b"LRRLRLLR LRRLLRLR\nLLLLLLLL RRRRRRRR\nLRLRLRLR LRLRLRLR\n" * (2000 * scale)
    if case == "shop":
        # Two rounds restore the opening seat as well as stock and gold.
        turns = ("buy A claw\nbuy B rune\nbuy A shield\nbuy B rune\n"
                 "pass A\npass B\nagain A\nagain B\n")
        other = turns.translate(str.maketrans("AB", "BA"))
        return ("join A\njoin B\n" + (turns + other) * (1000 * scale)).encode()
    if case == "ball":
        return "".join(f"{i} R9 U3 D7 L4 R8 U4\n" for i in range(3000 * scale)).encode()
    if case == "chat":
        cycle = "drop B\nsay A hi\nsay C one\nsay A two\nsay C three\njoin B\nsay B back\n"
        return ("join A\njoin B\njoin C\n" + cycle * (1000 * scale)).encode()
    if case == "units":
        # Increasing IDs give the ordered map its cheap insertion order.
        n = 8000 * scale
        rows = [f"u{i:06}\t123456\t{i}\tu{i+1:06}\n" for i in range(1, n)]
        return ("id\thp\tcost\tupgrade\n" + "".join(rows) + f"u{n:06}\t123456\t{n}\t-\n").encode()
    if case == "bot":
        return b"LRRLRLLR\nLLRRLRRR\nLLLLLLLL\nRRRRRRRR\n" * (40 * scale)
    raise ValueError(case)


def run(cmd, data=b""):
    return subprocess.run(cmd, input=data, env=env, stdout=subprocess.PIPE, check=True, timeout=60).stdout


def build(case, temp):
    folder = here / case
    built, rust, tests = (temp / suffix for suffix in ("built", "rust", "tests"))
    flags = ["-Ctarget-cpu=x86-64-v2"] if platform.machine() in ("x86_64", "AMD64") else []
    rs = ["rustc", "--edition=2021", "-O", *flags, folder / "main.rs"]
    run([compiler, "test", folder, "--no-cache"])
    run([compiler, "build", folder, "-o", built])
    run([*rs, "--test", "-o", tests])
    run([tests])
    run([*rs, "-o", rust])
    commands = {"Rust": [rust], "built": [built], "live": [compiler, "run", folder]}
    data, expected = [(folder / f"{file}.txt").read_bytes() for file in ("input", "expected")]
    for mode, cmd in commands.items():
        check(case, mode, run(cmd, data), expected)
    print(f"{case} tests and transcript passed", flush=True)
    return commands


def check(case, mode, got, expected):
    if got != expected:
        i = next((i for i, (a, b) in enumerate(zip(got, expected)) if a != b), min(len(got), len(expected)))
        raise ValueError(f"{case} {mode} at byte {i}, got {got[i:i+60]!r}, expected {expected[i:i+60]!r}")


def measure(case, commands, count, runs):
    samples = {mode: [[], [], []] for mode in commands}
    for scale in (1, 2):
        data = workload(case, scale)
        expected = run(commands["Rust"], data)
        if not expected:
            raise ValueError(f"No output for {case}")
        order = list(commands)
        for _ in range(runs):
            for mode in order:
                cmd = commands[mode]
                p = subprocess.run([count, *cmd], input=data, env=env, capture_output=True, timeout=60)
                if p.returncode:
                    raise RuntimeError(p.stderr.decode())
                check(case, mode, p.stdout, expected)
                samples[mode][scale - 1].append(int(p.stderr))
                if scale == 2:
                    start = perf_counter_ns()
                    out = run(cmd, data)
                    elapsed = perf_counter_ns() - start
                    check(case, mode, out, expected)
                    samples[mode][2].append(elapsed / 1e6)
            order = order[1:] + order[:1]
    for mode, values in samples.items():
        small, large, ms = map(median, values)
        print(f"{case:6} {mode:5} {small:13,.0f} -> {large:13,.0f} instructions, "
              f"extra {large - small:12,.0f}, large {ms:8.3f} ms", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--runs", type=int, default=0)
    parser.add_argument("cases", nargs="*", help=", ".join(programs))
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as d:
        temp = Path(d)
        count = temp / "count"
        if args.runs:
            run(["cc", "-O2", here / "count.c", "-o", count])
        for case in args.cases or programs:
            if case not in programs:
                parser.error(f"unknown program {case}")
            commands = build(case, temp)
            if args.runs:
                measure(case, commands, count, args.runs)


if __name__ == "__main__":
    main()
