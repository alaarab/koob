"""Cargo's browser runner. With no arguments, watch and replace the module."""
import base64
import os
import subprocess
import sys
import time
import webbrowser
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Condition, Thread, Timer

template = Path("page.html").read_text()
if len(sys.argv) > 1:
    wasm = Path(sys.argv[1]).resolve()
    page = wasm.with_suffix(".html")
    page.write_text(template.replace("{{DATA}}", base64.b64encode(wasm.read_bytes()).decode()))
    print(page.as_uri())
    if "NO_OPEN" not in os.environ:
        webbrowser.open(page.as_uri())
    sys.exit()

changed = Condition()
version = 0
code = b""


class Request(BaseHTTPRequestHandler):
    timeout = 10

    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.headers.get("Host") != self.server.address:
            return self.send_error(403)
        if self.path == "/":
            body = template.replace("{{DATA}}", "").encode()
            kind = "text/html"
            stamp = 0
        elif self.path.startswith("/next/") and self.path[6:].isdigit():
            with changed:
                changed.wait_for(lambda: version > int(self.path[6:]), timeout=15)
                stamp = version
                body = code if stamp > int(self.path[6:]) else b""
            kind = "application/wasm"
        else:
            return self.send_error(404)
        self.send_response(200 if body else 204)
        self.send_header("Cache-Control", "no-store")
        self.send_header("Version", str(stamp))
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


with ThreadingHTTPServer(("127.0.0.1", 0), Request) as server:
    server.address = "%s:%d" % server.server_address
    Thread(target=server.serve_forever, daemon=True).start()
    print("playing on http://" + server.address, flush=True)
    target = Path(os.getenv("CARGO_TARGET_DIR", "target"))
    wasm = target / "wasm32-unknown-unknown/debug/frost.wasm"
    previous = None
    deadline = time.monotonic() + 3600
    for _ in range(720000):
        if time.monotonic() >= deadline:
            break
        sources = {p: p.read_bytes() for p in Path("src").glob("*.rs")}
        if sources != previous:
            previous = sources
            # With timeout= Python only looks every 50 ms whether the build has ended.
            build = subprocess.Popen(["cargo", "build", "--offline", "--quiet"])
            limit = Timer(30, build.kill)
            limit.start()
            built = build.wait() == 0
            limit.cancel()
            if built:
                with changed:
                    code = wasm.read_bytes()
                    version += 1
                    changed.notify_all()
        time.sleep(.005)
    sys.exit("reload session timed out after one hour")
