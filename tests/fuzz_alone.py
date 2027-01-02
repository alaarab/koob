"""Runs random loops whose rounds make lists on several cores, each with a heap of its own, and compares them with one core.

usage: fuzz_alone.py COMPILER SEED SECONDS"""
import os, pathlib, random, shutil, subprocess, sys, tempfile
from enough import Enough
from fuzz_output import same

compiler, seed, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
rnd = random.Random(seed)
# The same as in fuzz_copies.py: memory that is used after it was given back, or never given back.
FLAGS = "-fsanitize=address,undefined -fno-sanitize-recover=undefined -fno-sanitize=alignment,shift,signed-integer-overflow,function -DCHECK_MEMORY -g -O0"
# Lists of lists, lists in items, literals that every core reads, and lists that change after another one was made of them.
HEAD = """
type Unit = { hp: int, x: number, bag: int[] }
const START = [[3, 1, 2], [], [9, 8, 7, 6]]
const TEAM: Unit[] = [{ hp: 5, x: 1.5, bag: [1, 2] }, { hp: 9, x: 0.5, bag: [] }, { hp: 7, x: 2, bag: [4] }]
function mix(a: int, b: int): int { return (a * 31 + b * 17 + 1000003) % 1009 }
function numbers(n: int, k: int): int[] { let out: int[] = []; for (let i = 0; i < n; i++) out.push(mix(i, k)); return out }
function picks(v: int[], n: int, k: int): int[] { let out: int[] = []; for (let i = 0; i < n; i++) out.push(v[(i + k) % v.length] % (i + 1)); return out }
function team(n: int, k: int): Unit[] { let all = TEAM; for (let i = 0; i < n; i++) all.push({ hp: mix(i, k) % 50, x: i * 0.5, bag: START[(i + k) % 3] }); return all }
function total(v: int[]): int { let t = 0; for (const x of v) t = (t * 7 + x) % 100003; return t }
function score(all: Unit[]): int { let t = 0; for (const u of all) t = (t * 5 + u.hp + total(u.bag)) % 100003; return t }
function tell(n: int, k: int): int uses Console { const v = numbers(n, k); console.log(n, total(v)); return v.length }
function text(n: int, k: int): int { let s = ""; for (const x of numbers(n, k)) s += `${x} `; return s.length }
function sized(n: int, k: int): int { return total(numbers(n, k)) }
function pass(n: int, k: int): int { return sized(n, k) + sized(k % 7, 3) }
function grow(v: int[], k: int): int { let own = v; own.push(k); own[0] = k; return total(own) }
function either(v: int[], w: int[], k: int): int { return k % 2 == 0 ? grow(v, k) : grow(w, k) }
function hit(ref all: Unit[], k: int) { for (const u of all) { if (u.hp % 3 == k % 3) { u.hp -= k % 5; u.bag.push(k) } } }
"""
INTS = "v w".split()


def whole(ints, depth=1):
    if depth == 0 or rnd.random() < .4:
        return rnd.choice(ints + [str(rnd.randrange(9))])
    a, b = whole(ints, depth - 1), whole(ints, depth - 1)
    return rnd.choice([f"mix({a}, {b})", f"({a} + {b})", f"({a} % 7 + {b} % 5)", f"({a} > {b} ? {a} : {b})"])


def step(ints, fails):
    """One statement of a function that has lists v and w, rows, and units."""
    a, b = rnd.choice(INTS), rnd.choice(INTS)
    n = whole(ints)
    many = [
        f"{a}.push({n})", f"{a} = {b}", f"{a} = {b}.map(x => mix(x, {n}))", f"{a} = {b}.filter(x => x % 3 != {n} % 3)", f"{a} = {b}.sort()",
        f"{a} = numbers({n} % 20, {n})", f"{a} = picks(START[2], {n} % 20, {n})", f"{a} = [...{a}, ...{b}].slice(0, 300)", f"if ({a}.length > 2) {a}[{a}.length - 2] = {n}", f"rows.push({a})",
        f"if (rows.length > 1) rows[1] = {a}", f"if (rows.length > 0) {a} = rows[{n} % rows.length]", f"for (const row of rows) {{ row.push({n}) }}", f"hit(units, {n})",
        f"units = team({n} % 6, {n})", f"const old = units\n hit(units, {n})\n t = mix(t, score(old))", f"units = units.filter(u => u.hp % 4 != {n} % 4)",
        f"if (units.length > 0) units[0].bag = {a}", f"if (units.length > 0) {a} = units[{n} % units.length].bag", f"t = mix(t, total({a}))", "t = mix(t, score(units))",
        f"{a} = START[{n} % 3]", "rows = START", f"for (let j = 0; j < {n} % 9; j++) {a}.push(j)", f"if (t % 5 == 1) return t + {a}.length", "units = TEAM",
    ]
    if fails and rnd.random() < .15:
        many = [f"t += {a}[{n} % 40]", f"t += {n} % ({a}.length % 9)", f"t += 1000 % ({n} % 30)"]
    return rnd.choice(many)


def function(k, fails):
    lines = [step(["a", "b", "t"], fails) for _ in range(rnd.randrange(3, 9))]
    call = f"t = mix(t, play{rnd.randrange(k)}(t % 50, b))" if k and rnd.random() < .4 else ""
    text = "\n  ".join(f"{{ {s} }}" if "const old" in s else s for s in lines)
    return f"""function play{k}(a: int, b: int): int {{
  let t = a
  let v = numbers(a % 13, b)
  let w: int[] = {rnd.choice(['[]', 'START[2]', '[a, b]', 'v'])}
  let rows: int[][] = {rnd.choice(['[]', 'START', '[v, w, v]'])}
  let units = {rnd.choice(['TEAM', 'team(b % 4, a)'])}
  {text}
  {call}
  return mix(t, total(v) + total(w) + score(units) + rows.sum(r => r.length))
}}
"""


def loop(k):
    ints = ["i", "k", "n"]
    n = rnd.choice(["n", "n - 1", "xs.length", "100", "7"])
    call = f"play{rnd.randrange(k)}({whole(['i'], 0)}, {whole(ints)})"
    body = rnd.choice([
        f"t += {call}", f"t += {call}\n u += i % 3", f"const s = {call}\n if (s > best) best = s", f"best = Math.max(best, {call})\n u += 1", f"if (i % 4 == 1) continue\n t += {call}",
        f"let own = numbers(i % 9, k)\n own.push({call})\n t += total(own)", f"let own = [[i], [k, i]]\n own[i % 2].push({call})\n for (const row of own) t += total(row)",
        f"t += total(picks([i, 7, k + 20], i % 9, k))", f"const s = total(picks(START[0], 5, i))\n if (s > best) best = s",
        # These get a number from outside only to pass it on. It has one value or another.
        f"t += sized(size, i)", f"t += pass(size, i) + {call}", f"const s = pass(size, i)\n if (s > best) best = s", f"t += pass(size, i) + grow(START[0], i)",
        # The same with a list, which all rounds would use.
        f"t += grow(some, i) + sized(size, i)", f"t += either(some, xs, i)", f"t += total(some) + pass(size, i)",
        # These use a list from outside, or leave something for the next round.
        f"t += total(xs) + {call}", f"xs.push({call} % 50)\n t += xs.length", f"kept = numbers(i % 5, k)\n t += {call}", f"let own = xs\n own.push({call})\n t += total(own)",
        f"t = mix(t, {call})", f"const s = all[i % all.length]\n t += total(s.bag) + {call}", f"rest = [rest[0] + 1]\n t += {call}", f"t += {call}\n if (t > 90000) break",
        # These print in order, or make texts.
        f"t += tell(i % 4, k) + {call}", f"t += text(i % 5, k) + {call}",
    ])
    start = rnd.choice(["0", "0", "1", "3"])
    if "xs.push" in body and n == "xs.length":
        n = "20"  # or it never ends
    return f"for (let i = {start}; i < {n}; i++) {{ {body} }}"


def run(*cmd, **env):
    try:
        return subprocess.run(cmd, capture_output=True, text=True, timeout=60, env={**os.environ, **env})
    except subprocess.TimeoutExpired:
        keep = pathlib.Path(tempfile.gettempdir()) / f"fuzz_alone_{seed}_endless{path.suffix}"
        keep.write_text(path.read_text())
        sys.exit(f"{keep} never ends with {env}")


# A size that is only passed on must not keep the rounds on one core, and a list has to.
with tempfile.TemporaryDirectory() as d:
    path = pathlib.Path(d) / f"p.{pathlib.Path(compiler).name}"
    for what, value, want in ("number", "k > 1 ? 12 : 30", True), ("list", "k > 1 ? [k] : [3, k]", False):
        kind = "int" if want else "int[]"
        made = "numbers(a, b)" if want else "[...a, b]"
        path.write_text(HEAD + f"""function work(a: {kind}, b: int): int {{ let out = {made}; for (let i = 0; i < 9; i++) out.push(i * b); return total(out) }}
function all(a: {kind}): int {{ let t = 0; for (let i = 0; i < 500; i++) t += work(a, i); return t }}
function main() uses Console {{ for (let k = 0; k < 3; k++) console.log(all({value})) }}
""")
        shown = run(compiler, "run", path, SHOW_CODE="1", SHARE_ALL="1", MAX_CORES="4")
        assert shown.returncode == 0 and ("alone: true" in shown.stderr) == want, (what, shown.returncode, shown.stderr[-2000:])
        assert shown.stdout == run(compiler, "run", path, SKIP_OPTIMIZER="1").stdout, what

enough = Enough(seconds, programs=20, alone=10, built=2)
count = alone = built = failed = checked = 0
with tempfile.TemporaryDirectory() as d:
    path = pathlib.Path(d) / f"p.{pathlib.Path(compiler).name}"
    real, sanitize = shutil.which("clang"), pathlib.Path(d) / "sanitize"
    if real and sys.platform == "linux":
        sanitize.mkdir()
        (sanitize / "clang").write_text(f'#!/bin/sh\nexec "{real}" "$@" {FLAGS}\n')
        (sanitize / "clang").chmod(0o755)
    while enough.more(programs=count, alone=alone, built=built):
        k, fails = rnd.randrange(1, 4), rnd.random() < .3
        functions, loops = "".join(function(j, fails) for j in range(k)), "\n    ".join(loop(k) for _ in range(rnd.randrange(1, 4)))
        path.write_text(HEAD + functions + f"""function main() uses Console {{
  let xs = [5, 3, 8, 1]
  let kept: int[] = []
  let rest = [0]
  let all = team(2, 1)
  const n = {rnd.choice([1, 20, 90])}
  let [t, u, best] = [0, 0, {rnd.choice([0, 500, 2000])}]
  for (let k = 0; k < 3; k++) {{
    const size = k == 1 ? n : 12
    const some = k == 1 ? xs : all[0].bag
    {loops}
    xs = xs.slice(0, 9)
  }}
  console.log(t, u, best, total(xs), total(kept), rest[0], score(all), score(TEAM), START.sum(r => total(r)))
}}
""")
        want = run(compiler, "run", path, SKIP_OPTIMIZER="1")
        count += 1
        # It has to be a program, and to stop in the middle only for what `fails` put in.
        known = "integer overflow, or division by zero" in want.stderr or "there is no item" in want.stderr
        if want.returncode and not (fails and known):
            sys.exit(f"{path.read_text()}\nthis is no good program: {(want.stderr + want.stdout)[:1500]}")
        failed += want.returncode != 0
        env = {"SHARE_ALL": "1", "MAX_CORES": "4"}
        shown = run(compiler, "run", path, SHOW_CODE="1", **env)
        here = "alone: true" in shown.stderr
        alone += here
        got = {"shared": run(compiler, "run", path, **env), "backwards": run(compiler, "run", path, SHARE_ALL=f"backwards{count}", MAX_CORES="4"), "on two cores": run(compiler, "run", path, MAX_CORES="2"), "one core": run(compiler, "run", path, MAX_CORES="1")}
        if here and alone % 6 == 1 and real:
            built += 1
            log = run(compiler, "build", path, "-o", f"{d}/built", SHARE_ALL="1")
            assert log.returncode == 0 and not log.stdout and not log.stderr, log
            got["built"] = run(f"{d}/built", **env)
            got["built, one core"] = run(f"{d}/built", MAX_CORES="1")
            if sys.platform == "linux":
                # Finds memory that is used after it was freed, and what a round leaves.
                log = run(compiler, "build", path, "-o", f"{d}/checked", SHARE_ALL="1", PATH=f"{sanitize}:{os.environ['PATH']}")
                if log.returncode == 0:
                    checked += 1
                    got["built, memory checked"] = run(f"{d}/checked", ASAN_OPTIONS="detect_leaks=0", **env)
        elif not real:
            built += 1
        for how, result in got.items():
            if not same(want, result, how.startswith("built")):
                keep = pathlib.Path(tempfile.gettempdir()) / f"fuzz_alone_{seed}_{count}{path.suffix}"
                keep.write_text(path.read_text())
                sys.exit(f"{how} differs for {keep}\none core, no optimizer:\n{want}\n{how}:\n{result}")
print(f"seed {seed}: {count} programs did the same on several cores, {alone} with rounds that make lists. {failed} stopped with a failure, {built} were built, {checked} also with memory checks {enough}")
