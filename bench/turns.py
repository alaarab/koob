"""Execution control for answer.py. Replay edit 15 with varying inputs, without Cargo startup."""
import argparse
import os
from pathlib import Path
import statistics
import sys
import subprocess
import tempfile
import time

from answer import instructions
from edits import files

import conditions

INPUTS = "i % {rounds}, i % 2, x, i % 16, i % {streak}, i % {rounds}, x, i % {ticks}"
RUST = f"""pub mod rules;
mod play;

fn main() {{
    let n: i64 = std::io::read_to_string(std::io::stdin()).unwrap().trim().parse().unwrap();
    let mut total = 0;
    for i in 0..n {{
        let x = total % {{width}};
        total += play::score({INPUTS});
    }}
    println!("{{total}}");
}}
"""
KOOB = f"""function main() uses Console {{
    const n = parseInt(readInput())
    let total = 0
    let i = 0
    while (i < n) {{
        const x = total % {{width}}
        total += score({INPUTS})
        i++
    }}
    console.log(total)
}}
"""


def compare(root, args):
    def ready():
        if args.pause and args.pause.exists():
            raise SystemExit("paused")

    src = root / "src"
    src.mkdir()
    for rust in (True, False):
        for path, text in files(15, rust).items():
            if not path.startswith("turn."):
                (src / path).write_text(text)
    rounds, streak, ticks, width = (4, 8, 128, 64) if args.powers else (3, 5, 70, 61)

    def source(text):
        return text.replace("{width}", str(width)).replace(INPUTS, INPUTS.format(rounds=rounds, streak=streak, ticks=ticks))

    (src / "main.koob").write_text(source(KOOB))
    (src / "main.rs").write_text(source(RUST))
    (root / "Cargo.toml").write_text('[package]\nname="turns"\nversion="0.1.0"\nedition="2021"\n[workspace]\n')
    compiler = args.compiler.resolve()
    ready()
    subprocess.run([compiler, "build", src, "-o", root / "built"], check=True,
                   env={**os.environ, "XDG_CACHE_HOME": str(root / "cache")})
    commands = {"built": [root / "built"], "live": [compiler, "run", src]}
    for label, flags in [("rust", ""), ("checked", " -Coverflow-checks=on")]:
        ready()
        target = root / label
        subprocess.run(["cargo", "build", "--quiet", "--release", "--offline", "-j4", "--target-dir", target],
                       cwd=root, check=True, env={**os.environ, "RUSTC_WRAPPER": "", "RUSTC_WORKSPACE_WRAPPER": "",
                                                 "RUSTFLAGS": "-Ctarget-cpu=x86-64-v2" + flags})
        commands[label] = [target / "release/turns"]
    read = instructions() if args.count else time.perf_counter_ns
    # Independent score calculation. The opening hit always reaches the cap.
    total = 0
    for i in range(args.turns):
        x = total % width
        total += (18 + 2 * (x <= 30) + 3 * (i % 16 >= 8) + 6 * (i % streak == 3)
                  - (i % rounds == 0) + x + 4 * (i % ticks <= 60))
    results = {0: 0, args.turns: total}
    samples = {label: {n: [] for n in results} for label in commands}
    for r in range(6):
        for label in list(commands)[::1 if r % 2 == 0 else -1]:
            for n in samples[label]:
                ready()
                start = read()
                out = int(subprocess.check_output(commands[label], input=str(n), text=True, timeout=15))
                elapsed = read() - start
                if results[n] != out:
                    raise ValueError((n, results[n], label, out))
                if r:
                    samples[label][n].append(elapsed)
    print("totals", results)
    for label, pair in samples.items():
        empty, full = [statistics.median(values) for values in pair.values()]
        scale = 1 if args.count else 1e6
        print(label, "instructions" if args.count else "ms", empty / scale, full / scale, (full - empty) / scale)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("compiler", type=Path)
    parser.add_argument("--turns", type=int, default=20_000_000)
    parser.add_argument("--powers", action="store_true", help="round up input periods to powers of two")
    parser.add_argument("--count", action="store_true")
    parser.add_argument("--pause", type=Path)
    args = parser.parse_args()
    conditions.show({"Koob": conditions.all_threads()}, args.compiler)
    with tempfile.TemporaryDirectory() as tmp:
        compare(Path(tmp), args)
