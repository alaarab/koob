"""A rename must cover every caller or explain why it cannot."""
import os, pathlib, sys, tempfile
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

    def rename(path=shared, name="doubleIt"):
        return e.request("textDocument/rename", {"textDocument": {"uri": path.as_uri()},
                         "position": {"line": 0, "character": 17 if path == shared else 10}, "newName": name})

    def refused(reply, reason):
        assert reason in reply.get("error", {}).get("message", "") and "result" not in reply, reply

    # Even a closed sibling program can depend on this definition.
    refused(rename(), "another program")
    refused(rename(a), "another program")
    b.write_bytes(b"\xff")
    refused(rename(a), b.name)
    b.write_text(uses + "/*")
    refused(rename(a), b.name)
    b.write_text("function result() {\n  const taken = 1\n}")
    refused(rename(a, "taken"), f"{b.name}:2")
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
        for target in (shared, shared.parent):
            link = b.parent / ("alias" if target.is_dir() else f"alias.{ext}")
            link.symlink_to(target)
            refused(rename(a), "link")
            link.unlink()
        # A link on an import path matters even when the target is inside the workspace.
        link = a.parent / "linked"
        link.symlink_to(shared.parent)
        a.write_text(uses.replace("../shared", "./linked"))
        refused(rename(a), "link")
        a.write_text(uses)
        link.unlink()
        os.link(shared, link)
        refused(rename(a), "link")
        link.unlink()

        # Unrelated links, including a broken one, need no edits.
        (b.parent / "link").symlink_to(root / "missing")
        (b.parent / f"alias.{ext}").symlink_to(b)
        os.link(b, b.parent / f"copy.{ext}")
        assert len(rename(a)["result"]["changes"]) == 2
        # A link to the imported file does not affect a local edit.
        link.symlink_to(shared)
        a.write_text(uses.replace("return twice(3)", "const n = 3; return twice(n)"))
        local = e.ask("textDocument/rename", {"textDocument": {"uri": a.as_uri()},
                      "position": {"line": 1, "character": 31}, "newName": "inputCount"})
        assert len(local["changes"][a.as_uri()]) == 2, local
        a.write_text(uses)
        link.unlink()
    for ignored in ("node_modules/.bin", ".git", "dist", "target", "out"):
        folder = root / ignored
        folder.mkdir(parents=True)
        (folder / f"bad.{ext}").write_bytes(b"\xff")
        if sys.platform != "win32":
            (folder / "link").symlink_to(shared)
    assert len(rename(a)["result"]["changes"]) == 2
    replay = root / "first/replays/example.play"
    replay.parent.mkdir()
    replay.write_text("0.00 show twice(2)\n")
    refused(rename(a), replay.name)
    replay.unlink()
    a.write_bytes(b"\xff")
    refused(rename(a), a.name)
    e.tell("exit", None)
    assert e.p.wait(5) == 0

# A new name can redirect a call even in a file with no edit.
with tempfile.TemporaryDirectory() as folder:
    root = pathlib.Path(folder).resolve()
    code, caller, main = [root / f"{name}.{ext}" for name in ("a", "c", "main")]
    code.write_text("function mine(a: number, b: number, c: number): number { return 42 }")
    caller.write_text("function called(): number { return mine(1, 2, 3) }")
    main.write_text("function other(): number {\n  return clamp(5, 0, 3)\n}")
    e = Editor(compiler, root)

    def change(name):
        return e.request("textDocument/rename", {"textDocument": {"uri": code.as_uri()},
                         "position": {"line": 0, "character": 10}, "newName": name})

    refused(change("clamp"), f"{main.name}:2")
    for name in ("trim", "rgb", "remainder"):
        refused(change(name), "prelude:")
    main.write_text('function other(): string {\n  const used = "free"\n  return used // free\n}')
    refused(change("used"), f"{main.name}:2")
    assert len(change("free")["result"]["changes"]) == 2
    e.tell("exit", None)
    assert e.p.wait(5) == 0
print("Shared rename checks passed")
