"""Random programs with one loop that takes nearly all the time, and others that run a few times: whether `run --profile` puts the
time on the lines of that loop. usage: fuzz_profile.py COMPILER [SEED] [SECONDS]"""
import os, pathlib, random, re, subprocess, sys, tempfile
from enough import Enough

if sys.platform == "win32":
    print("profiling unavailable on Windows")
    sys.exit(0)
compiler = str(pathlib.Path(sys.argv[1]).resolve())
seed = int(sys.argv[2]) if len(sys.argv) > 2 else random.randrange(10**6)
seconds = float(sys.argv[3]) if len(sys.argv) > 3 else 20
rnd = random.Random(seed)
ext = pathlib.Path(compiler).stem

# What the loop does: the variable that it needs, a line, and about how many thousand rounds take a tenth of a second.
LIST = "let {v}: int[] = []; for (let q = 0; q < %d; q++) {v}.push(q)"
WORK = [
    (LIST % 3000, "{v}[i % 9] = i; const c{v} = {v}; {v}[i % 7] = c{v}[i % 5] + 1", 60),
    (LIST % 300, "x = (x + {v}.sum(y => y * i % 7)) % 1000003", 60),
    (LIST % 200, "{v} = {v}.map(y => (y + i) % 1009)", 100),
    (LIST % 200, "{v} = [...{v}.slice(1), i % 100]", 200),
    (LIST % 60, "{v}.sort((a, b) => (a * 7 + i) % 61 - (b * 7 + i) % 61)", 20),
    ("let {v}: int[] = []", "{v}.push(i); if ({v}.length > 99) {v} = []", 5000),
    ("let {v}: int[] = [1, 2, 3, 4]", "{v}[i % 4] = {v}[(i + 1) % 4] + i % 5", 12000),
    ('let {v} = "abc"', '{v} = {v} + "d"; if ({v}.length > 50) {v} = "abc"', 3000),
    ('let {v} = "ab ab  ab"', "x += `${{i}}a${{x}}`.length + {v}.length", 700),
    ('let {v} = "ab ab  ab"', "x += words({v} + i).length", 250),
    ('let {v} = "ab,ab,,ab"', 'x += {v}.split(",").length + i % 2', 500),
    ('let {v} = "ab,ab,,ab"', 'x += {v}.replaceAll("a", `${{i % 10}}`).length', 200),
    ('let {v} = " ab "', "x += {v}.trim().toUpperCase().length + i % 2", 900),
    ('let {v}: Record<string, int> = {{ "a": 1, "b": 2 }}', '{v}[i % 2 == 0 ? "a" : "b"] = i', 3000),
    ('let {v}: Record<int, int> = {{ 1: 1 }}', "{v}[i % 50] = ({v}[(i + 1) % 50] ?? 0) + 1", 1500),
    ("let {v} = 1.5", "{v} = Math.sqrt(Math.sqrt({v} + 1.0) + i % 3)", 4000),
    ("let {v} = 1.5", "{v} = Math.sin({v} + i)", 2500),
    ("let {v} = 1", "{v} = (({v} * 31 + i) % 1000003 * 37 + 1) % 1000033", 8000),
    ("let {v} = 1", "{v} = twist({v}, i)", 5000),
]


def program():
    """The source, the lines that take the time, and the rounds of the hot loop."""
    lines, hot = [], set()
    def add(s, is_hot=False):
        lines.append(s)
        if is_hot:
            hot.add(len(lines))
    picked = rnd.sample(WORK, rnd.randrange(2, 5))
    which = rnd.randrange(len(picked))
    split = rnd.random() < 0.6
    names = [f"v{k}" for k in range(len(picked))]
    twist = picked[which][1].startswith("{v} = twist")
    add("function twist(x: int, i: int): int {", twist)
    add("  const y = (x * 31 + i) % 1000003", twist)
    add("  return (y * 37 + 1) % 1000033", twist)
    add("}")
    # Small functions get copied into `main`, those with several loops often don't.
    parts = [[k] for k in range(len(picked))] if split else [list(range(len(picked)))]
    for n, part in enumerate(parts):
        add(f"function part{n}(cold: int, n: int): int {{")
        add("  let x = 1")
        for k in part:
            add("  " + picked[k][0].format(v=names[k]))
        for k in part:
            is_hot, stmt = k == which, picked[k][1].format(v=names[k])
            shape = rnd.randrange(3)
            many = "n" if is_hot else "cold"
            add(f"  for (let i = 0; i < {many}; i++) {{", is_hot)
            if shape == 1:
                add("    if (i % 1000 == 999) {", is_hot)
                add("      x++", is_hot)
                add("    } else {", is_hot)
            add(f"    {stmt}", is_hot)
            if shape == 1:
                add("    }", is_hot)
            if shape == 2:
                add("    x = (x + i) % 1000003", is_hot)
            add("  }", is_hot)
        for k in part:
            add(f"  console.log({names[k]})")
        add("  return x")
        add("}")
        lines[:] = [l.replace("): int {", "): int uses Console {") if l.startswith("function part") else l for l in lines]
    add("function main() uses Console {")
    add("  const n = parseInt(args()[0])")
    for n in range(len(parts)):
        add(f"  console.log(part{n}({rnd.randrange(3, 9)}, n))")
    add("}")
    return "\n".join(lines) + "\n", hot, picked[which][2] * 1000


def shares(path, n):
    """How many samples there are, and the share of each line, also as the caller of something in the library."""
    r = subprocess.run([compiler, "run", "--profile", path, str(n)], capture_output=True, text=True, timeout=120, env={**os.environ, "MAX_CORES": "1", "CHECK_PROFILE": "1"})
    assert r.returncode == 0, r.stderr + "\n" + path.read_text()
    count = int(re.search(r"([\d,]+) samples", r.stderr)[1].replace(",", ""))
    total = {}
    for row in r.stderr.splitlines()[1:]:
        for line, share in re.findall(r"line (\d+): ([\d.]+) %", row):
            total[int(line)] = total.get(int(line), 0) + float(share)
        if caller := re.search(r"called from .*:(\d+)$", row):
            total[int(caller[1])] = total.get(int(caller[1]), 0) + float(row.split()[0])
    return count, total, r.stderr


enough = Enough(seconds, programs=24)
count, all_hot = 0, 0
with tempfile.TemporaryDirectory() as d:
    path = pathlib.Path(d) / f"main.{ext}"
    while enough.more(programs=count):
        source, hot, rounds = program()
        path.write_text(source)
        # The time is that of the processor, so other programs don't count. Only the number of samples depends on the computer.
        n, total, report = shares(path, rounds)
        while n < 60:
            rounds *= 8 if n < 10 else 60 // n + 1
            n, total, report = shares(path, rounds)
        loop = sum(v for k, v in total.items() if k in hot)
        others = sum(v for k, v in total.items() if k not in hot)
        # All of the others together run less than a thousandth of it. A few of 60 samples can still be there, a quarter can't.
        if others > 25 or others > loop:
            sys.exit(f"seed {seed}, program {count}: the loop on lines {min(hot)} to {max(hot)} takes the time, but lines that run a few times have {others:.0f} %\n{report}\n{source}")
        count += 1
        all_hot += loop
# Some of the time is in the library or has no line, but not most of it.
assert all_hot / count > 50, f"seed {seed}: only {all_hot / count:.0f} % on the loops that take the time"
print(f"seed {seed}: {count} programs, with {all_hot / count:.0f} % of the time on the lines of the loop that takes it {enough}")
