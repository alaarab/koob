"""Count a warm batch of game operations in built and live Koob and release Rust."""
import argparse
import ctypes
import json
import os
from pathlib import Path
import platform
import select
from statistics import median
import subprocess
import sys
import tempfile
import time
import tomllib

import conditions

root = Path(__file__).resolve().parents[1]
parts = root / "bench/parts"
language = tomllib.loads((root / "Cargo.toml").read_text())["package"]["name"]
target = Path(os.environ.get("CARGO_TARGET_DIR", root / "target")).resolve()
cpu = ["-Ctarget-cpu=x86-64-v2"] if platform.machine() == "x86_64" else []

# Read stdin to EOF before starting and a second pipe after finishing.
# Retain every answer so comparison and formatting happen outside the count.
koob = """
function main() uses Console, Files {
  const gate = args()[0]
  const warm = run(0)
  console.error("ready")
  readInput()
  let answers: int[] = []
  for (let i = 1; i <= SEEDS; i++) answers.push(run(i))
  console.error("done")
  readFile(gate)
  console.log(warm)
  for (const answer of answers) console.log(answer)
}
"""
rust = """
fn main() {
    let gate = std::env::args().nth(1).unwrap();
    let warm = run(0);
    eprintln!("ready");
    std::io::read_to_string(std::io::stdin()).unwrap();
    let mut answers = Vec::new();
    for i in 1..=SEEDS { answers.push(run(i)); }
    eprintln!("done");
    std::fs::read_to_string(gate).unwrap();
    println!("{warm}");
    for answer in answers { println!("{answer}"); }
}
"""


def build(folder, name, compiler, seeds):
    src = folder / f"main.{language}"
    module = os.path.relpath(parts / name, folder)
    src.write_text(f'import {{ {name} as run }} from "{module}"\n' + koob.replace("SEEDS", str(seeds)))
    rs = folder / "main.rs"
    path = json.dumps(str(parts / f"{name}.rs"))
    rs.write_text(f'#[path = {path}] pub mod part;\nuse part::{name} as run;\n' + rust.replace("SEEDS", str(seeds)))
    native, built = folder / "rust", folder / "built"
    subprocess.run(["rustc", "--edition=2021", "-O", "-Cpanic=abort", *cpu, rs, "-o", native], check=True)
    subprocess.run([compiler, "build", src, "-o", built], check=True)
    return {"Rust": [native], "built": [built], "live": [compiler, "run", src]}


def signal_from(child, word):
    if not select.select([child.stderr], [], [], 30)[0]:
        raise TimeoutError(f"{child.args} waiting for {word}")
    line = child.stderr.readline()
    if line != word + b"\n":
        raise RuntimeError(f"{child.args} expected {word}, got {line!r}")

    # A marker can reach the parent before the writer blocks. Wait for
    # the context switch so the process clock includes even short batches.
    deadline = time.monotonic() + 5
    status = Path(f"/proc/{child.pid}/stat")
    while status.read_text().rsplit(") ", 1)[1][0] != "S":
        if child.poll() is not None or time.monotonic() >= deadline:
            raise RuntimeError(f"{child.args} did not block after {word}")


def sample(cmd, meter):
    read, write = os.pipe()
    with os.fdopen(read, "rb") as gate, os.fdopen(write, "wb") as release:
        with subprocess.Popen([*cmd, f"/proc/self/fd/{gate.fileno()}"], pass_fds=(read,),
                              stdin=subprocess.PIPE, stderr=subprocess.PIPE, stdout=subprocess.PIPE,
                              env={**os.environ, "MAX_CORES": "1"}) as child:
            try:
                signal_from(child, b"ready")
                fd = meter.start_count(child.pid)
                if fd < 0:
                    raise OSError(ctypes.get_errno(), "cannot count user instructions with perf_event_open")
                with os.fdopen(fd, "rb", buffering=0) as counter:
                    start = meter.cpu_ns(child.pid)
                    child.stdin.close()
                    child.stdin = None
                    signal_from(child, b"done")
                    end = meter.cpu_ns(child.pid)
                    data = counter.read(8)
                count = int.from_bytes(data, sys.byteorder)
                if len(data) != 8 or not count:
                    raise RuntimeError(f"{cmd} instruction counter unavailable")
                if start < 0 or end <= start:
                    raise RuntimeError(f"{cmd} no CPU time recorded, try more seeds")
                release.close()
                out, err = child.communicate(timeout=30)
                if child.returncode or err:
                    raise RuntimeError(f"{cmd} exited with {child.returncode}: {err!r}")
                return list(map(int, out.splitlines())), count, end - start
            finally:
                if child.poll() is None:
                    child.kill()


def compare(name, commands, meter, args):
    samples = {way: [] for way in commands}
    expected = None
    ways = list(commands)
    for _ in range(args.trials):
        for way in ways:
            answers, count, elapsed = sample(commands[way], meter)
            if len(answers) != args.seeds + 1:
                raise ValueError(f"{name} {way} incomplete result")
            if expected is None:
                expected = answers
            for seed, (a, b) in enumerate(zip(expected, answers)):
                if a != b:
                    raise ValueError(f"{name} seed {seed} Rust {a}, {way} {b}")
            samples[way].append((count, elapsed))
        ways = ways[1:] + ways[:1]
    row = f"{name:10}"
    for column, unit in enumerate([1, 1000]):
        values = [median(t[column] for t in trials) / (args.seeds * unit) for trials in samples.values()]
        row += "".join(f"{v:11.0f}" if column == 0 else f"{v:11.2f}" for v in values)
    print(row, flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("names", nargs="*")
    parser.add_argument("--compiler", type=Path, default=target / "release" / language)
    parser.add_argument("--seeds", type=int, default=1024)
    parser.add_argument("--trials", type=int, default=3)
    args = parser.parse_args()
    conditions.show({"Koob": 1, "Rust": 1}, args.compiler)
    names = {p.stem for p in parts.glob(f"*.{language}")}
    if names != {p.stem for p in parts.glob("*.rs")} or set(args.names) - names:
        parser.error(f"need matching workloads from {sorted(names)}")
    if not 1 <= args.seeds <= 65535 or args.trials < 1:
        parser.error("use 1..65535 seeds and at least one trial")
    with tempfile.TemporaryDirectory() as directory:
        folder = Path(directory)
        so = folder / "meter.so"
        subprocess.run(["cc", "-shared", "-fPIC", parts / "meter.c", "-o", so], check=True)
        meter = ctypes.CDLL(str(so), use_errno=True)
        meter.cpu_ns.restype = ctypes.c_longlong
        print(f"Median per seed, {args.trials} batch(es) of {args.seeds} seeds")
        print("           Rust inst. built inst.  live inst.    Rust us   built us    live us")
        for name in args.names or sorted(names):
            compare(name, build(folder, name, args.compiler, args.seeds), meter, args)


if __name__ == "__main__":
    main()
