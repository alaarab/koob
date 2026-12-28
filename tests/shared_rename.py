"""A rename must cover every caller or explain why it cannot."""
import pathlib, sys, tempfile
from lsp import Editor

compiler = pathlib.Path(sys.argv[1]).resolve()
ext = compiler.stem

with tempfile.TemporaryDirectory() as folder:
    root = pathlib.Path(folder).resolve()
    shared, a, b = [root / d / f"main.{ext}" for d in ("shared", "first", "second")]
    for path in (shared, a, b):
        path.parent.mkdir()
    code = "export function twice(n: int): int { return n * 2 }\n"
    uses = 'import { twice } from "../shared/main"\nfunction result(): int { return twice(3) }\n'
    shared.write_text(code)
    a.write_text(uses)
    b.write_text(uses)
    e = Editor(compiler, root)

    def rename(path=shared):
        return e.request("textDocument/rename", {"textDocument": {"uri": path.as_uri()},
                         "position": {"line": 0, "character": 17 if path == shared else 10}, "newName": "doubleIt"})

    def refused(reply, reason):
        assert reason in reply.get("error", {}).get("message", "") and "result" not in reply, reply

    # Even a closed sibling program can depend on this definition.
    refused(rename(), "another program")
    refused(rename(a), "another program")
    b.write_bytes(b"\xff")
    refused(rename(a), b.name)
    b.write_text(uses + "/*")
    refused(rename(a), b.name)
    # Unsaved code takes precedence over the saved copy, also in another program.
    b.write_text("function result() {}")
    e.tell("textDocument/didOpen", {"textDocument": {"uri": b.as_uri(), "version": 1, "text": uses}})
    refused(rename(a), "another program")
    e.tell("textDocument/didClose", {"textDocument": {"uri": b.as_uri()}})
    edits = rename(a)["result"]["changes"]
    assert len(edits[a.as_uri()]) == 2 and len(edits[shared.as_uri()]) == 1, edits

    more = a.with_name(f"more.{ext}")
    more.write_text(uses.replace("result", "other"))
    edits = rename(a)["result"]["changes"]
    assert {k: len(v) for k, v in edits.items()} == {a.as_uri(): 2, more.as_uri(): 2, shared.as_uri(): 1}, edits
    more.write_text(uses.replace("result", "doubleIt"))
    refused(rename(a), "doubleIt")
    more.unlink()

    if sys.platform != "win32":
        for target in (shared, shared.parent, root / "missing"):
            link = b.parent / ("alias" if target.is_dir() else f"alias.{ext}")
            link.symlink_to(target)
            refused(rename(a), "link")
            link.unlink()
    replay = root / "first/replays/example.play"
    replay.parent.mkdir()
    replay.write_text("0.00 show twice(2)\n")
    refused(rename(a), replay.name)
    replay.unlink()
    a.write_bytes(b"\xff")
    refused(rename(a), a.name)
    e.tell("exit", None)
    assert e.p.wait(5) == 0
print("Shared rename checks passed")
