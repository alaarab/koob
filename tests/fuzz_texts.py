"""Compare operations on UTF-8 texts with Python, including positions between bytes of one character.

usage: fuzz_texts.py COMPILER SEED SECONDS"""
import os, pathlib, random, subprocess, sys, tempfile
from enough import Enough

compiler, seed, seconds = pathlib.Path(sys.argv[1]).resolve(), int(sys.argv[2]), float(sys.argv[3])
rng = random.Random(seed)
CODE = r'''
function main() uses Console {
  for (const row of readInput().split("\x1e")) {
    const parts = row.split("\x1f")
    let s = parts[0]
    const by = parts[1]
    const i = parseInt(parts[2])
    const j = parseInt(parts[3])
    console.log(s.charAt(i), s.slice(i, j), s.slice(i, j) == by, s.indexOf(by, i))
    console.log(s.startsWith(by), s.endsWith(by), s.includes(by), s.replace(by, "☀"))
    console.log(s.split(by).join("☀"), s.split("").sort().join(""))
    if (by != "") console.log(s.replaceAll(by, "☀"))
    let old: Record<string, string> = {}
    for (const c of s) {
      old[c] = s
      s += c
    }
    console.log(s, Object.keys(old).join(""), Object.values(old).join("|"))
  }
}
'''


def cut(b, i):
    """A slice takes characters whose first byte is in the range."""
    i = slice(i, None).indices(len(b))[0]
    while i < len(b) and b[i] & 192 == 128:
        i += 1
    return i


def answer(s, by, i, j):
    b, needle = s.encode(), by.encode()
    char = b[i:cut(b, i + 1)].decode() if 0 <= i < len(b) and cut(b, i) == i else ""
    part = b[cut(b, i):cut(b, j)].decode()
    at = b.find(needle, min(len(b), max(0, i)))
    yield char, part, part == by, at
    yield s.startswith(by), s.endswith(by), by in s, s.replace(by, "☀", 1)
    yield "☀".join(s.split(by) if by else s), "".join(sorted(s))
    if by:
        yield s.replace(by, "☀"),
    old = {}
    for c in s:
        old[c] = s
        s += c
    yield s, "".join(sorted(old)), "|".join(old[k] for k in sorted(old))


def cases():
    def text(n):
        # On Windows the end of a line in the input is one character for a program, so there is no \r in front of a \n.
        return "".join(rng.choices("aaabZé☀😀\0\t\n" if sys.platform == "win32" else "aaabZé☀😀\0\r\n", k=n))

    for _ in range(100):
        s, by = text(rng.randrange(24)), text(rng.randrange(8))
        yield s, by, rng.randrange(-30, 40), rng.randrange(-30, 40)
        i = rng.randrange(len(s) + 1)
        yield s, s[i:i + rng.randrange(9)], len(s[:i].encode()), 2**63 - 1
        # Above 16 bytes the search changes. The next match can overlap the first.
        by = text(rng.randrange(1, 7)) * 17
        yield by[1:] + by, by, rng.randrange(5), -2**63


def run(*cmd, data=b"", plain=False):
    env = dict(os.environ)
    if plain:
        env["SKIP_OPTIMIZER"] = "1"
    out = subprocess.run(cmd, input=data, stdout=subprocess.PIPE, timeout=20, check=True, env=env).stdout
    # What a program prints there has the line ends of Windows.
    return out.replace(b"\r\n", b"\n") if sys.platform == "win32" else out


enough = Enough(seconds, cases=600, built=1)
count = built = 0
with tempfile.TemporaryDirectory() as d:
    source, exe = pathlib.Path(d, "main." + compiler.stem), pathlib.Path(d, "out")
    source.write_text(CODE)
    for batch in range(100000):
        if not enough.more(cases=count, built=built):
            break
        rows = list(cases())
        data = "\x1e".join("\x1f".join(map(str, row)) for row in rows).encode()
        want = ["".join(" ".join(str(x).lower() if isinstance(x, bool) else str(x) for x in line) + "\n"
                        for line in answer(*row)).encode() for row in rows]
        if not built:
            run(compiler, "build", source, "-o", exe)
            built += 1
        for how in ("run", "plain", "built"):
            cmd = [exe] if how == "built" else [compiler, "run", source]
            got = run(*cmd, data=data, plain=how == "plain")
            at = 0
            for row, expected in zip(rows, want):
                if not got.startswith(expected, at):
                    sys.exit(f"seed {seed}, {how}, {row!r}: wanted {expected!r}, got {got[at:at + len(expected)]!r}")
                at += len(expected)
            assert at == len(got), got[at:at + 100]
        count += len(rows)
    else:
        sys.exit("too many batches")
print(f"seed {seed}: {count} cases as in Python {enough}")
