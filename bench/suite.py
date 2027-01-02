"""Compares ordinary programs in the language with the same in Rust, on one core and on all.

usage: python3 bench/suite.py [RUNS] [CORES]"""
import os, pathlib, platform, re, subprocess, sys, tempfile

import conditions

here = pathlib.Path(__file__).resolve().parent
name = re.search(r'^name = "(.+)"', (here.parent / "Cargo.toml").read_text(), re.M)[1]
compiler = here.parent / "target/release" / name
runs = int(sys.argv[1]) if len(sys.argv) > 1 else 10
cores = sys.argv[2] if len(sys.argv) > 2 else "4"
env = {**os.environ, "MAX_CORES": cores, "RAYON_NUM_THREADS": cores}
conditions.show({"Koob": f"1 and {cores}", "Rust": f"1 and {cores}"}, compiler)
# What an executable of the language needs at least, so both may use the same instructions.
cpu = ["-Ctarget-cpu=x86-64-v2"] if platform.machine() in ("x86_64", "AMD64") else []


def rust(d, *flags):
    subprocess.run(["cargo", "build", "-q", "--release", "--manifest-path", here / "suite/Cargo.toml", "--target-dir", d],
                   check=True, env={**env, "RUSTFLAGS": " ".join([*cpu, *flags])})
    return f"{d}/release/suite"


with tempfile.TemporaryDirectory() as d:
    subprocess.run([compiler, "build", here / "suite/lang", "-o", f"{d}/built"], check=True)
    plain, checked = rust(f"{d}/plain"), rust(f"{d}/checked", "-Coverflow-checks=on")
    # Koob shares loops by itself. So it also runs on one core, and only that is compared with Rust on one.
    ways = {"built": [f"{d}/built"], "live": [compiler, "run", here / "suite/lang"], "Rust": [plain], "checked": [checked],
            "built, all": [f"{d}/built"], "Rust, all": [plain, "cores"]}
    times, results = {w: {} for w in ways}, {}
    # In turns, so that whatever else the computer does slows all of them down.
    for _ in range(runs):
        for way, cmd in ways.items():
            lines = subprocess.run(cmd, check=True, capture_output=True, text=True,
                                   env=env if "all" in way else {**env, "MAX_CORES": "1", "RAYON_NUM_THREADS": "1"}).stdout.split("\n")
            assert len(lines) == 2 * 19 + 1 and lines[-1] == "", (way, lines)
            seen = set()
            for what, ms in zip(lines[::2], lines[1::2]):
                program, result = what.split()
                # Float text differs a little between the two languages, so this compares numbers.
                assert program not in seen, (way, what)
                seen.add(program)
                value = int(result) if result.lstrip("-").isdigit() else float(result)
                assert value == results.setdefault(program, value), (way, what)
                times[way].setdefault(program, []).append(int(ms))
            assert seen == results.keys(), (way, seen, results.keys())

# The clock counts whole milliseconds. Over a few runs the rounding evens out, which the single fastest run wouldn't do.
fast = lambda all: sum(sorted(all)[:(len(all) + 1) // 2]) / ((len(all) + 1) // 2)
word = lambda r: "too short" if r is None else "won" if r < 0.95 else "lost" if r > 1.05 else "even"
print(f"{runs} runs, {cores} cores, milliseconds. The last two columns are the built program against Rust, each on one core and each on all.")
print(f"{'':10}" + "".join(f"{w:>11}" for w in ways) + f"{'one core':>14}{'all cores':>14}")
for p in results:
    ms = {w: fast(times[w][p]) for w in ways}
    # Whole milliseconds say nothing about the ratio of times below 5.
    against = [ours / theirs if min(ours, theirs) >= 5 else None for ours, theirs in ((ms["built"], ms["Rust"]), (ms["built, all"], ms["Rust, all"]))]
    print(f"{p:10}" + "".join(f"{ms[w]:11.1f}" for w in ways) + "".join(f"{word(r):>14}" if r is None else f"{r:9.2f} {word(r)}" for r in against))
