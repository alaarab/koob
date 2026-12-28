"""Compare single-thread game workloads with release Rust on Linux. See docs/research/rust-gap.md."""
import argparse
import ctypes
import os
from pathlib import Path
import platform
import select
import statistics
import struct
import subprocess
import time
import tomllib

root = Path(__file__).resolve().parents[1]
sources = root / "bench/gap"
language = tomllib.loads((root / "Cargo.toml").read_text())["package"]["name"]
target = Path(os.environ.get("CARGO_TARGET_DIR", root / "target")).resolve()
compiler = target / "release" / language
out = target / "rust-gap"
cpu = ["-Ctarget-cpu=x86-64-v2"] if platform.machine() == "x86_64" else []

# Each process warms up, waits for a start signal, reports completion and blocks
# again until the parent has read the counter. Print individual results outside
# that interval, so every seed can be checked without timing decimal formatting.
main = """
function main() uses Console, Files {
  const options = args()
  const n = parseInt(options[0])
  console.log(run(10000))
  console.error("ready")
  readFile(options[1])
  let answers: int[] = []
  for (let i = 1; i <= n; i++) answers.push(run(i))
  console.error("done")
  readInput()
  for (const answer of answers) console.log(answer)
}
"""
rust_main = """
fn main() {
    let mut args = std::env::args().skip(1);
    let n: i64 = args.next().unwrap().parse().unwrap();
    let start = args.next().unwrap();
    println!("{}", run(10000));
    eprintln!("ready");
    std::fs::read_to_string(start).unwrap();
    let answers: Vec<_> = (1..=n).map(run).collect();
    eprintln!("done");
    std::io::read_to_string(std::io::stdin()).unwrap();
    for answer in answers { println!("{answer}"); }
}
"""


def build(name, checked=False):
    folder = out / name
    folder.mkdir(exist_ok=True)
    src, rust, built = folder / f"main.{language}", folder / "rust", folder / "built"
    src.write_text((sources / f"{name}.{language}").read_text() + main)
    rs = folder / "main.rs"
    rs.write_text((sources / f"{name}.rs").read_text() + rust_main)
    checks = ["-Coverflow-checks=yes"] if checked else []
    subprocess.run(["rustc", "--edition=2021", "-O", "-Cpanic=abort", *cpu, *checks, rs, "-o", rust], check=True)
    subprocess.run([compiler, "build", src, "-o", built], check=True)
    subprocess.run(["strip", rust, built], check=True)
    return {"Rust": [rust], "built": [built], "live": [compiler, "run", src]}


def sample(cmd, n, counter, timed):
    start, signal = os.pipe()
    try:
        with subprocess.Popen([*cmd, str(n), f"/proc/self/fd/{start}"], pass_fds=(start,),
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                              env={**os.environ, "MAX_CORES": "1"}) as p:
            def expect(marker):
                if not select.select([p.stderr], [], [], 60)[0]:
                    raise TimeoutError(f"{cmd}: still waiting for {marker!r}")
                line = p.stderr.readline()
                if line != marker:
                    raise RuntimeError(f"{cmd}: expected {marker!r}, got {line!r}")

            try:
                expect(b"ready\n")
                fd = counter.instructions(p.pid)
                if fd == -1:
                    raise OSError(ctypes.get_errno(), "perf_event_open needs a user-mode hardware counter")
                with os.fdopen(fd, "rb", buffering=0) as event:
                    if timed:
                        clock = counter.cpu_clock(p.pid)
                        if clock == -1:
                            raise RuntimeError("process clock unavailable")
                        before = time.clock_gettime_ns(clock)
                    os.close(signal)
                    signal = None
                    expect(b"done\n")
                    elapsed = time.clock_gettime_ns(clock) - before if timed else None
                    data = event.read(8)
                    if len(data) != 8:
                        raise RuntimeError("hardware instruction counter unavailable")
                    count, = struct.unpack("Q", data)
                status = Path(f"/proc/{p.pid}/status").read_text().splitlines()
                peak = next(int(s.split()[1]) for s in status if s.startswith("VmHWM:"))
                stdout, stderr = p.communicate(timeout=30)
                if p.returncode or stderr:
                    raise RuntimeError(f"{cmd}: {p.returncode} {stderr!r}")
                answers = list(map(int, stdout.splitlines()))
                if len(answers) != n + 1 or not count:
                    raise RuntimeError(f"{cmd}: incomplete measurement")
                return answers, count / n, peak, elapsed
            finally:
                if p.poll() is None:
                    p.kill()
    finally:
        os.close(start)
        if signal is not None:
            os.close(signal)


def compare(name, args, counter):
    commands = build(name, args.checked_rust)
    answers = None
    samples = {k: [] for k in commands}
    paired = {"built": [], "live": []}
    noise = []
    for trial in range(args.trials):
        order = list(commands)
        if args.time:
            # Pair each Koob run with a fresh Rust process. Reverse the order
            # on alternate trials to balance which program goes first.
            order = ["Rust", "built", "Rust", "live"]
            if trial % 2:
                order.reverse()
        else:
            order = order[trial % 3:] + order[:trial % 3]
        for way in order:
            result, count, peak, elapsed = sample(commands[way], args.seeds, counter, args.time)
            if answers is None:
                answers = result
            for i, (a, b) in enumerate(zip(answers, result)):
                if a != b:
                    raise ValueError(f"{name} seed {i or 10000}: Rust {a}, {way} {b}")
            if name == "packing" and -1 in result:
                raise ValueError(f"packing: {way} failed to round-trip a state")
            samples[way].append((count, peak, elapsed))
        if args.time:
            first, second = samples["Rust"][-2:]
            noise.append(abs(second[2] / first[2] - 1))
            ways = [way for way in order if way != "Rust"]
            for way, rust in zip(ways, (first, second)):
                paired[way].append(samples[way][-1][2] / rust[2])

    def ratios(values):
        rust, built, live = values
        return f"{rust:10.2f} {built/rust:7.2f} {live/rust:7.2f}"

    counts = [statistics.median(x[0] for x in runs) / 1e6 for runs in samples.values()]
    rss = "".join(f"{max(x[1] for x in runs):7}" for runs in samples.values())
    sizes = "".join(f"{cmd[-1].stat().st_size:8}" for cmd in commands.values())
    row = f"{name:12} {ratios(counts)}  {rss}  {sizes}"
    if args.time:
        rust = [x[2] for x in samples["Rust"]]
        row += f"  {statistics.median(rust) / args.seeds / 1000:10.2f}"
        for times in paired.values():
            row += f" {statistics.median(times):7.2f}"
        row += f" {statistics.median(noise):7.1%}"
    print(row, flush=True)


def run():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("workloads", nargs="*", help="default: all pairs")
    parser.add_argument("--seeds", type=int, default=32)
    parser.add_argument("--trials", type=int, default=3)
    parser.add_argument("--time", action="store_true", help="also report process CPU time")
    parser.add_argument("--checked-rust", action="store_true", help="control run with Rust integer overflow checks enabled")
    args = parser.parse_args()
    if not 1 <= args.seeds < 10000 or args.trials < 1:
        parser.error("need 1..9999 seeds and at least one trial")
    names = {f.stem for f in sources.glob(f"*.{language}")}
    if names != {f.stem for f in sources.glob("*.rs")}:
        parser.error("missing one side of a workload pair")
    if set(args.workloads) - names:
        parser.error(f"choose from {sorted(names)}")
    out.mkdir(parents=True, exist_ok=True)
    subprocess.run(["cargo", "build", "--release", "--locked"], cwd=root, check=True)
    subprocess.run(["cc", "-shared", "-fPIC", sources / "counter.c", "-o", out / "counter.so"], check=True)
    counter = ctypes.CDLL(str(out / "counter.so"), use_errno=True)
    if args.checked_rust:
        print("Control run with Rust overflow checks enabled.")
    print(f"{args.trials} trials, {args.seeds} seeds. B = built, L = live. Live also needs {compiler.stat().st_size} bytes for the compiler.")
    print("workload        Rust MI     B/R     L/R    R KiB  B KiB  L KiB   R bytes B bytes L bytes"
          + ("   R CPU us     B/R     L/R   noise" if args.time else ""))
    for name in args.workloads or sorted(names):
        compare(name, args, counter)


if __name__ == "__main__":
    run()
