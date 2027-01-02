"""Random lists of several sizes that grow in turns, between small ones and some that are freed. A list that grows may not touch
any other. What each one holds at the end is worked out here as well.

usage: fuzz_growth.py COMPILER SEED"""
import os, pathlib, random, shutil, subprocess, sys, tempfile

compiler, seed = sys.argv[1], int(sys.argv[2])
rnd = random.Random(seed)
PROGRAMS = 12
TYPES = {"int": "{}", "P": "{{ x: {}, y: 2, z: 3 }}", "int[]": "[{}]", "string": "`${{{}}}`"}


def program():
    kinds = [rnd.choice(list(TYPES)) for _ in range(6)]
    lists = [[] for _ in kinds]
    lines, ones = [], []
    for turn in range(rnd.randrange(15, 60)):
        k, what = rnd.randrange(len(kinds)), rnd.random()
        if what < .25:
            # One small list, or a few, right behind a large one that then grows again.
            n = rnd.choice([70, 130, 300, 600, 2100])
            few = rnd.choice([1, 1, 1, 2, 3])
            grow = f"for (let i = 0; i < {n}; i++) l{k}.push({TYPES[kinds[k]].format('i')})"
            lines.append(grow)
            for _ in range(few):
                size = rnd.choice([1, 2, 4, 4, 5, 12])
                lines.append(f"const o{len(ones)} = [{', '.join(['turn + ' + str(turn)] * size)}]")
                ones.append(turn * size)
            lines.append(grow)
            lists[k] += [*range(n), *range(n)]
        elif what < .7:
            # Around a power of two, where a list runs out of room.
            n = max(1, rnd.choice([1, 2, 4, 30, 62, 126, 254, 510, 2046, 8190]) + rnd.randrange(-2, 4))
            start = rnd.randrange(1000)
            lines.append(f"for (let i = {start}; i < {start + n}; i++) l{k}.push({TYPES[kinds[k]].format('i')})")
            lists[k] += range(start, start + n)
        elif what < .8:
            lines.append(f"l{k} = []")
            lists[k] = []
        elif what < .9:
            # It keeps the old list, so the one that grows needs a copy.
            lines.append(f"small.push(l{k}.length)\n  {{ const old = l{k}; l{k}.push({TYPES[kinds[k]].format(7)}); small.push(old.length) }}")
            lists[k] = [*lists[k], 7]
        else:
            lines.append(f"for (let i = 0; i < {rnd.choice([1, 3, 20])}; i++) rows.push([i, {turn}])")
    get = {"int": "v", "P": "v.x + v.y + v.z - 5", "int[]": "v[0] + v.length - 1", "string": "parseInt(v)"}
    want = []
    for k, kind in enumerate(kinds):
        lines.append(f"{{ let t = 0; for (const v of l{k}) t = (t * 31 + {get[kind]}) % 1_000_003; console.log(l{k}.length, t) }}")
        t = 0
        for v in lists[k]:
            t = (t * 31 + v) % 1_000_003
        want.append(f"{len(lists[k])} {t}")
    if ones:
        lines.append("console.log(" + ", ".join(f"o{i}.sum()" for i in range(len(ones))) + ")")
        want.append(" ".join(map(str, ones)))
    lines.append("let bad = 0\n  for (const r of rows) if (r.length != 2 || r[0] > 20 || r[1] > 60) bad++\n  console.log(bad)")
    want.append("0")
    start = "\n  ".join(f"let l{k}: {kind}[] = []" for k, kind in enumerate(kinds))
    return "type P = { x: int, y: int, z: int }\nfunction main() uses Console {\n  const turn = args().length\n  let small: int[] = []\n  let rows: int[][] = []\n  " + start + "\n  " + "\n  ".join(lines) + "\n}\n", "\n".join(want)


with tempfile.TemporaryDirectory() as d:
    path = pathlib.Path(d) / f"p.{pathlib.Path(compiler).name}"
    built = 0
    for n in range(PROGRAMS):
        text, want = program()
        path.write_text(text)
        cmds = {"run": [compiler, "run", path]}
        if shutil.which("clang") and n % 3 == 0:
            log = subprocess.run([compiler, "build", path, "-o", f"{d}/built"], capture_output=True, text=True, timeout=120)
            assert log.returncode == 0, log
            cmds["built"] = [f"{d}/built"]
            built += 1
        for how, cmd in cmds.items():
            r = subprocess.run(cmd, capture_output=True, text=True, timeout=60)
            if r.returncode or r.stdout.strip() != want:
                keep = pathlib.Path(tempfile.gettempdir()) / f"fuzz_growth_{seed}_{n}{path.suffix}"
                keep.write_text(text)
                sys.exit(f"{how} differs for {keep}\nwant {want.split()}\ngot  {r.stdout.split()} {r.stderr[-400:]}")
print(f"seed {seed}: {PROGRAMS} programs with lists that grow in turns held the right items, {built} of them built too")
