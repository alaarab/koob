"""Member completion while the expression and function are still being written."""
import pathlib, sys, tempfile
from lsp import Editor

compiler = pathlib.Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory() as folder:
    root = pathlib.Path(folder).resolve()
    file = root / f"main.{compiler.stem}"
    e = Editor(compiler, root)
    doc = {"uri": file.as_uri()}
    head = """type Row = { tags: string[] }
function edit(names: string[], counts: Record<string, int>, rows: Row[]) {
  const saved = names
  """
    e.tell("textDocument/didOpen", {"textDocument": {**doc, "version": 1, "text": head}})

    def labels(before, after=""):
        e.tell("textDocument/didChange", {"textDocument": doc, "contentChanges": [{"text": head + before + after}]})
        pos = {"line": 3, "character": 2 + len(before.encode("utf-16-le")) // 2}
        result = e.ask("textDocument/completion", {"textDocument": doc, "position": pos})
        return {item["label"] for item in result}

    lists = {"length", "push", "map", "sortBy", "join", "slice"}
    records = {"length", "has", "get", "keys", "values"}
    for expr in ("names.", "saved.ma", "rows[0].tags.", 'const x = "𝄞"; names.', "names /* ] */ ."):
        got = labels(expr)
        assert lists <= got and not (records - lists) & got, (expr, got)
    for expr in ("counts.", "counts.va", "if (true) { const names = counts; names."):
        got = labels(expr, " }" if expr == "counts.va" else "")
        assert records <= got and not (lists - records) & got, (expr, got)
    for expr in ("if (names.", "while (names.", "for (const n of names.", "if ((saved.", "const line = `a ${names."):
        assert lists <= labels(expr), expr
    for tail in ("", ")", "; i++) {} }"):
        assert lists <= labels("for (let i = 0; i < names.", tail), tail
    assert lists <= labels("const n = true ? names.")
    assert records <= labels("match (counts.")
    assert records <= labels("const line = `a ${counts.", "}` }")
    assert labels("const line = `a ${rows[0].") == {"tags"}
    assert labels("rows[0].") == {"tags"}
    assert "join" not in labels("rows.")
    assert lists <= labels("names.", "map(n => n) }")
    # Other parts of the call or the record can still be missing.
    for before in ("edit(names, rows[0].", "edit(rows[0].", "let all = rows; all.push({ other: rows[0].", "const r: Row = { tags: names, more: rows[0].", "const n = { a: 1, b: rows[0].",
                   "names.slice(1, 2, rows[0].", "const n = missing(1, rows[0].", "rows.map(r => edit(names, r."):
        for after in ("", "\n}"):
            assert labels(before, after) == {"tags"}, (before, after, labels(before, after))
    for expr in ("// names.", "const s = `names.", 'const s = "names.', "/* names.", "missing.", "counts.length."):
        assert not labels(expr), expr
    assert "." in e.capabilities["completionProvider"]["triggerCharacters"]
    e.tell("exit", None)
    assert e.p.wait(5) == 0
print("Member completion checks passed")
