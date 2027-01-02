"""Random loops that make a list in each round, fill it and add it to a list of lists. An executable and `run` can make all of them
before the loop, if nothing else touches them and they are equally long. Each program has to do the same as without the optimizer.

usage: fuzz_made_first.py COMPILER SEED [SECONDS]"""
import os, pathlib, random, shutil, subprocess, sys, tempfile
from enough import Enough

compiler, seed = sys.argv[1], int(sys.argv[2])
seconds = float(sys.argv[3]) if len(sys.argv) > 3 else 10
rnd = random.Random(seed)
name = pathlib.Path(compiler).name
# Finds lists that are freed twice, or never.
FLAGS = "-fsanitize=address,undefined -fno-sanitize-recover=undefined -fno-sanitize=alignment,shift,signed-integer-overflow,function -DCHECK_MEMORY -g -O0"


def table(k):
    """One function. Most have at most one thing that makes them different from the plain case."""
    odd = rnd.choice([None] * 3 + ["width", "start", "before", "inside", "push", "after", "later", "row", "rows", "value", "two"])
    pick = lambda what, usual, many: rnd.choice(many) if odd == what else usual
    kind, item = rnd.choice([("int", "{}"), ("int", "{}"), ("number", "({}) * 0.5"), ("boolean", "({}) % 3 == 0"), ("P", "{{ x: {}, y: 0.5, z: i }}")])
    value = pick("value", rnd.choice(["i * 7 + j", "(i * j) % 11", "a[(i + j) % a.length][j % 2]", "i - j"]), ["100 % (i * 5 + j - 23)", "a[i][j]", "a[j][0]", "i * j * 1_000_000_007 * 1_000_003"])
    width = pick("width", rnd.choice(["w", "w", "5", "a.length"]), ["i", "i % 4", "rows.length", "w - 9", "0", "w + i % 2"])
    first = pick("start", "0", ["1", "i", "2"])
    row = pick("row", "[]", ["some", "old"])
    rows = pick("rows", rnd.choice(["[]", "[]", "[old, old]"]), ["all", "[...all]"])
    before = pick("before", "", ["if (i % 4 == 1) continue", "rows.push([])", "t += rows.length", "if (i == 3) break"])
    inside = pick("inside", "", ["if (j % 3 == 1) continue", "if (j == 3) break", "t += row.length", "t += rows.length", "t += j"])
    after = pick("after", "", ["t += row.length", "kept = row", "if (row.length > 1) row[1] = row[0]", "if (i % 3 == 0) continue", "row.pop()"])
    later = pick("later", "", ["rows.push(row)", "t += row.length", "if (rows[0].length > 0) rows[0][0] = rows[i % rows.length][0]", "kept = row", "t += rows.length"])
    push = f"row.push({item.format(value)})"
    push = pick("push", push, [f"if (j % 2 == 0) {push}", f"{push}\n      {push}", f"{push}\n      t += row.length"])
    two = "let more: int[] = [i, 2]\n    t += more[i % 2]" if odd == "two" else ""
    change = {"int": "+= 1", "number": "+= 0.25", "boolean": "= true", "P": ".x += 2"}[kind]
    # What a round does with its row once it is full.
    of = lambda what: f"{item.format(what)}" if kind != "P" else what
    place = f"row[k]{'.x' if kind == 'P' else ''}"
    add = {"int": "+=", "number": "+=", "boolean": "=", "P": "+="}[kind]
    most = rnd.choice([width, width, "row.length", "row.length", "w", "5"])
    worth = rnd.choice(["i + k", "a[(i + k) % a.length][k % 2]", "k * 3 - i", "(i * k) % 7"] * 2 + ["100 % (i * 3 + k - 20)", "a[i][k]", "rows.length", "rows[i - 2].length"])
    other = {"int": f"row[(k + 1) % row.length] = {place}", "number": f"row[(k + 1) % row.length] = {place}", "boolean": f"{place} = !{place}", "P": f"row[(k + 1) % row.length].z = {place}"}[kind]
    one = f"for (let k = 0; k < {most}; k++) {place} {add} {of(worth)}"
    filled = rnd.choice([""] * 10 + [one, one, f"for (let q = 0; q < 3; q++) {{ {one} }}", f"for (let k = 0; k < {most}; k++) {{ {other} }}", f"{one}\n    {one.replace('let k = 0', 'let k = 1')}",
        f"if (i % 3 == 1) {{ {one} }}", f"const k = {rnd.choice(['0', 'i % 5', 'w - 1'])}\n    {place} {add} {of('i + 9')}", f"{one}\n    for (const v of row) t += {{see}}",
        f"for (let k = 0; k < {most}; k++) if (k % 2 == i % 2) {place} {add} {of(worth)}", f"{one}\n    if (i > 2) row[0] = rows[i - 1][0]", f"{one}\n    kept = row\n    {one}"])
    see = {"int": "v % 1009", "number": "Math.floor(v * 4) % 1009", "boolean": "(v ? 2 : 1)", "P": "(v.x + v.z) % 1009"}[kind]
    filled = filled.replace("{see}", see)
    return f"""function f{k}(n: int, w: int, a: int[][]): int {{
  let t = 0
  const some: {kind}[] = [{', '.join([item.format('i + 3').replace('i', '1')] * 2)}]
  const old: {kind}[] = []
  let kept = some
  const all: {kind}[][] = [some, old, some]
  let rows: {kind}[][] = {rows}
  const was = rows
  for (let i = {rnd.choice(['0', '0', '2', '5'])}; i < n; i++) {{
    {before}
    {two}
    let row: {kind}[] = {row}
    for (let j = {first}; j < {width}; j++) {{
      {inside}
      {push}
    }}
    {filled and "// Changes its row."}
    {filled}
    {after}
    rows.push(row)
    {later}
  }}
  for (let again = 0; again < 2; again++) {{
    for (const r of rows) {{ t = (t * 3 + r.length) % 1_000_003; for (const v of r) t = (t * 5 + {see}) % 1_000_003 }}
    // Each row has to be a list of its own, with room for what comes.
    for (let i = 0; i < rows.length; i += 2) if (rows[i].length > 0) {{ rows[i][0]{'' if kind == 'P' else ' '}{change}; rows[i].push(rows[0][0]) }}
  }}
  return t + was.length * 7 + kept.length + all.length + all[0].length
}}"""


enough = Enough(seconds, programs=20, made_first=8, changed=4)
count = moved = changed = failed = checked = skipped = 0
with tempfile.TemporaryDirectory() as d:
    path = pathlib.Path(d) / f"p.{name}"

    def run(*cmd, **env):
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=90, env={**os.environ, **env})
        return r.returncode, r.stdout, r.stderr
    sanitize = pathlib.Path(d) / "bin"
    if shutil.which("clang"):
        sanitize.mkdir()
        (sanitize / "clang").write_text(f'#!/bin/sh\nexec {shutil.which("clang")} "$@" {FLAGS}\n')
        (sanitize / "clang").chmod(0o755)
    while enough.more(programs=count, made_first=moved, changed=changed):
        text = "type P = { x: int, y: number, z: int }\n" + table(0) + "\nfunction main() uses Console {\n  const a = [[1, 2], [3, 4], [5, 6], [7, 8], [9, 10], [11, 12], [13, 14]]\n"
        for _ in range(3):
            text += f"  console.log(f0({rnd.choice([0, 1, 3, 7, 7, 30])}, {rnd.choice([0, 1, 2, 6, 6, 17])}, a))\n"
        text += "}\n"
        path.write_text(text)
        want = run(compiler, "run", path, SKIP_OPTIMIZER="1")
        if "1 error" in want[2] or " errors\n" in want[2]:
            skipped += 1
            assert skipped < 20 + count, f"too many programs that don't compile, such as\n{text}{want[2]}"
            continue
        got = {"one core": run(compiler, "run", path, MAX_CORES="1"), "shared": run(compiler, "run", path, MAX_CORES="4", SHARE_ALL="1"),
               "backwards": run(compiler, "run", path, SHARE_ALL=f"backwards{count}", MAX_CORES="4")}
        if sanitize.exists() and count % 6 == 0:
            log = run(compiler, "build", path, "-o", f"{d}/checked", SHARE_ALL="1", PATH=f"{sanitize}:{os.environ['PATH']}")
            assert log[0] == 0, (text, log)
            got["built"] = run(f"{d}/checked", MAX_CORES="4", SHARE_ALL="1")
            got["built, backwards"] = run(f"{d}/checked", MAX_CORES="4", SHARE_ALL=f"backwards{count}")
            checked += 1
        for how, r in got.items():
            a, b = [(x[0], x[1], x[2].split("\n")[0].split(": ")[-1].split(",")[0]) for x in (want, r)]
            if a != b:
                keep = pathlib.Path(tempfile.gettempdir()) / f"fuzz_made_first_{seed}_{count}.{name}"
                keep.write_text(text)
                sys.exit(f"{how} differs for {keep}\n{text}\n{str(want)[:500]}\n{str(r)[:900]}")
        first = "MulWrap" in run(compiler, "run", path, SHOW_CODE="1", SHARE_ALL="1")[2]
        moved += first
        changed += first and "// Changes its row." in text
        failed += want[0] != 0
        count += 1
print(f"seed {seed}: {count} programs did the same, {moved} with lists that are made first, and {changed} of those change them. {failed} stopped with a failure, {checked} were built with memory checks {enough}")
