"""Compare generated programs with Python, then check the same state in WebAssembly.

Usage: python3 tests/fuzz_torture.py COMPILER SEED [COUNT]
Set PLAYWRIGHT to the package folder to check the generated page in Chromium too.
"""
import json, os, pathlib, random, subprocess, sys, tempfile


def rows(rng):
    """Each update goes down through a list, a map and a list. Old rows stay readable."""
    keys = ["", "a", "aa", "é", "☀", "😀"]
    data = [{}, {}, {}]
    edits = []
    for _ in range(rng.randrange(12, 28)):
        i, j = rng.sample(range(len(data)), 2)
        if rng.randrange(4) == 0:
            edits.append(f"rows[{i}] = rows[{j}]")
            data[i] = {k: vs.copy() for k, vs in data[j].items()}
        k, x = rng.choice(keys), rng.randrange(100)
        edits.append(f'append(rows[{i}], "{k}", {x})')
        data[i].setdefault(k, []).append(x)
    code = """
function append(ref row: Record<string, int[]>, k: string, x: int) {
  if (!(k in row)) row[k] = []
  row[k].push(x)
}
function show(row: Record<string, int[]>): string {
  return Object.keys(row).map(k => k + "=" + row[k].map(x => String(x)).join()).join(";")
}
function tables(): string {
  let rows: Record<string, int[]>[] = [{}, {}, {}]
  """ + "\n  ".join(edits) + """
  return rows.map(r => show(r)).join(":")
}
"""
    want = ":".join(";".join(k + "=" + ",".join(map(str, row[k])) for k in sorted(row)) for row in data)
    return code, want


def wide(rng):
    """Copy a wide leaf, then write through a long chain of fields in just one copy."""
    width = rng.choice([65, 96, 127, 128, 129])
    depth = rng.randrange(8, 33)
    fields = ", ".join(f"x{i}: int" for i in range(width))
    values = [rng.randrange(1000) for _ in range(width)]
    init = ", ".join(f"x{i}: {v}" for i, v in enumerate(values))
    types = [f"type Box0 = {{ {fields} }}"]
    for i in range(depth):
        types.append(f"type Box{i + 1} = {{ child: Box{i} }}")
        init = "child: { " + init + " }"
    path = ".child" * depth
    i = rng.choice([0, 63, 64, width - 1, rng.randrange(width)])
    change = rng.randrange(1, 100)
    code = "\n".join(types) + f"""
function boxes(): string {{
  let box: Box{depth} = {{ {init} }}
  const old = box
  box{path}.x{i} += {change}
  return [old{path}.x{i}, box{path}.x{i}, box{path}.x{width - 1}].map(x => String(x)).join()
}}
"""
    before = values[i]
    values[i] += change
    return code, f"{before},{values[i]},{values[-1]}"


def recursion(rng):
    """Build a tree by descending into map values, then visit every node recursively."""
    paths = []
    tree = {}
    for _ in range(10):
        path = rng.choices(range(3), k=rng.choice([0, 1, 2, 5, 17, 64, 100]))
        paths.append(f"insert(root, {path}, 0)")
        node = tree
        for step in path:
            node = node.setdefault(step, {})
        node[-1] = node.get(-1, 0) + 1

    def score(t):
        return t.get(-1, 0) + sum((k + 1) * 17 + score(v) for k, v in t.items() if k >= 0)

    code = """
type Node = { n: int, kids: Record<int, Node> }
function insert(ref node: Node, path: int[], at: int) {
  if (at == path.length) { node.n++; return }
  const k = path[at]
  if (!(k in node.kids)) node.kids[k] = { n: 0, kids: {} }
  insert(node.kids[k], path, at + 1)
}
function score(node: Node): int {
  let total = node.n
  for (const k of Object.keys(node.kids)) total += (k + 1) * 17 + score(node.kids[k])
  return total
}
function trees(): string {
  let root: Node = { n: 0, kids: {} }
  """ + "\n  ".join(paths) + """
  return String(score(root))
}
"""
    return code, str(score(tree))


def texts(rng):
    """Exercise byte offsets around a repeated multibyte pattern and an unmatched tail."""
    unit = "".join(rng.choices("abé☀😀", k=6)) + "😀"
    n = rng.choice([4095, 4096, 4097, 8193])
    data = (unit * n + "☀!").encode()
    needle = (unit * rng.randrange(1, 5) + "☀!").encode()
    i = rng.randrange(len(data) // 2)
    j = rng.randrange(len(data) // 2, len(data))

    def cut(at):
        while at < len(data) and data[at] & 192 == 128:
            at += 1
        return at

    part = data[cut(i):cut(j)]
    digest = 0
    for byte in part:
        digest = (digest * 33 + byte) & 0xffffffff
    code = f"""
function strings(): string {{
  const s = "{unit}".repeat({n}) + "☀!"
  const part = s.slice({i}, {j})
  let digest = 0
  for (let k = 0; k < part.length; k++) digest = (digest * 33 + part.charCodeAt(k)) & 0xffffffff
  return [s.length, s.indexOf("{needle.decode()}", {i}), part.length, digest].map(x => String(x)).join()
}}
"""
    return code, f"{len(data)},{data.find(needle, i)},{len(part)},{digest}"


def extremes(rng, bits):
    """Quotients must not pass through floats. Conversions at both ends clamp."""
    low, high = -(1 << 63), (1 << 63) - 1
    calls, want = [], []
    for a in [low, low + 1, -1, 0, 1, high - 1, high, rng.randint(low, high)]:
        b = rng.choice([low, -65, -8, 2, 3, 64, 1 << rng.randrange(63), high])
        q = abs(a) // abs(b) * (-1 if (a < 0) != (b < 0) else 1)
        calls.append(f'divisions(parseInt("{a}"), {b})')
        want.extend([q, a // b, a - q * b, a % abs(b)])
    tiny, huge = ("1e-45", "3e38") if bits == 32 else ("5e-324", "1e308")
    calls.extend([f'String(int(parseFloat("{x}")))' for x in [huge, "-" + huge]])
    want.extend([high, low])
    calls.append(f'String(parseFloat("{tiny}") > 0.0)')
    code = """
function divisions(a: int, b: int): string {
  return [Math.trunc(a / b), Math.floor(a / b), a % b, remainder(a, b)].map(x => String(x)).join()
}
function limits(): string {
  return [""" + ",\n    ".join(calls) + """].join()
}
"""
    return code, ",".join(map(str, want)) + ",true"


def program(rng):
    parts = [rows(rng), wide(rng), recursion(rng)]
    bits = rng.choice([32, 64])
    parts.extend([texts(rng), extremes(rng, bits)])
    want = "|".join(answer for _, answer in parts)
    source = f"const FLOAT_BITS = {bits}\n" + "\n".join(code for code, _ in parts) + """
function start(): string { return [tables(), boxes(), trees(), strings(), limits()].join("|") }
function update(s: string, input: Input, dt: number): string {
  expect(s == EXPECTED)
  return s
}
function draw(s: string) uses Console { console.log(s) }
function main() uses Console {
  const result = start()
  draw(result)
  console.log(hash(result))
}
"""
    return source.replace("EXPECTED", json.dumps(want, ensure_ascii=False)), want


def run(*args, **env):
    p = subprocess.run(args, capture_output=True, text=True, timeout=45, env={**os.environ, **env})
    assert p.returncode == 0, (args, p.stdout, p.stderr)
    return p.stdout.splitlines()


def check(compiler, path, want):
    exe, web = path.parent / "built", path.parent / "web"
    live = run(compiler, "run", path, MAX_CORES="1")
    assert len(live) == 2 and live[0] == want, ("live", want, live)
    plain = run(compiler, "run", path, SKIP_OPTIMIZER="1")
    assert plain == live, ("plain", live, plain)
    run(compiler, "build", path, "-o", exe)
    built = run(exe)
    assert built == live, ("built", live, built)
    run(compiler, "web", path, "-o", web)
    browser = pathlib.Path(__file__).with_name("browser.mjs")
    # update checks the entire text against Python before draw and the final state hash.
    hashes = run("node", browser, web / "index.html", "1")
    assert hashes == [live[1], live[1]], ("web", live, hashes)
    if os.environ.get("PLAYWRIGHT"):
        page = run("node", browser.with_name("torture.cjs"), web / "index.html")
        assert page == live, ("chromium", live, page)


if __name__ == "__main__":
    compiler, seed = pathlib.Path(sys.argv[1]).resolve(), int(sys.argv[2])
    count = int(sys.argv[3]) if len(sys.argv) > 3 else 2
    with tempfile.TemporaryDirectory() as d:
        path = pathlib.Path(d) / ("state." + compiler.stem)
        for n in range(seed, seed + count):
            source, want = program(random.Random(n))
            path.write_text(source)
            try:
                check(compiler, path, want)
            except Exception:
                print(f"seed {n}", source, sep="\n")
                raise
    page = ", Chromium" if os.environ.get("PLAYWRIGHT") else ""
    print(f"{count} programs starting at seed {seed} agree across Python, live, built, Node WebAssembly{page}")
