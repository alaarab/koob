"""Run each compiler on a private copy with empty project caches."""
import ctypes
import os
import platform
import shutil
import struct
import subprocess
import tempfile
import threading
from contextlib import contextmanager
from pathlib import Path

ROOT = Path(__file__).resolve().parent
KOOB = os.environ.get("KOOB", "koob")
BLUE = 0x4080ff


def counter():
    # As in bench/answer.py, include descendants and reject multiplexed counts.
    if platform.system() != "Linux" or platform.machine() != "x86_64":
        return lambda: None
    libc = ctypes.CDLL(None, use_errno=True)
    attr = struct.pack("IIQQQQQ16x", 0, 64, 1, 0, 0, 3, 2 | 32 | 64)
    fd = libc.syscall(298, attr, 0, -1, -1, 0)
    if fd < 0:
        print("instructions unavailable:", os.strerror(ctypes.get_errno()))
        return lambda: None
    os.set_inheritable(fd, False)

    def read():
        value, enabled, running = struct.unpack("QQQ", os.read(fd, 24))
        if enabled != running or not running:
            raise RuntimeError(f"counter multiplexed ({running}/{enabled})")
        return value
    return read


@contextmanager
def project(language, source=ROOT):
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        root = base / language
        shutil.copytree(source / language, root, ignore=shutil.ignore_patterns("target", ".git", ".*-cache"))
        env = dict(os.environ, CARGO_TARGET_DIR=str(base / "target"), RUSTC_WRAPPER="",
                   XDG_CACHE_HOME=str(base / "cache"), NO_OPEN="1", CARGO_BUILD_JOBS="6")
        yield root, dict(cwd=root, env=env)


def save(path, text):
    tmp = path.with_suffix(".tmp")
    tmp.write_text(text)
    tmp.replace(path)


def finish(cmd, options, seconds):
    """Runs a command to its end. With timeout= Python only looks every 50 ms whether it has ended."""
    process = subprocess.Popen(cmd, **options, stdout=subprocess.DEVNULL)
    limit = threading.Timer(seconds, process.kill)
    limit.start()
    try:
        code = process.wait()
    finally:
        limit.cancel()
    if code:
        raise subprocess.CalledProcessError(code, cmd)


def ink(root):
    return root / ("ink.koob" if root.name == "koob" else "src/ink.rs")


def stop(process):
    process.terminate()
    try:
        process.wait(timeout=5)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait(timeout=5)
        raise
