"""Compare the same simulation in both languages. Run after cargo build --release.
Linux x86-64 counts retired user instructions. --time measures wall milliseconds instead.
"""
import argparse, ctypes, json, os, pathlib, platform, re, signal, statistics, struct, subprocess, sys, tempfile, time

import conditions

here = pathlib.Path(__file__).resolve().parent
name = re.search(r'^name = "(.+)"', (here.parent / "Cargo.toml").read_text(), re.M)[1]
compiler = here.parent / "target/release" / name
source = here / "memory"
cases = {"slice": 2048, "assign": 2048, "visible": 256, "direct": 256, "dense": 2_000_000, "sparse": 2_000_000,
         "wide": 2_000_000, "compact": 2_000_000}
parser = argparse.ArgumentParser(description=__doc__)
mode = parser.add_mutually_exclusive_group()
mode.add_argument("--straight", action="store_true", help="measure complete live runs of straight-line pushes")
mode.add_argument("--events", action="store_true", help="count runtime calls in a separate clang coverage build")
parser.add_argument("--setup", action="store_true", help="also show the zero-tick process, including live compilation")
parser.add_argument("--time", action="store_true")
parser.add_argument("--rust-arrays", action="store_true", help="use binary_search on sorted Rust keys in the map cases")
parser.add_argument("--runs", type=int, default=3)
parser.add_argument("--size", type=int, default=8192)
parser.add_argument("--scale", type=int, default=1)
parser.add_argument("--case", action="append", choices=cases)


def instructions(cmd):
    # Stop before exec so the counter starts at the new program, excluding the harness.
    if platform.system() != "Linux" or platform.machine() != "x86_64":
        raise SystemExit("Counting requires Linux x86-64")
    with tempfile.TemporaryFile() as output:
        child = os.fork()
        if not child:
            os.dup2(output.fileno(), 1)
            signal.raise_signal(signal.SIGSTOP)
            os.execv(cmd[0], cmd)
        _, status = os.waitpid(child, os.WUNTRACED)
        assert os.WIFSTOPPED(status)
        # perf_event_attr v0, hardware instructions, disabled until exec, inherit,
        # exclude kernel and hypervisor. Also read time enabled and scheduled.
        flags = 1 | 2 | 32 | 64 | (1 << 12)
        attr = struct.pack("IIQQQQQ", 0, 64, 1, 0, 0, 3, flags).ljust(64, b"\0")
        fd = ctypes.CDLL(None, use_errno=True).syscall(298, attr, child, -1, -1, 0)
        if fd < 0:
            error = ctypes.get_errno()
            os.kill(child, signal.SIGKILL)
            os.waitpid(child, 0)
            raise OSError(error, os.strerror(error))
        with os.fdopen(fd, "rb", buffering=0) as counter:
            os.kill(child, signal.SIGCONT)
            _, status = os.waitpid(child, 0)
            assert status == 0, (cmd, status)
            count, enabled, running = struct.unpack("QQQ", counter.read(24))
            assert running and running == enabled, (count, enabled, running)
        output.seek(0)
        return count, output.read()


def milliseconds(cmd):
    start = time.perf_counter_ns()
    output = subprocess.check_output(cmd)
    return (time.perf_counter_ns() - start) / 1e6, output


def straight(folder, runs, measure):
    for n in (1, 128, 512):
        path = pathlib.Path(folder) / f"straight.{name}"
        pushes = "".join(f"xs.push({i})\n" for i in range(n))
        path.write_text("function main() uses Console { let xs: int[] = []\n" + pushes + "console.log(xs.length) }")
        samples = []
        for _ in range(runs):
            cost, output = measure([compiler, "run", path])
            assert int(output) == n, output
            samples.append(cost)
        print(n, "pushes", statistics.median(samples), measure.__name__)


def events(args, built, rust):
    # Source coverage counts calls even when clang inlines them. This executable
    # is never used for instruction counts or timings.
    wrapper = built.parent / "coverage"
    wrapper.write_text('#!/bin/sh\nexec "$REAL_CLANG" -fprofile-instr-generate -fcoverage-mapping "$@"\n')
    wrapper.chmod(0o755)
    env = {**os.environ, "REAL_CLANG": os.getenv("CLANG", "clang"), "CLANG": str(wrapper)}
    env.pop("PIECE", None)
    subprocess.run([compiler, "build", source, "-o", built], env=env, check=True)
    raw, profile = built.with_suffix(".profraw"), built.with_suffix(".profdata")
    names = ["rt_alloc", "list_copy", "rt_slice_list", "keep", "let_go", "keep_one_of_many", "let_go_one_of_many", "rt_push", "rt_find_int"]
    print("case,items,ticks,result," + ",".join(names))
    for case in args.case or cases:
        ticks = cases[case] * args.scale
        pair = []
        for n in (0, ticks):
            params = [case, str(args.size), str(n)]
            output = subprocess.check_output([built, *params], env={**env, "LLVM_PROFILE_FILE": str(raw)})
            assert output == subprocess.check_output([rust, *params]), (case, n, output)
            subprocess.run(["llvm-profdata", "merge", "-sparse", raw, "-o", profile], check=True)
            data = subprocess.check_output(["llvm-cov", "export", built, "-instr-profile", profile])
            counts = {f["name"].split(":")[-1]: f["count"] for f in json.loads(data)["data"][0]["functions"]}
            assert counts.get("rt_alloc", 0) > 0, "missing runtime coverage"
            pair.append([counts.get(k, 0) for k in names])
        print(case, args.size, ticks, int(output), *(b - a for a, b in zip(*pair)), sep=",")


def main():
    args = parser.parse_args()
    conditions.show({"Koob": 1, "Rust": 1}, out=sys.stderr)
    if args.events and (args.time or args.setup or args.rust_arrays):
        parser.error("--events counts calls in a separate build. Use --size, --case or --scale with it.")
    if min(args.runs, args.size, args.scale) <= 0:
        parser.error("--runs, --size and --scale must all be positive")
    os.environ["MAX_CORES"] = "1"
    measure = milliseconds if args.time else instructions
    with tempfile.TemporaryDirectory() as folder:
        if args.straight:
            return straight(folder, args.runs, measure)
        built, rust = pathlib.Path(folder) / "built", pathlib.Path(folder) / "rust"
        cpu = ["-Ctarget-cpu=x86-64-v2"] if platform.machine() == "x86_64" else []
        subprocess.run(["rustc", "--edition=2021", "-O", *cpu, source / "main.rs", "-o", rust], check=True)
        if args.events:
            return events(args, built, rust)
        subprocess.run([compiler, "build", source, "-o", built], check=True)
        rust_name = "Rust arrays" if args.rust_arrays else "Rust"
        ways = {rust_name: [rust], "built": [built], "live": [compiler, "run", source]}
        print("case,items,ticks,result,unit," + ",".join(ways))
        for case in args.case or cases:
            ticks = cases[case] * args.scale
            results = {}
            setup = {way: [] for way in ways}
            samples = {way: [] for way in ways}
            for _ in range(args.runs):
                for way, cmd in ways.items():
                    pair = []
                    for n in (0, ticks):
                        flags = ["sorted"] if args.rust_arrays and way == rust_name and case in ("dense", "sparse") else []
                        value, output = measure([*cmd, case, str(args.size), str(n), *flags])
                        assert output == results.setdefault(n, output), (case, n, way, output, results[n])
                        pair.append(value)
                    setup[way].append(pair[0])
                    samples[way].append(pair[1] - pair[0])
            for n, data in ([(0, setup)] if args.setup else []) + [(ticks, samples)]:
                print(case, args.size, n, int(results[n]), "ms" if args.time else "instructions",
                      *(round(statistics.median(s), 3) for s in data.values()), sep=",", flush=True)


if __name__ == "__main__":
    main()
