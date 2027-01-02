"""Time complete editor requests, including JSON and pipes. Run with COMPILER [ROUNDS] [--shared]."""
import pathlib, statistics, subprocess, sys, tempfile, time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[1] / "tests"))
from lsp import Editor

import conditions

compiler = pathlib.Path(sys.argv[1]).resolve()
shared = "--shared" in sys.argv[2:]
args = [a for a in sys.argv[2:] if a != "--shared"]
conditions.show({"Koob": conditions.all_threads()}, sys.argv[1])
rounds = int(args[0]) if args else 20
if rounds < 2:
    sys.exit("Pass at least two rounds to measure a percentile")

# A thousand lines per file. A change to the first file reaches one test.
RULE = """function damage{}(power: int, armor: int): int {{
  let hit = power - armor
  if (hit < 0) hit = 0
  if (power > 10) {{
    hit += 2
  }} else {{
    hit += 1
  }}
  return hit
}}
"""
GAME = """type Unit = { hp: int }
function attack(ref unit: Unit) {
  const damage = damage1(7, 2)
  unit.hp -= damage
}
test("attack", () => {
  let unit: Unit = { hp: 20 }
  attack(unit)
  expect(unit.hp == 14)
})
"""


def bench(root, lines):
    # Reach across the directory, to the last file for multi-file projects.
    target = "damage" + str(lines // 10 - 1)
    game = GAME.replace("damage1", target)
    for i in range(0, lines // 10, 100):
        src = "".join(RULE.format(j) if j else game for j in range(i, i + 100))
        if i and shared:
            # Every file calls a function in the edited file. The change
            # itself is still in attack, so the expected result is identical.
            src = src.replace("power - armor", "damage1(power, armor)", 1)
        assert len(src.splitlines()) == 1000
        (root / f"chunk{i}.{compiler.stem}").write_text(src)
    main = root / f"chunk0.{compiler.stem}"
    text = main.read_text()
    doc = {"textDocument": {"uri": main.as_uri()}}
    where = {**doc, "position": {"line": 2, "character": 18}}
    span = {**doc, "range": {"start": {"line": 0, "character": 0}, "end": {"line": 10, "character": 0}}}
    e = Editor(compiler, root)
    times = {}
    def record(key, start):
        times.setdefault(key, []).append((time.perf_counter() - start) * 1000)
    def ask(key, params):
        start = time.perf_counter()
        reply = e.ask(f"textDocument/{key}", params)
        record(key, start)
        return reply

    start = time.perf_counter()
    e.tell("textDocument/didOpen", {"textDocument": {**doc["textDocument"], "text": text, "version": 1}})
    assert e.ask("textDocument/definition", where) and not any(e.marks.values()), e.marks
    first = (time.perf_counter() - start) * 1000
    assert e.ask("textDocument/inlayHint", span)[0]["label"] == "passed" and not any(e.marks.values()), e.marks
    print(f"{lines:7} lines   open + first definition {first:.1f} ms   full check + test {(time.perf_counter() - start) * 1000:.1f} ms", flush=True)
    for i in range(rounds):
        assert ask("definition", where)
        assert target in ask("hover", where)["contents"]["value"]
        if e.capabilities.get("referencesProvider"):
            assert len(ask("references", {**where, "context": {"includeDeclaration": True}})) == 2
            assert ask("rename", {**where, "newName": "hitPoints"})["changes"]
        if e.capabilities.get("inlayHintProvider"):
            assert ask("inlayHint", span)[0]["label"] == "passed"
        for name, change, expected in [("typo", text.replace(target + "(", "damagf" + target[6:] + "(", 1), target),
                                       ("failed test", text.replace("7, 2", f"{8+i}, 2", 1), "failed"),
                                       ("restored", text, "")]:
            marks, elapsed = e.change(main, change)
            times.setdefault(name, []).append(elapsed)
            assert (len(marks) == 1 and expected in marks[0][1]) if expected else not marks, marks
            if name == "typo" and e.capabilities.get("codeActionProvider"):
                assert ask("codeAction", {**span, "context": {"diagnostics": []}})
    e.ask("shutdown", None)
    e.tell("exit", None)
    assert e.p.wait(5) == 0
    report(times)


def report(times):
    for key, samples in times.items():
        print(f"{key:15} median {statistics.median(samples):7.2f}   p95 {statistics.quantiles(samples, n=20, method='inclusive')[18]:7.2f} ms", flush=True)


def starter():
    """Measure the whole first command, then change the actual game rule."""
    times = {"new": [], "open + results": [], "failed test": [], "restored": []}
    for i in range(rounds):
        with tempfile.TemporaryDirectory() as folder:
            start = time.perf_counter()
            out = subprocess.run([compiler, "new"], cwd=folder, stdin=subprocess.DEVNULL,
                                 capture_output=True, text=True, timeout=15, check=True)
            times["new"].append((time.perf_counter() - start) * 1000)
            assert "0 failed, 2 passed" in out.stdout and "#####.." in out.stdout
            root = pathlib.Path(folder).resolve() / "game"
            main = root / f"main.{compiler.stem}"
            source = main.read_text()
            e = Editor(compiler, root)
            doc = {"uri": main.as_uri()}
            span = {"start": {"line": 0, "character": 0}, "end": {"line": len(source.splitlines()), "character": 0}}
            start = time.perf_counter()
            e.tell("textDocument/didOpen", {"textDocument": {**doc, "text": source, "version": 1}})
            hints = e.ask("textDocument/inlayHint", {"textDocument": doc, "range": span})
            times["open + results"].append((time.perf_counter() - start) * 1000)
            assert [h["label"] for h in hints] == ["passed", "passed"]
            changed = source.replace("w.moves++", f"w.moves += {i + 2}")
            assert changed != source
            marks, elapsed = e.change(main, changed)
            assert len(marks) == 1 and "failed" in marks[0][1], marks
            times["failed test"].append(elapsed)
            marks, elapsed = e.change(main, source)
            assert not marks
            times["restored"].append(elapsed)
            e.ask("shutdown", None)
            e.tell("exit", None)
            assert e.p.wait(5) == 0
    print("Starter puzzle")
    report(times)


if shared:
    print("Every file calls a shared rule")
else:
    starter()
for size in (1000, 20000, 200000):
    with tempfile.TemporaryDirectory() as folder:
        bench(pathlib.Path(folder).resolve(), size)
