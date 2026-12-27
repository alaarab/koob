"""Talks to the language server as an editor does: usage: python3 tests/editor.py COMPILER"""
import json, pathlib, re, subprocess, sys, tempfile, time

compiler = pathlib.Path(sys.argv[1]).resolve()
ext = compiler.stem
CODE = '''type Ball = { y: number }
function fall(b: Ball): Ball { return { y: b.y + 1 } }
test("falls", () => { expect(fall({ y: 1 }).y == 2) })
test("real", { Files: real }, () => { writeFile("made", "") })
'''


class Editor:
    def __init__(self, folder):
        self.p = subprocess.Popen([compiler, "editor"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, cwd=folder)
        self.n, self.marks = 0, {}
        self.capabilities = self.ask("initialize", {"rootUri": folder.as_uri(), "capabilities": {}})["capabilities"]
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
        if m.get("method") == "textDocument/publishDiagnostics":
            self.marks[m["params"]["uri"]] = [(d["range"]["start"]["line"], d["message"]) for d in m["params"]["diagnostics"]]
        return m

    def ask(self, method, params):
        self.n += 1
        self.send({"id": self.n, "method": method, "params": params})
        while (m := self.read()).get("id") != self.n:
            pass
        assert "error" not in m, m
        return m["result"]

    def change(self, file, text):
        """Returns the marks for a new text, and how long they took."""
        t = time.perf_counter()
        self.tell("textDocument/didChange", {"textDocument": {"uri": file.as_uri(), "version": 1}, "contentChanges": [{"text": text}]})
        while self.read().get("method") != "textDocument/publishDiagnostics":
            pass
        return self.marks[file.as_uri()], (time.perf_counter() - t) * 1e3


def colors(line):
    """Each word that the grammar for editors shows as one of the language."""
    rules = [r for r in json.loads((pathlib.Path(__file__).parent.parent / "editors/vscode/grammar.json").read_text())["patterns"] if "match" in r]
    at, found = 0, []
    while hits := [(m.start(), k) for k, r in enumerate(rules) if (m := re.compile(r["match"]).search(line, at)) and m.end() > at]:
        k = min(hits)[1]
        m = re.compile(rules[k]["match"]).search(line, at)
        names = {int(g): c["name"] for g, c in rules[k].get("captures", {"0": rules[k]}).items()}
        found += [m[g] for g, n in names.items() if n in ("storage.type", "keyword.control")]
        at = m.end()
    return found


for line, words in [
    ("for (const of of of) of += 1", ["for", "const", "of"]), ("type Of = { of: int, type: int }", ["type"]), ("function test(type: int, of: int): int { return type * of }", ["function", "return"]),
    ('test("a", () => { let type = 1; type += test })', ["test", "let"]), ("const type = match (x) { _ => 1 }", ["const", "match"]), ("if (type in map) export type T = int", ["if", "in", "export", "type"]),
]:
    assert colors(line) == words, (line, colors(line))

with tempfile.TemporaryDirectory(prefix="é ") as d:
    d = pathlib.Path(d).resolve()
    (d / "game").mkdir()
    main, other = d / "game" / f"main.{ext}", d / "game" / f"other.{ext}"
    main.write_text(CODE)
    other.write_text("function twice(n: int): int { return n * 2 }\n")
    # Another program next to it, whose names don't clash with this one's.
    (d / "second").mkdir()
    (d / "second" / f"main.{ext}").write_text(CODE)
    e = Editor(d)
    e.tell("textDocument/didOpen", {"textDocument": {"uri": main.as_uri(), "languageId": ext, "version": 1, "text": CODE}})
    marks, _ = e.change(main, CODE.replace("+ 1", "+ true"))
    assert marks == [(1, "`+` needs two values of one type, not number and boolean")], marks
    marks, ms = e.change(main, CODE.replace("+ 1", "+ 3"))
    assert marks == [(2, 'the test "falls" failed: this expectation is false: the left side is 4, and the right is 2')], marks
    marks, _ = e.change(main, CODE.replace("+ 1 }", ""))
    assert len(marks) == 1 and "expected" in marks[0][1], marks
    more = CODE + 'test("slow", () => { while (true) { } })\ntest("é", () => { const a = "é𝄞"; expect(twice(3) == 7) })\n'
    marks, _ = e.change(main, more)
    assert [m[0] for m in marks] == [4, 5], marks
    # Both of these names are after characters that take more than one byte.
    line = more.splitlines()[5]
    at = {"line": 5, "character": len(line[: line.index("twice") + 2].encode("utf-16-le")) // 2}
    where = {"textDocument": {"uri": main.as_uri()}, "position": at}
    assert [p["uri"] for p in e.ask("textDocument/definition", where)] == [other.as_uri()]
    assert "function twice(n: int): int" in e.ask("textDocument/hover", where)["contents"]["value"]
    # The text in the editor goes before the one on disk, until the file is closed.
    assert main.read_text() == CODE and not (d / "made").exists() and not (d / "game" / "made").exists()
    e.tell("textDocument/didClose", {"textDocument": {"uri": main.as_uri()}})
    while e.marks[main.as_uri()]:
        e.read()
    # An empty intermediate folder does not start a separate program.
    helper = main.parent / "lib" / "math" / f"helper.{ext}"
    helper.parent.mkdir(parents=True)
    helper.write_text("function height(b: Ball): number { return b.y }\n")
    e.tell("textDocument/didOpen", {"textDocument": {"uri": helper.as_uri(), "version": 1, "text": helper.read_text()}})
    where = {"textDocument": {"uri": helper.as_uri()}, "position": {"line": 0, "character": 20}}
    assert [p["uri"] for p in e.ask("textDocument/definition", where)] == [main.as_uri()]
    assert not e.marks.get(helper.as_uri()), e.marks
    # A quick fix edits the identifier only, after an astral character and a decoy in a string.
    typo = CODE + 'test("𝄞 twicf", () => { expect(twicf(2) == 4) })\n'
    marks, _ = e.change(main, typo)
    assert len(marks) == 1 and "twice" in marks[0][1], marks
    doc = {"textDocument": {"uri": main.as_uri()}}
    span = {"start": {"line": 4, "character": 0}, "end": {"line": 5, "character": 0}}
    fixes = e.ask("textDocument/codeAction", {**doc, "range": span, "context": {"diagnostics": []}})
    assert e.capabilities["codeActionProvider"] and len(fixes) == 1, fixes
    fix, = fixes[0]["edit"]["changes"][main.as_uri()]
    start = len(typo.splitlines()[4].split("expect(")[0]) + 8
    assert fix == {"range": {"start": {"line": 4, "character": start}, "end": {"line": 4, "character": start + 5}}, "newText": "twice"}, fix
    assert e.ask("textDocument/codeAction", {**doc, "range": {"start": where["position"], "end": where["position"]}, "context": {"diagnostics": []}}) == []
    assert e.capabilities["inlayHintProvider"]
    def hints(first, last):
        lines = {"start": {"line": first, "character": 0}, "end": {"line": last, "character": 0}}
        return e.ask("textDocument/inlayHint", {**doc, "range": lines})
    assert hints(0, 5) == []
    assert not e.change(main, CODE)[0]
    passed, = hints(0, 4)
    assert passed["label"] == "passed" and passed["position"] == {"line": 2, "character": len(CODE.splitlines()[2])}, passed
    assert not hints(0, 2) and not hints(3, 4)
    # A cached pass still has a result. A real test is never presented as passed.
    assert hints(2, 3) == [passed]
    assert e.change(main, CODE.replace("+ 1", "+ 3"))[0]
    failed, = hints(0, 4)
    assert failed["label"] == "failed" and "left side is 4" in failed["tooltip"], failed
    assert not (d / "game" / "made").exists()
    e.ask("shutdown", None)
    e.tell("exit", None)
    assert e.p.wait(5) == 0
    print(f"marks a failed test {ms:.0f} ms after a change")
