"""A synchronous language client for tests and timing requests."""
import json, subprocess, time


class Editor:
    def __init__(self, compiler, folder, capabilities=None):
        self.p = subprocess.Popen([compiler, "editor"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, cwd=folder)
        self.n, self.marks, self.refreshes = 0, {}, 0
        self.capabilities = self.ask("initialize", {"rootUri": folder.as_uri(), "capabilities": capabilities or {}})["capabilities"]
        self.tell("initialized", {})

    def send(self, m):
        b = json.dumps({"jsonrpc": "2.0", **m}).encode()
        self.p.stdin.write(b"Content-Length: %d\r\n\r\n" % len(b) + b)
        self.p.stdin.flush()

    def tell(self, method, params):
        self.send({"method": method, "params": params})

    def read(self):
        n = int(self.p.stdout.readline().split(b":")[1])
        self.p.stdout.readline()
        m = json.loads(self.p.stdout.read(n))
        if m.get("method") == "workspace/inlayHint/refresh":
            self.refreshes += 1
            self.send({"id": m["id"], "result": None})
        if m.get("method") == "textDocument/publishDiagnostics":
            self.marks[m["params"]["uri"]] = [(d["range"]["start"]["line"], d["message"]) for d in m["params"]["diagnostics"]]
        return m

    def request(self, method, params):
        self.n += 1
        self.send({"id": self.n, "method": method, "params": params})
        while (m := self.read()).get("id") != self.n:
            pass
        return m

    def ask(self, method, params):
        m = self.request(method, params)
        assert "error" not in m, m
        return m["result"]

    def change(self, file, text):
        """Returns the marks for a new text, and how long they took."""
        t = time.perf_counter()
        self.tell("textDocument/didChange", {"textDocument": {"uri": file.as_uri(), "version": 1}, "contentChanges": [{"text": text}]})
        while self.read().get("method") != "textDocument/publishDiagnostics":
            pass
        return self.marks[file.as_uri()], (time.perf_counter() - t) * 1e3
