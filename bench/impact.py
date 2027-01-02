"""Linux. Time a rule edit through the first differing tick and final-state verdict.
Usage: python3 bench/impact.py COMPILER ROUNDS [SECONDS]
Rust reloads a tiny cdylib into a running host. No detection delay on that side.
"""
import ctypes
import os
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile
import time

import conditions

compiler, rounds = sys.argv[1], int(sys.argv[2])
conditions.show({"Koob": conditions.all_threads()}, compiler)
seconds = int(sys.argv[3]) if len(sys.argv) > 3 else 2
ticks = seconds * 60
assert 2 <= seconds <= 1092 and rounds > 0 and sys.platform == "linux"
game = """function start(): int { return 0 }
function step(w: int, input: int): int {
  if (input == 0) return 0
  return w SIGN input
}
"""
# Each match is headless. Rust gets predecoded input, giving it the cheaper path.
rust = """
#[no_mangle]
pub extern "C" fn play(mode: i32, rate: i64, ticks: usize, out: &mut [i64; TICKS]) {
    let mut w: i64 = 0;
    for t in 0..ticks {
        let input = match mode { 0 => 0, 1 => (30..60).contains(&t) as i64, _ => 1 };
        w = if input == 0 { 0 } else { w SIGN input * rate };
        out[t] = w;
    }
}
""".replace("TICKS", str(ticks))
cases = ["input 0", "input 0\n0.5 input 1\n1 input 0", "input 1"]
expected = [(1, 31, True), (2, 1, False)]
clock = time.perf_counter_ns
tools = ["impact", "rust library", "rust data"]
times = {k: [] for k in tools}
guard = os.environ.get("BENCH_PAUSE_FILE")


def pause_check():
    if guard and Path(guard).exists():
        sys.exit("paused")


def patch(n, sign):
    src = root / "game.rs"
    dst = root / f"lib{n}.so"
    src.write_text(rust.replace("SIGN", sign))
    pause_check()
    subprocess.run(["rustc", "--crate-type=cdylib", "-Ccodegen-units=1", "-Cpanic=abort",
                    "-Cincremental=" + str(root / "inc"), src, "-o", dst], check=True)
    lib = ctypes.CDLL(str(dst))
    lib.play.argtypes = [ctypes.c_int, ctypes.c_int64, ctypes.c_size_t, ctypes.POINTER(ctypes.c_int64)]
    lib.play.restype = None
    return lib


def play(lib, rate):
    results = []
    for i in range(3):
        values = (ctypes.c_int64 * ticks)()
        lib.play(i, rate, ticks, values)
        results.append(values)
    return results


def read_report(n):
    found = []
    for line in watcher.stdout:
        if "first difference at tick" in line:
            i = int(Path(line.split(".play:")[0]).name)
            tick = int(line.split("tick ")[1].split(",")[0])
            found.append((i, tick, "same final state" in line))
        elif "replays changed" in line or "baseline:" in line:
            status = f"{2 * (n % 2)} of 3 replays changed, 0 not compared" if n else "baseline: 3 replays"
            assert status in line, line
            return found
        elif line.startswith("  ") or ": changed 2 replays, " in line:
            # The first value that differs, and which edit it was.
            assert found, line
        elif "edited function" not in line:
            raise AssertionError(line)
    raise AssertionError("watcher stopped")


with tempfile.TemporaryDirectory() as folder:
    root = Path(folder)
    project = root / "project"
    replays = project / "replays"
    replays.mkdir(parents=True)
    for i, commands in enumerate(cases):
        (replays / f"{i}.play").write_text(f"{commands}\n{seconds}\n")
    source = project / ("game." + Path(compiler).stem)
    source.write_text(game.replace("SIGN", "+"))
    data = root / "rate"
    initial = patch(0, "+")
    before = play(initial, 1)
    pause_check()
    with subprocess.Popen([compiler, "impact", project], stdout=subprocess.PIPE, text=True) as watcher:
        try:
            assert read_report(0) == []
            for n in range(1, rounds + 1):
                sign = "-" if n % 2 else "+"
                for tool in (tools if n % 2 else reversed(tools)):
                    pause_check()
                    t = clock()
                    if tool == "impact":
                        source.write_text(game.replace("SIGN", sign))
                        got = read_report(n)
                    else:
                        if tool == "rust library":
                            after = play(patch(n, sign), 1)
                        else:
                            data.write_text(sign + "1")
                            after = play(initial, int(data.read_text()))
                        got = []
                        for i, (a, b) in enumerate(zip(before, after)):
                            first = next((t for t in range(ticks) if a[t] != b[t]), None)
                            if first is not None:
                                got.append((i, first + 1, a[-1] == b[-1]))
                    ms = (clock() - t) / 1e6
                    assert got == (expected if n % 2 else []), (tool, n, got)
                    times[tool].append(round(ms, 3))
        finally:
            watcher.kill()
            watcher.wait(timeout=5)
for name, results in times.items():
    print(name, ticks, "ticks per replay, ms", results, "median", statistics.median(results))
