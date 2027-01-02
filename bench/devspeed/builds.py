"""Cold project and one edited build per profile. Toolchains are already installed."""
import argparse
import base64
import json
import platform
import sys
import time
import urllib.request
from pathlib import Path

from common import ROOT, KOOB, counter, finish, project, save
from see import server

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import conditions


def lines(path):
    # Both starters use // comments. Ignore blocks and quoted comment marks too.
    count = depth = 0
    for line in path.read_text().splitlines():
        i = 0
        code = False
        quoted = False
        for _ in range(len(line)):
            if i >= len(line):
                break
            if quoted and line[i] == "\\":
                i += 2
            elif not quoted and line.startswith("/*", i):
                depth += 1
                i += 2
            elif depth and line.startswith("*/", i):
                depth -= 1
                i += 2
            elif depth:
                i += 1
            elif not quoted and line.startswith("//", i):
                break
            else:
                if line[i] == '"':
                    quoted = not quoted
                code |= not line[i].isspace()
                i += 1
        count += code
    return count


def module(url, version, koob):
    path = f"/next?after={version}" if koob else f"/next/{version}"
    with urllib.request.urlopen(url + path, timeout=35) as response:
        data = response.read()
    if koob:
        result = json.loads(data)
        if not result or not result["ok"]:
            raise RuntimeError(result)
        data = base64.b64decode(result["game"]["wasm"])
    if not data.startswith(b"\0asm"):
        raise RuntimeError("no WebAssembly module received")
    return data


def run(language, profile, source, read):
    koob = language == "koob"
    with project(language, source) as (root, options):
        game = root / ("game.koob" if koob else "src/game.rs")
        original = game.read_text()
        # The first target starts one cell further right, however the game writes it.
        edits = [("x: 1, y: 1", "x: 2, y: 1"), ("(1, 1)", "(2, 1)")]
        old, new = next((e for e in edits if e[0] in original), (None, None))
        if old is None:
            raise RuntimeError(f"no first target at (1, 1) in {game}")
        if original.count(old) != 1:
            raise RuntimeError(f"{old} is in {game} more than once, so the first target isn't certain")
        changed = original.replace(old, new)
        target = root.parent / "target"
        cargo = ["cargo", "--offline", "--quiet"]

        def start():
            return read(), time.perf_counter_ns()

        def report(label, begin, size="-"):
            instructions, t = begin
            elapsed = (time.perf_counter_ns() - t) / 1e6
            delta = read() - instructions if instructions is not None else "n/a"
            print(language, profile, label, delta, f"{elapsed:.2f}", size, flush=True)

        if profile == "dev":
            begin = start()
            with server("koob" if koob else "reload", options) as url:
                first = module(url, 0, koob)
                report("first", begin, len(first))
                begin = start()
                save(game, changed)
                second = module(url, 1, koob)
                report("edit", begin, len(second))
                if first == second:
                    raise RuntimeError("module did not change")
            return

        if profile == "check":
            cmd = [KOOB, "check", "."] if koob else cargo + ["check"]
            output = None
        elif profile == "native":
            host = platform.machine() + "-unknown-linux-gnu"
            cmd = ([KOOB, "build", ".", "-o", "../frost"] if koob else
                   cargo + ["build", "--release", "--target", host])
            output = root.parent / "frost" if koob else target / host / "release/frost"
        else:
            cmd = [KOOB, "web", ".", "-o", "../site"] if koob else cargo + ["run", "--release"]
            output = root.parent / "site/index.html" if koob else target / "wasm32-unknown-unknown/release/frost.html"

        for label in ("first", "edit"):
            begin = start()
            if label == "edit":
                save(game, changed)
            finish(cmd, options, 90)
            report(label, begin, output.stat().st_size if output else "-")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--source", type=Path, default=ROOT)
    args = parser.parse_args()
    conditions.show({"Koob": conditions.all_threads(), "Rust": conditions.all_threads()})
    read = counter()
    for language, pattern in [("koob", "*.koob"), ("rust", "src/*.rs")]:
        files = list((args.source / language).glob(pattern))
        print(language, "game lines", sum(lines(p) for p in files if p.stem == "game"),
              "language lines", sum(map(lines, files)))
    print("language profile build instructions ms bytes")
    for profile in ("check", "dev", "web", "native"):
        for language in ("koob", "rust"):
            run(language, profile, args.source, read)
