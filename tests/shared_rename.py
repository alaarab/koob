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
    assert len(rename(a, "taken")["result"]["changes"]) == 2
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
    folder = root / "node_modules/.bin"
    folder.mkdir(parents=True)
    if sys.platform != "win32":
        (folder / "link").symlink_to(root / "missing")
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
    assert len(change("used")["result"]["changes"]) == 2
    assert len(change("free")["result"]["changes"]) == 2
    e.tell("exit", None)
    assert e.p.wait(5) == 0
# Source discovery agrees with the compiler, even under output folders.
with tempfile.TemporaryDirectory() as folder:
    root = pathlib.Path(folder).resolve()
    code = root / f"a.{ext}"
    code.write_text("function mine(n: int): int { return n }")
    e = Editor(compiler, root)
    paths = [code]
    for name in ("target", "out", "dist", "node_modules"):
        path = root / name / f"c.{ext}"
        path.parent.mkdir()
        path.write_text(f"function call{name}(): int {{ return mine(1) }}")
        paths.append(path)
    changes = change("dbl")["result"]["changes"]
    assert set(changes) == {p.as_uri() for p in paths}, changes
    use = e.ask("textDocument/rename", {"textDocument": {"uri": paths[1].as_uri()},
                "position": {"line": 0, "character": 36}, "newName": "dbl"})
    assert use["changes"] == changes, use
    e.tell("exit", None)
    assert e.p.wait(5) == 0

# A linked folder is a program under the path used by its relative imports.
if sys.platform != "win32":
    with tempfile.TemporaryDirectory() as folder:
        base = pathlib.Path(folder).resolve()
        root = base / "workspace"
        code = root / "shared" / f"main.{ext}"
        first = root / "first" / code.name
        second = base / "outside" / code.name
        for path in (code, first, second):
            path.parent.mkdir(parents=True)
        code.write_text("export function twice(n: int): int { return n * 2 }")
        first.write_text(uses)
        second.write_text(uses)
        (root / "second").symlink_to(second.parent)
        e = Editor(compiler, root)
        refused(rename(first), "second")
        e.tell("exit", None)
        assert e.p.wait(5) == 0

# A local can have the same name as an unrelated field. Capturing a use
# of an outer variable in an inner block must still fail the check.
with tempfile.TemporaryDirectory() as folder:
    workspace = pathlib.Path(folder).resolve()
    root = workspace / "one"
    root.mkdir()
    other = workspace / "two"
    other.mkdir()
    (other / f"b.{ext}").write_text("function z(: int")
    code = root / f"a.{ext}"
    code.write_text("function f(i: int): int { return i }")
    (root / f"row.{ext}").write_text("type Row = { x: int, name: string }")
    e = Editor(compiler, workspace)

    def local_change(name, line=0, col=11):
        return e.request("textDocument/rename", {"textDocument": {"uri": code.as_uri()},
                         "position": {"line": line, "character": col}, "newName": name})

    for name in ("x", "name"):
        assert len(local_change(name)["result"]["changes"][code.as_uri()]) == 2
    if sys.platform != "win32":
        (other / "up").symlink_to(workspace)
        assert len(local_change("value")["result"]["changes"][code.as_uri()]) == 2
    code.write_text('function make(x: int): Row { return { x, name: "a" } }')
    short = local_change("value", 0, code.read_text().index("x, name"))
    changes = short["result"]["changes"][code.as_uri()]
    assert [edit["newText"] for edit in changes] == ["value", "x: value"], changes
    code.write_text("function f(i: int): int {\n  if (i > 0) { const x = 1; return i + x }\n  return i\n}")
    refused(local_change("x"), f"{code.name}:2")
    e.tell("exit", None)
    assert e.p.wait(5) == 0

# A parameter of an exported function is local too, unless a tag in another file names it.
with tempfile.TemporaryDirectory() as folder:
    workspace = pathlib.Path(folder).resolve()
    code = workspace / "one" / f"a.{ext}"
    other = workspace / "two" / f"b.{ext}"
    for path in (code, other):
        path.parent.mkdir()
    code.write_text("export function twice(n: int): int { return n * 2 }")
    e = Editor(compiler, workspace)

    def parameter(name="value"):
        return e.request("textDocument/rename", {"textDocument": {"uri": code.as_uri()},
                         "position": {"line": 0, "character": 22}, "newName": name})

    def finished(reply):
        assert {k: len(v) for k, v in reply.get("result", {}).get("changes", {}).items()} == {code.as_uri(): 2}, reply

    # An unfinished program can't name it.
    other.write_text("function z(n: int")
    finished(parameter())
    if sys.platform != "win32":
        (other.parent / "up").symlink_to(workspace)
        finished(parameter())
        other.write_text("function z(): int { return 1 }")
        finished(parameter())
        (other.parent / "up").unlink()
    # A page can, also under another name for the function and when it returns a number.
    page = 'import { twice as Twice } from "../one/a"\nfunction shown(): Html { return <p><Twice n={3} /></p> }'
    other.write_text(page)
    refused(parameter(), "another program")
    other.write_text(page + "\nfunction z(: int")
    refused(parameter(), other.name)
    # Nobody knows what a file without an end holds.
    other.write_text(page + "\n/*")
    refused(parameter(), other.name)
    # The attributes of an ordinary element are something else.
    other.write_text(page.replace("<Twice n={3} />", "<b title={3}>n</b>") + "\nfunction z(: int")
    finished(parameter())
    # What stands between the tags is the parameter `children`.
    whole = "\nfunction start(): int { return 0 }\nfunction view(s: int): Html { return %s }"
    code.write_text("export function Boxed(children: Html): Html { return <div>{children}</div> }" + whole % "<p>one</p>")
    other.write_text('import { Boxed } from "../one/a"' + whole % "<Boxed><b>Hi</b></Boxed>")
    refused(parameter("content"), "another program")
    other.write_text("function shown(): Html { return <p>Hi</p> }\nfunction z(: int")
    finished(parameter("content"))
    # A file that is open in the editor can name it before it is ever saved.
    other.unlink()
    code.write_text("export function Shown(title: string): string { return title }")
    finished(parameter())
    unsaved = 'import { Shown as Panel } from "../one/a"' + whole % '<p><Panel title="Hi" /></p>'
    e.tell("textDocument/didOpen", {"textDocument": {"uri": other.as_uri(), "version": 1, "languageId": ext, "text": unsaved}})
    refused(parameter(), "another program")
    assert not other.exists()
    e.tell("exit", None)
    assert e.p.wait(5) == 0

print("Shared rename checks passed")
