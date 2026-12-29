"""Time a save through observation of the new sample and target pixels."""
import argparse
import select
import statistics
import subprocess
import sys
import threading
import time
import json
from contextlib import contextmanager
from pathlib import Path

from common import BLUE, KOOB, ROOT, counter, ink, project, save, stop


def line(process):
    if not select.select([process.stdout], [], [], 30)[0]:
        raise TimeoutError(f"no answer from {process.args} in 30 seconds")
    answer = process.stdout.readline().strip()
    if not answer:
        raise RuntimeError(f"{process.args} stopped")
    return answer


@contextmanager
def server(mode, options, tab=None):
    if mode == "restart":
        yield None
        return
    cmd = [KOOB, "play", "."] if mode == "koob" else [sys.executable, "page.py"]
    process = subprocess.Popen(cmd, **options, stdout=subprocess.PIPE, text=True)
    try:
        address = line(process)
        if not address.startswith("playing on "):
            raise RuntimeError(address)
        # Read what it says about each save, or it waits as soon as the pipe is full.
        threading.Thread(target=lambda: [None for _ in process.stdout], daemon=True).start()
        yield address.split()[-1]
        if tab is not None:
            print(json.dumps({"url": "about:blank"}), file=tab.stdin, flush=True)
            line(tab)
    finally:
        stop(process)


def edit(original, kind, n):
    if kind == "number":
        return original.replace("0x4080ff", hex(BLUE + n))
    if kind == "body":
        return original.replace("i.base", f"i.base + {n}")
    ty = "int" if "function" in original else "u32"
    return (original.replace(f"base: {ty}", f"base: {ty}, extra: {ty}")
            .replace("base: BLUE", f"base: BLUE, extra: {n}")
            .replace("i.base", "i.base + i.extra"))


def run(mode, source, pictures, read):
    with project("koob" if mode == "koob" else "rust", source) as (root, options), server(mode, options, browser) as url:
        path = ink(root)
        original = path.read_text()

        def pixels(sample, *, load=False, **args):
            address = None
            if load:
                address = url
                if mode == "restart":
                    cmd = ["cargo", "run", "--offline", "--quiet"]
                    address = subprocess.check_output(cmd, **options, text=True, timeout=30).strip()
            request = dict(sample=sample, url=address, **args)
            print(json.dumps(request), file=browser.stdin, flush=True)
            return line(browser)

        if pictures:
            frames = [pixels(BLUE, load=True, column=1, hash=True)]
            for n in range(1, 11):
                frames.append(pixels(BLUE, click=True, column=(1+n) % 10, hash=True))
            if frames[-1] != frames[0] or len(set(frames)) != 10:
                raise RuntimeError("expected ten different frames then a wrap")
            print(mode, len(frames), "frames, initial", frames[0])
            return frames

        pixels(BLUE, load=True, column=1)
        pixels(BLUE, click=True, column=2)
        for kind in ("number", "body", "field"):
            times, counts, kept = [], [], []
            for n in range(1, 16):
                new = edit(original, kind, n)
                if sum(a != b for a, b in zip(original.splitlines(), new.splitlines())) != 1:
                    raise RuntimeError("expected one changed line")
                before = read()
                start = time.perf_counter_ns()
                save(path, new)
                state = pixels(BLUE + n, load=mode == "restart")
                times.append((time.perf_counter_ns() - start) / 1e6)
                if before is not None:
                    counts.append(read() - before)
                kept.append(state == "kept")
                # Always add the field to the original layout. Never time a removal.
                save(path, original)
                reset = pixels(BLUE, load=mode == "restart")
                if reset == "reset":
                    pixels(BLUE, click=True, column=2)
            print(mode, kind, "instructions", statistics.median(counts) if counts else "n/a",
                  "ms median/min/max", *(round(f(times), 2) for f in (statistics.median, min, max)),
                  "kept", sum(kept), "/ 15", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--pictures", action="store_true", help="compare the starter canvases only")
    parser.add_argument("--source", type=Path, default=ROOT, help="folder containing koob and rust")
    args = parser.parse_args()
    read = counter()
    browser = subprocess.Popen(["node", ROOT / "pixels.cjs"], stdin=subprocess.PIPE,
                               stdout=subprocess.PIPE, text=True)
    try:
        frames = [run(mode, args.source, args.pictures, read) for mode in ("koob", "reload", "restart")]
        if args.pictures and not frames[0] == frames[1] == frames[2]:
            raise RuntimeError("canvas pixels differ")
    finally:
        browser.stdin.close()
        try:
            browser.wait(timeout=10)
        except subprocess.TimeoutExpired:
            stop(browser)
            raise
