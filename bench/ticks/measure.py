"""Linux. See docs/research/parallel-ticks.md for the build and measurement commands."""
import ctypes
import os
import pathlib
import platform
import statistics
import struct
import subprocess
import sys
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1]))
import conditions

here = pathlib.Path(__file__).resolve().parent
target = pathlib.Path(sys.argv[1]).resolve()
conditions.show({"Koob": "as in each row", "Rust": "as in each row"})
compiler = target / "release" / next(here.glob("main.*")).suffix[1:]
ways = {
    "live": [compiler, "run", here / f"main.{compiler.name}"],
    "built": [target / "ticks"],
    "rayon": [target / "rs/release/ticks", "rayon"],
    "serial": [target / "rs/release/ticks", "serial"],
}
# Items, timed steps. Always compare the same steps at every worker count.
cases = {"units": (262144, 160), "matches": (32768, 32), "scale": (1048576, 256)}
samples = int(os.environ.get("SAMPLES", 3))
libc = ctypes.CDLL(None, use_errno=True)


def counter(pid):
    # PERF_COUNT_HW_INSTRUCTIONS, user space only, disabled until exec.
    # Inherit across thread creation. Also request time enabled and running
    # so a multiplexed count can't silently stand in for a measurement.
    flags = 1 | 2 | (1 << 5) | (1 << 6) | (1 << 12)
    attr = struct.pack("IIQQQQQIIQ", 0, 64, 1, 0, 0, 3, flags, 0, 0, 0)
    nr = {"x86_64": 298, "aarch64": 241}[platform.machine()]
    fd = libc.syscall(nr, attr, pid, -1, -1, 8)
    if fd < 0:
        raise OSError(ctypes.get_errno(), "perf_event_open")
    return fd


def cpus():
    # Use one logical processor per physical core before its siblings.
    order, used = [], {}
    for cpu in sorted(os.sched_getaffinity(0)):
        path = pathlib.Path(f"/sys/devices/system/cpu/cpu{cpu}/topology/thread_siblings_list")
        core = path.read_text()
        order.append((used.get(core, 0), cpu))
        used[core] = used.get(core, 0) + 1
    return [cpu for _, cpu in sorted(order)]


processors = cpus()
checks = {}


def invoke(cmd, threads):
    if "QUIET_FILE" in os.environ and pathlib.Path(os.environ["QUIET_FILE"]).exists():
        sys.exit("quiet")
    assert threads <= len(processors)
    env = dict(os.environ, MAX_CORES=str(threads), RAYON_NUM_THREADS=str(threads))
    for k in ("SHARE_ALL", "SKIP_OPTIMIZER", "SHOW_CODE"):
        env.pop(k, None)
    # Block on a pipe until the counter and the affinity mask are in place.
    with subprocess.Popen(["/bin/sh", "-c", 'read go && exec "$@"', "sh", *cmd],
                          env=env, text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as p:
        os.sched_setaffinity(p.pid, processors[:threads])
        with os.fdopen(counter(p.pid), "rb", buffering=0) as fd:
            try:
                start = time.monotonic_ns()
                out, _ = p.communicate("go\n", timeout=30)
                elapsed = (time.monotonic_ns() - start) / 1e6
            except subprocess.TimeoutExpired:
                p.kill()
                raise
            count, enabled, running = struct.unpack("QQQ", fd.read(24))
    assert p.returncode == 0 and count and enabled == running, (cmd, p.returncode, count, enabled, running)
    return count, elapsed, out


def run(way, case, steps, threads):
    cmd = [*ways[way], case, str(cases[case][0]), str(steps)]
    count, _, out = invoke(cmd, threads)
    result, ms = map(int, out.split())
    assert result == checks.setdefault((case, steps), result), (cmd, result, checks)
    return count, ms


def feedback():
    # A small edit through to a visible result, including compiler startup.
    # Rebuild only the Rust application, with Rayon already compiled.
    builds = {
        "live": [],
        "built": [compiler, "build", ways["live"][-1], "-o", target / "ticks"],
        "rayon": ["cargo", "build", "--release", "--locked", "--offline", "-j4",
                  "--manifest-path", here / "Cargo.toml", "--target-dir", target / "rs"],
    }
    rows = {way: [] for way in builds}
    for _ in range(samples):
        for way, build in builds.items():
            if way == "rayon":
                (here / "ticks.rs").touch()
            count, elapsed, _ = invoke(build, 4) if build else (0, 0, "")
            more, wait, out = invoke([*ways[way], "scale", "8193", "1"], 4)
            result = int(out.split()[0])
            assert result == checks.setdefault("feedback", result), (way, result, checks)
            rows[way].append((count + more, elapsed + wait))
    print("way hash instructions ms min max")
    for way, row in rows.items():
        counts, times = zip(*row)
        print(way, checks["feedback"], statistics.median(counts),
              statistics.median(times), min(times), max(times))


def verify():
    # Check individual slots as well as the aggregate hashes from the
    # timing runs. Odd lengths leave a tail. No timing comparisons here.
    threads = list(map(int, sys.argv[3:])) or range(1, min(32, len(processors)) + 1)
    for case, n in [("units", 16385), ("matches", 16385), ("scale", 65539)]:
        if os.environ.get("CASE", case) != case:
            continue
        args = [case, str(n), "7", "fields"]
        _, _, want = invoke([*ways["serial"], *args], 1)
        assert want.count("\n") == n, case
        for t in threads:
            for way in ("live", "built", "rayon"):
                _, _, got = invoke([*ways[way], *args], t)
                if got != want:
                    row = next((i for i, (x, y) in enumerate(zip(want.splitlines(), got.splitlines())) if x != y), n)
                    sys.exit(f"{case} {way} {t} workers differed at row {row} or in output length")
        print(case, n, "rows matched serial Rust at", *threads, flush=True)


if sys.argv[2:3] == ["verify"]:
    verify()
    sys.exit()

if sys.argv[2:] == ["feedback"]:
    feedback()
    sys.exit()

print("case threads way hash instructions/step ms/step min max", flush=True)
for threads in map(int, sys.argv[2:] or [1, 4, 8, 16, 32]):
    for case, (_, steps) in cases.items():
        if os.environ.get("CASE", case) != case:
            continue
        names = [w for w in ways if threads == 1 or w != "serial"]
        rows = {w: [] for w in names}
        for i in range(samples):
            start = i % len(names)
            for way in names[start:] + names[:start]:
                short, _ = run(way, case, steps // 2, threads)
                full, ms = run(way, case, steps, threads)
                rows[way].append(((full - short) / (steps // 2), ms / steps))
        for way, row in rows.items():
            counts, times = zip(*row)
            print(case, threads, way, checks[case, steps], round(statistics.median(counts)),
                  statistics.median(times), min(times), max(times), flush=True)
