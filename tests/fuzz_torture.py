"""Compare generated programs with Python, then check the same state in WebAssembly.

Usage: python3 tests/fuzz_torture.py COMPILER SEED [COUNT]
"""
import os, pathlib, random, subprocess, sys, tempfile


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


def program(rng):
    parts = [rows(rng), wide(rng), recursion(rng)]
    source = "\n".join(code for code, _ in parts) + """
function start(): string { return [tables(), boxes(), trees()].join("|") }
function update(s: string, input: Input, dt: number): string { return s }
function draw(s: string) uses Console { console.log(s) }
function main() uses Console {
  const result = start()
  draw(result)
  console.log(hash(result))
}
"""
    return source, "|".join(want for _, want in parts)


def run(*args, **env):
    p = subprocess.run(args, capture_output=True, text=True, timeout=45, env={**os.environ, **env})
    assert p.returncode == 0, (args, p.stdout, p.stderr)
    return p.stdout.splitlines()


def check(compiler, path, want):
    exe, web = path.parent / "built", path.parent / "web"
    live = run(compiler, "run", path, MAX_CORES="1")
    assert len(live) == 2 and live[0] == want, ("live", want, live)
    assert (got := run(compiler, "run", path, SKIP_OPTIMIZER="1")) == live, ("plain", live, got)
    run(compiler, "build", path, "-o", exe)
    assert (got := run(exe)) == live, ("built", live, got)
    run(compiler, "web", path, "-o", web)
    browser = pathlib.Path(__file__).with_name("browser.mjs")
    assert (got := run("node", browser, web / "index.html", "0")) == live[1:], ("web", live, got)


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
    print(f"{count} programs starting at seed {seed} agree with Python and the web state hashes agree")
