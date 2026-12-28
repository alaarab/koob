"""Talks to the language server as an editor does: usage: python3 tests/editor.py COMPILER"""
import json, pathlib, re, sys, tempfile
from lsp import Editor

compiler = pathlib.Path(sys.argv[1]).resolve()
ext = compiler.stem
CODE = '''type Ball = { y: number }
function fall(b: Ball): Ball { return { y: b.y + 1 } }
test("falls", () => { expect(fall({ y: 1 }).y == 2) })
test("real", { Files: real }, () => { writeFile("made", "") })
'''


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
    e = Editor(compiler, d)
    e.tell("textDocument/didOpen", {"textDocument": {"uri": main.as_uri(), "languageId": ext, "version": 1, "text": CODE}})
    marks, _ = e.change(main, CODE.replace("+ 1", "+ true"))
    assert marks == [(1, "`+` needs two values of one type, not number and boolean")], marks
    marks, ms = e.change(main, CODE.replace("+ 1", "+ 3"))
    assert marks == [(2, 'the test "falls" failed: this expectation is false: the left side is 4, and the right is 2')], marks
    marks, _ = e.change(main, CODE.replace("+ 1 }", ""))
    assert len(marks) == 1 and "expected" in marks[0][1], marks
    table = "const COLORS: int[] = [1, 2]\nfunction first(): int { return COLORS[0] }\n"
    assert e.change(main, table)[0] == []
    marks, _ = e.change(main, table + "function bad() { COLORS[0]++ }\n")
    assert any("COLORS` is a constant" in m[1] for m in marks), marks
    wide = "type Stats = { " + ", ".join(f"n{i}: int" for i in range(65)) + " }\n"
    wide += "function last(s: Stats): int { return s.n64 }\n"
    assert e.change(main, wide)[0] == []
    marks, _ = e.change(main, wide.replace("s.n64", "s.n65"))
    assert len(marks) == 1 and marks[0][0] == 1 and "n65" in marks[0][1], marks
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


def at(file, line, column):
    return {"textDocument": {"uri": file.as_uri()}, "position": {"line": line, "character": column}}


def edits(reply, file):
    return [(a["range"]["start"]["line"], a["range"]["start"]["character"], a["range"]["end"]["character"], a["newText"])
            for a in reply["changes"][file.as_uri()]]


with tempfile.TemporaryDirectory() as folder:
    root = pathlib.Path(folder).resolve()
    main, rules, private = [root / f"{name}.{ext}" for name in ("main", "rules", "private")]
    rules.write_text("export function twice(n: int): int { return n * 2 }\n")
    private.write_text("function twice(n: int): int { return n + n }\n")
    main.write_text('import { twice } from "./rules"\n')
    source = main.read_text() + '''type Box = { twice: int }
function check(x: int): string {
  const box: Box = { twice: x }
  const count = twice(box.twice)
  if (count > 0) {
    const count = 2
    expect(count == 2)
  }
  return `twice 𝄞 ${twice(count)}` // twice
}
test("twice", () => { expect(check(1) == "twice 𝄞 4") })
'''
    e = Editor(compiler, root)
    e.tell("textDocument/didOpen", {"textDocument": {"uri": main.as_uri(), "version": 1, "text": source}})
    call = at(main, 4, 18)
    where = e.ask("textDocument/definition", call)
    assert not any(e.marks.values()), e.marks
    assert where == [{"uri": rules.as_uri(), "range": {"start": {"line": 0, "character": 16}, "end": {"line": 0, "character": 21}}}], where
    assert e.capabilities["referencesProvider"] and e.capabilities["renameProvider"]["prepareProvider"]
    assert e.ask("textDocument/definition", at(main, 9, 13)) is None
    assert e.ask("textDocument/prepareRename", at(main, 9, 39)) is None
    refs = e.ask("textDocument/references", {**call, "context": {"includeDeclaration": False}})
    assert [(r["uri"], r["range"]["start"]["line"]) for r in refs] == [(main.as_uri(), n) for n in (0, 4, 9)], refs
    refs = e.ask("textDocument/references", {**call, "context": {"includeDeclaration": True}})
    assert len(refs) == 4 and where[0] in refs
    prepared = e.ask("textDocument/prepareRename", call)
    assert prepared["range"]["start"] == {"line": 4, "character": 16} and prepared["placeholder"] == "twice"
    renamed = e.ask("textDocument/rename", {**call, "newName": "doubleIt"})
    assert set(renamed["changes"]) == {main.as_uri(), rules.as_uri()}, renamed
    assert edits(renamed, rules) == [(0, 16, 21, "doubleIt")]
    assert edits(renamed, main) == [(0, 9, 14, "doubleIt"), (4, 16, 21, "doubleIt"), (9, 21, 26, "doubleIt")], renamed
    for invalid in ("if", "2twice", "two words", "count"):
        assert "error" in e.request("textDocument/rename", {**call, "newName": invalid})
    for q, want in [(at(main, 9, 28), "count: int"), (at(main, 3, 28), "x: int"), (at(main, 4, 23), "box: Box")]:
        assert want in e.ask("textDocument/hover", q)["contents"]["value"], q
    local = e.ask("textDocument/rename", {**at(main, 9, 28), "newName": "total"})
    assert edits(local, main) == [(4, 8, 13, "total"), (5, 6, 11, "total"), (9, 27, 32, "total")], local
    assert e.ask("textDocument/definition", at(main, 7, 12))[0]["range"]["start"]["line"] == 6
    alias = source.replace("import { twice }", "import { twice as times }").replace("twice(", "times(")
    e.tell("textDocument/didChange", {"textDocument": {"uri": main.as_uri(), "version": 2}, "contentChanges": [{"text": alias}]})
    assert e.ask("textDocument/definition", call) == where
    rename = e.ask("textDocument/rename", {**at(rules, 0, 18), "newName": "doubleIt"})
    assert edits(rename, main) == [(0, 9, 14, "doubleIt")], rename
    rename = e.ask("textDocument/rename", {**call, "newName": "doubled"})
    assert set(rename["changes"]) == {main.as_uri()} and len(edits(rename, main)) == 3, rename
    assert main.read_text().endswith('"./rules"\n')
    e.ask("shutdown", None)
    e.tell("exit", None)
    assert e.p.wait(5) == 0

# A checked file can become a dependency or a caller on an edit. A failing
# check must not become a basis for the next edit.
with tempfile.TemporaryDirectory() as folder:
    root = pathlib.Path(folder).resolve()
    entry, before, after, alone = [root / f"{n}.{ext}" for n in ("entry", "before", "after", "alone")]
    entry.write_text('test("points", () => { expect(points() == 7) })\n')
    before.write_text("function points(): int { return 7 }\n")
    after.write_text("function bonus(): int { return 8 }\n")
    alone.write_text("function alone(): int { const value = 1; return value }\n")
    e = Editor(compiler, root)

    def set_source(file, text):
        e.tell("textDocument/didOpen", {"textDocument": {"uri": file.as_uri(), "version": 1, "text": text}})
        q = {"textDocument": {"uri": entry.as_uri()}, "range": {"start": {"line": 0, "character": 0}, "end": {"line": 1, "character": 0}}}
        return [r["label"] for r in e.ask("textDocument/inlayHint", q)]

    assert set_source(entry, entry.read_text()) == ["passed"]
    assert set_source(before, "function points(): int { return bonus() }") == ["failed"]
    assert set_source(after, "function bonus(): int { return 7 }") == ["passed"]
    assert set_source(after, "function bonus(): string { return \"oops\" }") == [] and e.marks[before.as_uri()]
    assert set_source(alone, "function alone(): int { return 1 }") == [] and e.marks[before.as_uri()]
    assert set_source(after, "function changed(): int { return 7 }") == [] and e.marks[before.as_uri()]
    assert set_source(after, "function bonus(): int { return 7 }") == ["passed"]
    assert set_source(alone, alone.read_text()) == ["passed"]
    assert set_source(before, before.read_text()) == ["passed"]
    assert "value: int" in e.ask("textDocument/hover", at(alone, 0, 49))["contents"]["value"]
    assert not any(e.marks.values()), e.marks
    # A shared function has callers outside the test path. Changing its
    # signature or making it depend on another function must recheck them.
    assert set_source(alone, "function alone(): int { return bonus() }") == ["passed"]
    assert set_source(after, 'function bonus(): string { return "oops" }') == []
    assert e.marks[alone.as_uri()]
    assert set_source(after, "function bonus(): int { return points() }") == ["passed"]
    assert not any(e.marks.values()), e.marks
    assert set_source(before, 'function points(): string { return "oops" }') == []
    assert e.marks[after.as_uri()]
    assert set_source(before, before.read_text()) == ["passed"]
    assert not any(e.marks.values()), e.marks
    e.ask("shutdown", None)
    e.tell("exit", None)
    assert e.p.wait(5) == 0

# An inferred object depends on its type without naming it.
with tempfile.TemporaryDirectory() as folder:
    root = pathlib.Path(folder).resolve()
    types, use = (root / f"{n}.{ext}" for n in ("types", "use"))
    types.write_text("type P = { x: int }")
    use.write_text("function f(): int { const p = { x: 1 }; return p.x }")
    e = Editor(compiler, root)
    doc = {"uri": types.as_uri()}
    e.tell("textDocument/didOpen", {"textDocument": {**doc, "version": 1, "text": types.read_text()}})
    e.ask("textDocument/hover", at(types, 0, 5))
    assert not any(e.marks.values()), e.marks
    for version, field in enumerate(("y", "x"), 2):
        e.tell("textDocument/didChange", {"textDocument": {**doc, "version": version},
               "contentChanges": [{"text": f"type P = {{ {field}: int }}"}]})
        e.ask("textDocument/hover", at(types, 0, 5))
        assert bool(e.marks.get(use.as_uri())) == (field == "y"), e.marks
    e.ask("shutdown", None)
    e.tell("exit", None)
    assert e.p.wait(5) == 0

# A named buffer can be open before the first save. Closing it must put
# the missing import back, and neither navigation nor rename writes files.
with tempfile.TemporaryDirectory() as folder:
    root = pathlib.Path(folder).resolve()
    main, rules = [root / f"{n}.{ext}" for n in ("main", "rules")]
    main.write_text('import { doubleIt } from "./rules"\ntest("double", () => { expect(doubleIt(2) == 4) })\n')
    e = Editor(compiler, root)
    call = at(main, 1, 32)
    doc = {"uri": rules.as_uri(), "text": "export function doubleIt(x: int): int { return x * 2 }", "version": 1}
    e.tell("textDocument/didOpen", {"textDocument": doc})
    assert e.ask("textDocument/definition", call)[0]["uri"] == rules.as_uri(), e.marks
    assert not any(e.marks.values()) and not rules.exists()
    e.tell("textDocument/didClose", {"textDocument": {"uri": rules.as_uri()}})
    assert e.ask("textDocument/definition", call) is None
    assert "no file" in e.marks[main.as_uri()][0][1] and not rules.exists()
    e.ask("shutdown", None)
    e.tell("exit", None)
    assert e.p.wait(5) == 0

# Identically named fields on one line belong to their respective records.
with tempfile.TemporaryDirectory() as folder:
    root = pathlib.Path(folder).resolve()
    shapes, play = [root / f"{n}.{ext}" for n in ("shapes", "play")]
    shapes.write_text("type Player = { hp: int }\ntype Block = { hp: number }\n")
    play.write_text("""function player(hp: int): Player { return { hp } }
function sum(p: Player, b: Block): number { return p.hp + b.hp }
function tick(ref p: Player) { p.hp-- }
function life(p: Player): int { const { hp } = p; return hp }
test("life", () => {
  let p: Player = { hp: 3 }
  tick(p)
  expect(life(p) == 2)
})
""")
    e = Editor(compiler, root)
    where = at(play, 1, play.read_text().splitlines()[1].index("p.hp") + 2)
    target = e.ask("textDocument/definition", where)
    assert not any(e.marks.values()), e.marks
    assert target and target[0]["range"]["start"] == {"line": 0, "character": 16}, target
    assert "hp: int" in e.ask("textDocument/hover", where)["contents"]["value"]
    refs = e.ask("textDocument/references", {**where, "context": {"includeDeclaration": True}})
    assert len(refs) == 6, refs
    change = e.ask("textDocument/rename", {**where, "newName": "health"})
    assert edits(change, shapes) == [(0, 16, 18, "health")]
    assert [edit[-1] for edit in edits(change, play)] == ["health: hp", "health", "health", "health: hp", "health"], change
    # Applying the server's edits is a client operation. Check the resulting program.
    for path in (play, shapes):
        lines = path.read_text().splitlines(True)
        for i, first, last, value in reversed(edits(change, path)):
            lines[i] = lines[i][:first] + value + lines[i][last:]
        e.tell("textDocument/didOpen", {"textDocument": {"uri": path.as_uri(), "version": 1, "text": "".join(lines)}})
    assert "health: int" in e.ask("textDocument/hover", where)["contents"]["value"]
    assert not any(e.marks.values()), e.marks
    e.ask("shutdown", None)
    e.tell("exit", None)
    assert e.p.wait(5) == 0

# A variant and its patterns, including a shared arm and another enum with
# the same case. Only the matched type decides the owner of a bare pattern.
with tempfile.TemporaryDirectory() as folder:
    root = pathlib.Path(folder).resolve()
    src = root / f"main.{ext}"
    src.write_text("""enum Move { Idle, Walk, Jump(int) }
enum Other { Idle, Walk }
function score(m: Move): int {
  return match (m) { Idle | Walk => 0, Jump(n) => n }
}
test("move", () => { expect(score(Move.Jump(2)) == 2); expect(score(Move.Walk) == 0) })
""")
    e = Editor(compiler, root)
    for word, pos, replacement in (("Walk", 18, "Step"), ("Jump", 24, "Leap")):
        query = at(src, 3, src.read_text().splitlines()[3].index(word))
        decl = e.ask("textDocument/definition", query)
        assert not any(e.marks.values()), e.marks
        assert decl and decl[0]["range"]["start"] == {"line": 0, "character": pos}, decl
        assert f"Move.{word}" in e.ask("textDocument/hover", query)["contents"]["value"]
        change = e.ask("textDocument/rename", {**query, "newName": replacement})
        assert [edit[0] for edit in edits(change, src)] == [0, 3, 5], change
    e.ask("shutdown", None)
    e.tell("exit", None)
    assert e.p.wait(5) == 0

with tempfile.TemporaryDirectory() as folder:
    root = pathlib.Path(folder).resolve()
    main, part = [root / f"{n}.{ext}" for n in ("main", "part")]
    part.write_text("function Panel(title: string, children: Html): Html { return <div>{title}{children}</div> }\n")
    main.write_text("""type App = { title: string }
function start(): App { return { title: "abc" } }
function view(app: App): Html {
  return <Panel title={app.title}>Panel</Panel>
}
""")
    e = Editor(compiler, root)
    panel = at(main, 3, 12)
    change = e.ask("textDocument/rename", {**panel, "newName": "Card"})
    assert not any(e.marks.values()), e.marks
    assert change and [x[1] for x in edits(change, main)] == [10, 41], change
    assert len(edits(change, part)) == 1
    assert "error" in e.request("textDocument/rename", {**panel, "newName": "card"})
    change = e.ask("textDocument/rename", {**at(part, 0, 17), "newName": "heading"})
    assert edits(change, main) == [(3, 16, 21, "heading")], change
    assert len(edits(change, part)) == 2
    e.ask("shutdown", None)
    e.tell("exit", None)
    assert e.p.wait(5) == 0

# A jump at open can precede the first full check. A decoy inside a
# comment or string is not a definition. Other files still get diagnostics.
with tempfile.TemporaryDirectory() as folder:
    root = pathlib.Path(folder).resolve()
    for i in range(12):
        (root / f"p{i}.{ext}").write_text(f'const hint{i} = "move" // function move\n')
    bad = root / f"error.{ext}"
    bad.write_text("function bad(): int { return true }")
    rules = root / f"rule.{ext}"
    rules.write_text("function move(): int { return 5 }\n")
    main = root / f"main.{ext}"
    code = "function run(): int { return move() }"
    e = Editor(compiler, root)
    e.tell("textDocument/didOpen", {"textDocument": {"uri": main.as_uri(), "version": 1, "text": code}})
    where = at(main, 0, code.index("move"))
    assert e.ask("textDocument/definition", where)[0]["uri"] == rules.as_uri()
    assert "function move()" in e.ask("textDocument/hover", where)["contents"]["value"]
    assert e.marks[bad.as_uri()], e.marks
    e.ask("shutdown", None)
    e.tell("exit", None)
    assert e.p.wait(5) == 0


# Request a repair at the diagnostic, apply its edit and check the new buffer.
with tempfile.TemporaryDirectory() as folder:
    root = pathlib.Path(folder).resolve()
    main, other = [root / f"{n}.{ext}" for n in ("main", "other")]
    other.write_text("export function move(): int { return 5 }\n")
    main.write_text("")
    e = Editor(compiler, root)
    doc = {"uri": main.as_uri()}
    for bad, line, good in [
        ("function tick() {\n  const x = 0\n  x++\n}", 2, "function tick() {\n  let x = 0\n  x++\n}"),
        ("function tick(x: int) { x++ }", 0, "function tick(ref x: int) { x++ }"),
        ('function say() {\n  console.log("hi")\n}', 1, 'function say() uses Console {\n  console.log("hi")\n}'),
        ('function say() uses Clock { console.log("hi") }', 0, 'function say() uses Clock, Console { console.log("hi") }'),
        ('import {} from "./other"\nfunction go(): int { return move() }', 1,
         'import { move } from "./other"\nimport {} from "./other"\nfunction go(): int { return move() }'),
    ]:
        e.tell("textDocument/didChange", {"textDocument": doc, "contentChanges": [{"text": bad}]})
        span = {"start": {"line": line, "character": 0}, "end": {"line": line + 1, "character": 0}}
        actions = e.ask("textDocument/codeAction", {"textDocument": doc, "range": span, "context": {"diagnostics": []}})
        assert len(actions) == 1, (bad, e.marks, actions)
        edit, = actions[0]["edit"]["changes"][main.as_uri()]
        lines = bad.splitlines(True)
        start, end = edit["range"]["start"], edit["range"]["end"]
        row = start["line"]
        assert end["line"] == row
        lines[row] = lines[row][:start["character"]] + edit["newText"] + lines[row][end["character"]:]
        assert "".join(lines) == good, (lines, edit)
        assert not e.change(main, good)[0], good
    e.ask("shutdown", None)
    e.tell("exit", None)
    assert e.p.wait(5) == 0

# The inlay belongs to a different document from the one that changes.
with tempfile.TemporaryDirectory() as folder:
    root = pathlib.Path(folder).resolve()
    code, tests = [root / f"{n}.{ext}" for n in ("code", "tests")]
    code.write_text("function score(): int { return 1 }\n")
    tests.write_text('test("score", () => { expect(score() == 1) })\n')
    e = Editor(compiler, root, {"workspace": {"inlayHint": {"refreshSupport": True}}})
    call = at(code, 0, 11)
    for word in ("int", "string", "number", "boolean", "String", "sleep"):
        assert "error" in e.request("textDocument/rename", {**call, "newName": word}), word
    # A program may supply its own list operation.
    assert e.ask("textDocument/rename", {**call, "newName": "sortBy"})["changes"]
    req = {"textDocument": {"uri": tests.as_uri()}, "range": {"start": {"line": 0, "character": 0}, "end": {"line": 1, "character": 0}}}
    assert e.ask("textDocument/inlayHint", req)[0]["label"] == "passed"
    before = e.refreshes
    e.tell("textDocument/didOpen", {"textDocument": {"uri": code.as_uri(), "text": code.read_text().replace("1", "2"), "version": 1}})
    assert e.ask("textDocument/hover", at(code, 0, 11)) is not None
    assert e.refreshes == before + 1
    assert e.ask("textDocument/inlayHint", req)[0]["label"] == "failed"
    e.ask("shutdown", None)
    e.tell("exit", None)
    assert e.p.wait(5) == 0

# An occurrence in a generic body may refer to two distinct records. A
# one-record rename must never silently break the other instantiation.
with tempfile.TemporaryDirectory() as folder:
    root = pathlib.Path(folder).resolve()
    main = root / f"main.{ext}"
    single = """type Unit = { hp: int }
type Wall = { hp: int }
function health<T extends { hp: int }>(x: T): int { return x.hp }
function readUnit(u: Unit): int { return health(u) }
"""
    both = single + "function readWall(w: Wall): int { return health(w) }\n"
    main.write_text(both)
    e = Editor(compiler, root)
    use = at(main, 2, single.splitlines()[2].rindex("hp"))
    targets = e.ask("textDocument/definition", use)
    assert not any(e.marks.values()), e.marks
    assert targets and sorted(t["range"]["start"]["line"] for t in targets) == [0, 1], targets
    for line in (0, 1):
        field = at(main, line, 15)
        refs = e.ask("textDocument/references", {**field, "context": {"includeDeclaration": False}})
        assert len(refs) == 2, refs
        assert "error" in e.request("textDocument/rename", {**field, "newName": "life"})
    e.tell("textDocument/didOpen", {"textDocument": {"uri": main.as_uri(), "text": single, "version": 1}})
    change = e.ask("textDocument/rename", {**use, "newName": "life"})
    assert [line for line, *_ in edits(change, main)] == [0, 2, 2], change
    lines = single.splitlines(True)
    for i, start, end, text in reversed(edits(change, main)):
        lines[i] = lines[i][:start] + text + lines[i][end:]
    e.tell("textDocument/didChange", {"textDocument": {"uri": main.as_uri()}, "contentChanges": [{"text": "".join(lines)}]})
    assert "life: int" in e.ask("textDocument/hover", at(main, 0, 15))["contents"]["value"]
    assert not any(e.marks.values()), e.marks
    e.ask("shutdown", None)
    e.tell("exit", None)
    assert e.p.wait(5) == 0

# Two inferred declarations with the same name and line still have distinct types.
with tempfile.TemporaryDirectory() as folder:
    root = pathlib.Path(folder).resolve()
    main = root / f"main.{ext}"
    source = 'function f(): int { const x = 1; if (true) { const x = "hi"; expect(x == "hi") } return x }'
    main.write_text(source)
    e = Editor(compiler, root)
    for i, ty in [(source.rindex("x"), "int"), (source.index('x =='), "string")]:
        hover = e.ask("textDocument/hover", at(main, 0, i))
        assert not any(e.marks.values()), e.marks
        assert f"x: {ty}" in hover["contents"]["value"], hover
    e.ask("shutdown", None)
    e.tell("exit", None)
    assert e.p.wait(5) == 0
