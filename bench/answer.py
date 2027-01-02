"""Measure one warm sequence. See docs/research/edit-to-answer.md for the comparison."""
import argparse
import ctypes
import json
import os
import platform
import sys
import re
import shutil
import signal
import struct
import subprocess
import tempfile
import time
from pathlib import Path

from edits import EDITS, files, generate

import conditions


def instructions():
    """Linux perf_event_open. Count the harness and its descendants, including live threads."""
    if platform.system() != "Linux" or platform.machine() != "x86_64":
        raise RuntimeError("instruction counting requires x86-64 Linux")
    libc = ctypes.CDLL(None, use_errno=True)
    # PERF_COUNT_HW_INSTRUCTIONS, include enabled/running times, inherit, user mode only.
    attr = struct.pack("IIQQQQQ16x", 0, 64, 1, 0, 0, 3, 2 | 32 | 64)
    fd = libc.syscall(298, attr, 0, -1, -1, 0)
    if fd < 0:
        raise OSError(ctypes.get_errno(), "perf_event_open")
    os.set_inheritable(fd, False)

    def read():
        value, enabled, running = struct.unpack("QQQ", os.read(fd, 24))
        if enabled != running or not running:
            raise RuntimeError(f"counter was multiplexed ({running}/{enabled})")
        return value
    return read


def expect(n, lane, output, code):
    rust = lane in ("check", "dev", "release")
    errors = {
        16: ("rules.rs:4:", "E0308", "bool", "i64"),
        17: ("play.rs:3:", "E0063", "mana", "frozen"),
        18: ("play.rs:4:", "E0061", "argument"),
        19: ("play.rs:", "index out of bounds", "index is 3"),
        20: ("turn.rs:4:", "left: 41", "right: 42"),
    } if rust else {
        16: ("rules.koob:4:", "boolean", "int"),
        17: ("play.koob:2:", "mana"),
        18: ("play.koob:3:", "strike", "1 argument", "0"),
        19: ("FAIL turn", "play.koob:", "no item 3", "of 2"),
        20: ("FAIL turn", "turn.koob:3:", "left side is 41", "right is 42"),
    }
    if lane == "check" and n >= 19:
        # Checking alone can't detect the crash or the wrong score.
        errors = {}
    success = () if lane == "check" else ("test result: ok. 1 passed",) if rust else ("0 failed, 1 passed, 0 cached.",)
    needed = errors.get(n, success)
    status = (101 if rust else 1) if n in errors else 0
    if (code is not None and code != status) or not all(s in output for s in needed):
        raise ValueError(f"{lane} edit {n}, wanted {status} and {needed}, got {code}\n{output[-1500:]}")


def watch_result(process):
    def expired(*_):
        raise TimeoutError("no verdict from watch")
    signal.signal(signal.SIGALRM, expired)
    signal.alarm(30)
    try:
        lines = []
        for line in process.stdout:
            lines.append(line)
            if " cached. " in line or re.fullmatch(r"\d+ errors?\n", line):
                return "".join(lines)
        raise RuntimeError("watch stopped: " + "".join(lines))
    finally:
        signal.alarm(0)


def run(args, root):
    lane = args.lane
    rust = lane in ("check", "dev", "release")
    src = generate(root, args.size, rust)
    if rust:
        linker = shutil.which("ld.lld")
        if not linker:
            raise RuntimeError("need ld.lld")
        os.environ.update(CARGO_TARGET_DIR=str(root / "target"), CARGO_INCREMENTAL="1",
                          RUSTC_WRAPPER="", RUSTC_WORKSPACE_WRAPPER="", CARGO_BUILD_JOBS="4",
                          RUSTFLAGS=f"-Cdebuginfo=0 -Clinker=clang -Clink-arg=-fuse-ld={linker} -Clink-arg=-Wl,--threads=4")
        cmd = ["cargo", "check", "--tests"] if lane == "check" else ["cargo", "test", "--lib"]
        cmd += ["--offline", "--quiet"]
        if lane == "release":
            cmd.append("--release")
    else:
        cmd = [str(args.compiler.resolve()), lane, "."]
    read = instructions() if args.count else time.perf_counter_ns
    opts = dict(cwd=root, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    watcher = None
    old = files(0, rust)
    try:
        for n, (label, _) in enumerate(EDITS):
            if args.pause and args.pause.exists():
                raise SystemExit("paused")
            new = files(n, rust)
            changes = [(src / k, v) for k, v in new.items() if old[k] != v]
            start = read()
            for path, text in changes:
                tmp = path.with_suffix(".tmp")
                tmp.write_text(text)
                tmp.replace(path)
            if lane == "watch":
                if watcher is None:
                    watcher = subprocess.Popen(cmd, **opts)
                out, status = watch_result(watcher), None
            else:
                result = subprocess.run(cmd, timeout=45, **opts)
                out, status = result.stdout, result.returncode
            expect(n, lane, out, status)
            delta = read() - start
            if n:
                metric = {"instructions": delta} if args.count else {"ms": round(delta / 1e6, 3)}
                print(json.dumps(dict(size=args.size, lane=lane, edit=label, **metric)), flush=True)
            old = new
    finally:
        if watcher:
            watcher.terminate()
            watcher.wait(timeout=5)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("compiler", type=Path)
    parser.add_argument("size", type=int, choices=[1000, 20000, 200000])
    parser.add_argument("lane", choices=["watch", "test", "check", "dev", "release"])
    parser.add_argument("--count", action="store_true", help="count instructions instead of timing")
    parser.add_argument("--pause", type=Path, help="stop before an edit if this file exists")
    args = parser.parse_args()
    conditions.show({"Koob": conditions.all_threads()}, args.compiler, out=sys.stderr)
    with tempfile.TemporaryDirectory() as folder:
        run(args, Path(folder))
