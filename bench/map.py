"""Find a function, its caller and a test two calls away.

python3 bench/map.py target/release/koob [--lines 20000] [--tools map rg ra]
Needs rg and rust-analyzer on PATH, or set RUST_ANALYZER.
"""
import argparse
import json
import os
import re
import sys
from pathlib import Path
import statistics
import subprocess
import tempfile
import time

import conditions


def generate(root, lines, ext):
    # Each full group takes ten lines. Rust uses a few of the separating
    # blank lines in the first file for mod declarations.
    blocks = max(1, lines // 2000)
    for block in range(blocks):
        source = []
        rust = []
        for i in range(block * 200, min((block + 1) * 200, lines // 10)):
            source.append(f"""function rule_{i:05}(x: int): int {{
    return x + {i}
}}
function score_{i:05}(x: int): int {{
    return rule_{i:05}(x)
}}
test("check_{i:05}", () => {{
    expect(score_{i:05}(1) == {i+1})
}})

""")
            rust.append(f"""pub fn rule_{i:05}(x: i64) -> i64 {{
    x + {i}
}}
pub fn score_{i:05}(x: i64) -> i64 {{
    rule_{i:05}(x)
}}
#[test] fn check_{i:05}() {{
    if score_{i:05}(1) != {i+1} {{ panic!(); }}
}}
""")
            rust.append(f"mod part{i+1};\n" if i + 1 < blocks else "\n")
        (root / f"part{block}.{ext}").write_text("".join(source))
        (root / f"part{block}.rs").write_text("".join(rust))

    # No external dependencies, cargo, build scripts or proc macros.
    crate = {"root_module": "part0.rs", "edition": "2021", "deps": [], "cfg": ["test"]}
    (root / "rust-project.json").write_text(json.dumps({"crates": [crate]}))


class Analyzer:
    """Synchronous client with one outstanding LSP request."""

    def __init__(self, process, root):
        self.process = process
        self.number = 0
        self.request("initialize", {
            "processId": os.getpid(), "rootUri": root.as_uri(), "capabilities": {},
            "initializationOptions": {
                "checkOnSave": False, "numThreads": 4,
                "diagnostics": {"enable": False}, "procMacro": {"enable": False},
            },
        })
        self.send({"method": "initialized", "params": {}})

    def send(self, message):
        body = json.dumps({"jsonrpc": "2.0", **message}).encode()
        self.process.stdin.write(f"Content-Length: {len(body)}\r\n\r\n".encode() + body)
        self.process.stdin.flush()

    def request(self, method, params):
        self.number += 1
        self.send({"id": self.number, "method": method, "params": params})
        stream = self.process.stdout
        while True:
            headers = {}
            while True:
                line = stream.readline()
                if not line:
                    raise RuntimeError("rust-analyzer stopped")
                if line == b"\r\n":
                    break
                key, value = line.split(b":", 1)
                headers[key.lower()] = value
            message = json.loads(stream.read(int(headers[b"content-length"])))
            if "method" in message:
                if "id" in message:
                    self.send({"id": message["id"], "result": None})
                continue
            assert message["id"] == self.number, message
            if "error" in message:
                if message["error"]["code"] == -32801:  # ContentModified during startup
                    return None
                raise RuntimeError(message["error"])
            return message["result"]

    def symbols(self, name):
        return self.request("workspace/symbol", {"query": "#" + name})

    def navigate(self, root, name):
        # Like an editor's list of results, render file:line and matching
        # source. Include the containing function header at each call.
        symbols = self.symbols(name)
        assert len(symbols) == 1, symbols
        location = symbols[0]["location"]
        rows = []
        for level in range(3):
            uri = location["uri"]
            path = Path(uri.removeprefix(root.as_uri() + "/"))
            source = (root / path).read_text().splitlines()
            index = location["range"]["start"]["line"]
            header = index if level == 0 else index - 1
            for line in range(header, index + 1):
                rows.append(f"{path}:{line+1}:{source[line]}\n")
            if level < 2:
                refs = self.request("textDocument/references", {
                    "textDocument": {"uri": uri},
                    "position": {"line": header, "character": source[header].index("fn ") + 3},
                    "context": {"includeDeclaration": False},
                })
                assert len(refs) == 1, refs
                location = refs[0]
        return "".join(rows).encode()


def grep(ext, name):
    return subprocess.check_output(["rg", "--no-config", "-n", "-w", "-B1", "-j4", "-g", f"*.{ext}", name, "."])


def search(ext, name):
    first = grep(ext, name)
    # The line before the call gives the name to look up next.
    caller, = [line.split(b"function ")[1].split(b"(")[0] for line in first.splitlines()
               if b"function " in line and name.encode() not in line]
    return first + grep(ext, caller.decode())


def measure(tool, steps, lines, ext, rounds, query):
    elapsed, sizes = [], []
    for i in range(rounds):
        # Visit different symbols across the program, with equal-width names.
        number = (2 * i + 1) * (lines // 10) // (2 * rounds)
        name = f"rule_{number:05}"
        if tool == "map-first":
            # Each project lives in its own temporary directory.
            Path(f".{ext}-map-cache").unlink(missing_ok=True)
        start = time.perf_counter()
        result = query(name)
        elapsed.append((time.perf_counter() - start) * 1000)
        sizes.append(len(result))
        path = f"part{number//200}.{'rs' if tool == 'ra' else ext}"
        # Map labels the call with the caller's name. Source views show
        # the callee's name on that line. Require both declarations too.
        at_call = "score" if tool.startswith("map") else "rule"
        for stem, offset in [("rule", 1), ("score", 4), (at_call, 5), ("check", 7)]:
            symbol = f"{stem}_{number:05}".encode()
            # rg puts dashes around the line number on context rows.
            place = re.compile(re.escape(path.encode()) + rb"[:-]" +
                               str(number % 200 * 10 + offset).encode() + rb"(?![0-9])")
            assert any(symbol in row and place.search(row) for row in result.splitlines()), result
    unit = "step" if steps == 1 else "steps"
    print(f"{lines} {tool} {steps} {unit}, {statistics.median(sizes):g} bytes, "
          f"{statistics.median(elapsed):.2f} ms median, samples",
          " ".join(f"{t:.2f}" for t in elapsed), flush=True)


def benchmark(root, args, lines):
    ext = args.compiler.stem
    generate(root, lines, ext)
    for suffix in (ext, "rs"):
        files = list(root.glob(f"*.{suffix}"))
        assert sum(path.read_bytes().count(b"\n") for path in files) == lines
        print(f"{lines} lines in {len(files)} .{suffix} files, {sum(p.stat().st_size for p in files)} source bytes")
    if "map" in args.tools:
        def lookup(name):
            return subprocess.check_output([args.compiler, "map", ".", name, "--tests"])
        measure("map-first", 1, lines, ext, args.rounds, lookup)
        measure("map", 1, lines, ext, args.rounds, lookup)
        overview = subprocess.check_output([args.compiler, "map", "."])
        assert len(overview) <= 4096 and len(overview.splitlines()) <= 32, overview
        print(f"{lines} map overview {len(overview)} bytes, {len(overview.splitlines())} lines")
    if "rg" in args.tools:
        measure("rg", 2, lines, ext, args.rounds, lambda name: search(ext, name))
    if "ra" in args.tools:
        start = time.perf_counter()
        with subprocess.Popen([os.getenv("RUST_ANALYZER", "rust-analyzer")],
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE) as process:
            try:
                analyzer = Analyzer(process, root)
                while not analyzer.symbols("rule_00000"):
                    if time.perf_counter() - start > 45:
                        raise RuntimeError("no symbols after 45 seconds")
                    time.sleep(0.02)
                print(f"{lines} ra startup to first symbol {(time.perf_counter()-start)*1000:.2f} ms")
                measure("ra", 3, lines, ext, args.rounds, lambda name: analyzer.navigate(root, name))
                analyzer.request("shutdown", None)
                analyzer.send({"method": "exit"})
                process.wait(timeout=5)
            finally:
                if process.poll() is None:
                    process.kill()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("compiler", type=Path)
    parser.add_argument("--lines", type=int, nargs="+", choices=[1000, 20000, 200000],
                        default=[1000, 20000, 200000])
    parser.add_argument("--tools", nargs="+", choices=["map", "rg", "ra"], default=["map", "rg", "ra"])
    parser.add_argument("--rounds", type=int, default=5)
    args = parser.parse_args()
    conditions.show({"Koob": conditions.all_threads()}, args.compiler)
    if args.rounds < 1:
        parser.error("rounds must be positive")
    args.compiler = args.compiler.resolve()
    initial = Path.cwd()
    for lines in args.lines:
        with tempfile.TemporaryDirectory() as folder:
            os.chdir(folder)
            try:
                benchmark(Path.cwd(), args, lines)
            finally:
                os.chdir(initial)
