"""Compare stable sorts and edits to nested lists with Python.

usage: fuzz_collections.py COMPILER SEED SECONDS"""
import json, os, pathlib, random, subprocess, sys, tempfile
from enough import Enough

compiler, seed, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
rng = random.Random(seed)

# NaNs go last. Both zeros have the same key, but their signs survive sorting.
numbers = ["0 / 0", "1 / 0", "-1 / 0", "-0.0", "0.0", "1.5", "-1.5", "16777216.0", "16777217.0"]
texts = ["", "a", "é", "abcdefgh", "abcdefghZ", "abcdefghé", "abcdefgha", "ab", "😀"]
source = """
type Label = { chosen: boolean, xs: int[], n: int }
type Row = { key: number, text: string, items: int[] }
enum Entry { Item(int[]) }
function id(e: Entry): int { return match (e) { Item(xs) => xs[0] } }
function show(rows: Row[]): string { return rows.map(r => String(r.items[0])).join() }
function sign(x: number): string {
  if (x != x) return "n"
  if (x == 0) return 1 / x < 0 ? "-" : "+"
  return String(int(x))
}
function main() uses Console {
  const keys: number[] = [NUMBERS]
  const names = TEXTS
  for (const line of readInput().lines()) {
    let rows: Row[] = []
    const data = line.words().map(word => parseInt(word))
    for (const k of data.slice(3)) {
      rows.push({ key: keys[k], text: names[k], items: [rows.length] })
    }
    let a: Label[] = []
    let b: Label[] = []
    for (const row of rows) {
      const i = row.items[0]
      a.push({ chosen: i % 2 == 0, xs: [i, i + 1], n: i })
      b.push({ chosen: i % 2 == 0, xs: [i, i + 1], n: i })
    }
    console.log(a == b)
    const at = data[2]
    if (at >= 0 && at < rows.length) {
      if (at % 3 == 0) b[at].chosen = !b[at].chosen
      else if (at % 3 == 1) b[at].xs[1]++
      else b[at].n++
    }
    console.log(a == b)
    // Keep a snapshot across conditional pushes, including growth with room left
    // in the previous allocation. An item can itself be shared with the input.
    let queue: Row[] = []
    let snapshot: Row[] = []
    for (const row of rows) {
      const i = row.items[0]
      if (i == (rows.length >> 1)) snapshot = queue
      if (data[i + 3] != 0) queue.push(row)
      if (data[i + 3] == 1) queue.pop()
    }
    if (queue.length > 0) queue[0].items[0] = -3
    console.log(show(snapshot))
    console.log(show(queue))
    let byKey = rows.sortBy(r => r.key)
    const byText = rows.sortBy(r => r.text)
    const byBoth = byText.sortBy(r => r.key)
    console.log(show(byKey))
    console.log(show(byText))
    console.log(show(byBoth))
    console.log(rows.map(r => r.key).sort().map(sign).join())
    let m: Record<int, Entry[]> = { 2: byBoth.map(r => Entry.Item(r.items)) }
    m[1] = m[2]
    const old = Object.values(m)
    m[1].splice(data[0], data[1], Entry.Item([-1]), Entry.Item([-2]))
    for (const k of Object.keys(m)) if (k != 1) delete m[k]
    if (rows.length > 0) {
      byKey[0].items[0] = -1
      rows.at(-1).items[0] = -2
    }
    console.log(show(byKey))
    console.log(show(byBoth))
    console.log(show(rows))
    console.log(m[1].map(e => String(id(e))).join())
    const needle = Entry.Item([data[2]])
    console.log(m[1].indexOf(needle), m[1].includes(needle), old[0] == old[1])
    console.log(old[0].map(e => String(id(e))).join())
  }
}
""".replace("NUMBERS", ", ".join(numbers))


def program(single):
    # Ranks in the order above, with the last two tied at 32 bits.
    ranks = [7, 6, 0, 2, 2, 3, 1, 4, 4 if single else 5]
    signs = ["n", str(2**63 - 1), str(-2**63), "-", "+", "1", "-1", "16777216", "16777216" if single else "16777217"]
    names = rng.sample(texts, len(texts))
    lines, want = [], []
    # Either side of a merge run and of the switch to radix sort.
    for n in [0, 1, 2, 15, 16, 17, 255, 256, 257, 1025, rng.randrange(3, 800)]:
        keys = rng.choices(range(len(numbers)), k=n)
        start = rng.choice([-n-1, -1, 0, n, n+1, rng.randint(-n, n)])
        count = rng.choice([-1, 0, 1, 2, n+1])
        needle = rng.choice([-2, -1, rng.randint(0, n)])
        lines.append(" ".join(map(str, [start, count, needle, *keys])))
        want.extend(["true", "false" if 0 <= needle < n else "true"])
        ids = list(range(n))
        queue = [i for i in ids if keys[i] > 1]
        want.append(",".join(str(i) for i in queue if i < n // 2))
        if queue:
            queue[0] = -3
        want.append(",".join(map(str, queue)))
        by_key = sorted(ids, key=lambda i: ranks[keys[i]])
        by_text = sorted(ids, key=lambda i: names[keys[i]])
        both = sorted(ids, key=lambda i: (ranks[keys[i]], names[keys[i]]))
        signed = [signs[keys[i]] for i in by_key]
        changed, original = by_key[:], ids[:]
        if n:
            changed[0], original[-1] = -1, -2
        edited = both[:]
        at = max(0, n + start) if start < 0 else min(n, start)
        edited[at:at + max(0, count)] = [-1, -2]
        for order in [by_key, by_text, both, signed, changed, both, original, edited]:
            want.append(",".join(map(str, order)))
        found = needle in edited
        want.append(f"{edited.index(needle) if found else -1} {str(found).lower()} true")
        want.append(",".join(map(str, both)))
    code = source.replace("TEXTS", json.dumps(names, ensure_ascii=False))
    return ("const FLOAT_BITS = 32\n" if single else "") + code, "\n".join(lines) + "\n", "\n".join(want) + "\n"


def run(*cmd, data="", **env):
    try:
        p = subprocess.run(cmd, env={**os.environ, **env}, input=data, capture_output=True, text=True, timeout=20)
    except subprocess.TimeoutExpired:
        return "timeout after 20 seconds"
    return p.stdout + (f"exit {p.returncode}: {p.stderr}" if p.returncode or p.stderr else "")


count = built = 0
enough = Enough(seconds, programs=2, built=2)
with tempfile.TemporaryDirectory() as d:
    path = pathlib.Path(d, "p." + pathlib.Path(compiler).name)
    exe = pathlib.Path(d, "p.out")
    while enough.more(programs=count, built=built):
        code, data, want = program(count % 2 == 1)
        path.write_text(code)
        got = {"run": run(compiler, "run", path, data=data), "plain": run(compiler, "run", path, data=data, SKIP_OPTIMIZER="1")}
        if count % 20 < 2:
            got["build"] = run(compiler, "build", path, "-o", exe) or run(exe, data=data)
            built += 1
        for how, text in got.items():
            if text != want:
                keep = pathlib.Path(tempfile.mkdtemp(prefix="lang-collections-"))
                for name, value in [(path.name, code), ("input.txt", data), ("want.txt", want), ("got.txt", text)]:
                    (keep / name).write_text(value)
                sys.exit(f"seed {seed}, program {count}: {how} is wrong. Kept in {keep}")
        count += 1
print(f"seed {seed}: {count} programs, {built} built, all as expected {enough}")
