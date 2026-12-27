"""Linux. See docs/research/parallel-ticks.md for the build and measurement commands."""
import ctypes
import os
import pathlib
import platform
import statistics
import struct
import subprocess
import sys

here = pathlib.Path(__file__).resolve().parent
target = pathlib.Path(sys.argv[1]).resolve()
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


def run(way, case, steps, threads):
    if "QUIET_FILE" in os.environ and pathlib.Path(os.environ["QUIET_FILE"]).exists():
        sys.exit("quiet")
    assert threads <= len(processors)
    env = dict(os.environ, MAX_CORES=str(threads), RAYON_NUM_THREADS=str(threads))
    for k in ("SHARE_ALL", "SKIP_OPTIMIZER", "SHOW_CODE"):
        env.pop(k, None)
    cmd = [*ways[way], case, str(cases[case][0]), str(steps)]
    # Block on a pipe until the counter and the affinity mask are in place.
    with subprocess.Popen(["/bin/sh", "-c", 'read go && exec "$@"', "sh", *cmd],
                          env=env, text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as p:
        os.sched_setaffinity(p.pid, processors[:threads])
        with os.fdopen(counter(p.pid), "rb", buffering=0) as fd:
            try:
                out, _ = p.communicate("go\n", timeout=30)
            except subprocess.TimeoutExpired:
                p.kill()
                raise
            count, enabled, running = struct.unpack("QQQ", fd.read(24))
    assert p.returncode == 0 and count and enabled == running, (cmd, p.returncode, count, enabled, running)
    result, ms = map(int, out.split())
    assert result == checks.setdefault((case, steps), result), (cmd, result, checks)
    return count, ms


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
