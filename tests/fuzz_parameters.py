"""Random functions that change their parameters and keep old and new ones in lists. An executable knows what all callers pass,
and works out which numbers a field can hold. What a parameter came with counts there too, and no instruction writes it.

usage: fuzz_parameters.py COMPILER SEED"""
import os, pathlib, random, shutil, subprocess, sys, tempfile

compiler, seed = sys.argv[1], int(sys.argv[2])
rnd = random.Random(seed)
FUNCTIONS = 60


def number(names):
    return rnd.choice([rnd.choice(names), rnd.choice(names), str(rnd.randrange(-9, 30)), f"{rnd.choice(names)} + {rnd.randrange(1, 4)}", f"{rnd.choice(names)} % 5", f"{rnd.choice(names)} - 1"])


def statement(depth=0):
    a = rnd.choice(["a", "b", "u.n", "x"])
    ints = ["a", "b", "x", "u.n"]
    many = [
        f"{a} = {number(ints)}", f"{a} = {rnd.randrange(-9, 30)}", f"all.push({number(ints)})", f"units.push({{ n: {number(ints)}, m: {number(ints)} }})", "units.push(u)",
        "x = [a, b].at(i % 2)", "x = [a, a].at(i % 2)", "x = [u, u].at(i % 2).n", "x = units[i % units.length].n", "x = units[i % units.length].m", "x = all[i % all.length]",
        f"all[i % all.length] = {number(ints)}", f"units[i % units.length].n = {number(ints)}", f"units[i % units.length].m -= {rnd.randrange(3)}", "s = (s * 7 + x) % 100003",
        f"u = {{ n: {rnd.randrange(30)}, m: {number(ints)} }}",
    ]
    if depth < 2 and rnd.random() < .3:
        inner = "\n    ".join(statement(depth + 1) for _ in range(rnd.randrange(1, 4)))
        return rnd.choice([f"if (i > {rnd.randrange(3)}) {{ {inner} }}", f"for (let j{depth} = 0; j{depth} < {rnd.choice(['3', 'i', '5'])}; j{depth}++) {{ {inner} }}", f"if (x > a) {{ {inner} }}"])
    return rnd.choice(many)


functions, calls = [], []
for k in range(FUNCTIONS):
    refs = [rnd.choice(["ref ", ""]) for _ in range(2)]
    body = "\n  ".join(statement() for _ in range(rnd.randrange(3, 9)))
    functions.append(f"""function f{k}({refs[0]}a: int, {refs[1]}b: int, ref u: Unit, i: int): int {{
  let x = 0
  let s = 1
  let all = [a]
  let units: Unit[] = [{rnd.choice(['u', '{ n: a, m: b }', '{ n: 3, m: a }'])}]
  {body}
  return (s * 31 + x * 17 + a * 5 + b * 3 + u.n + all.sum() + units.sum(y => y.n * 3 + y.m)) % 1000003
}}""")
    # Some are always called with the same numbers, which the compiler then knows.
    a, b, n = rnd.randrange(-5, 50), rnd.randrange(-5, 50), rnd.randrange(50)
    calls.append(f"{{ let [a, b, r] = [{a}, {b}, 0]\n  let u: Unit = {{ n: {n}, m: 2 }}\n  for (let i = zero; i < zero + {rnd.choice([1, 3])}; i++) "
                 f"{{ {rnd.choice(['', '', f'a = {a}'])}\n r = (r * 3 + f{k}(a, b, u, i)) % 1000003 }}\n  console.log({k}, r, a, b, u.n, u.m) }}")
text = "type Unit = { n: int, m: int }\n" + "\n".join(functions) + "\nfunction main() uses Console {\n  const zero = args().length\n  " + "\n  ".join(calls) + "\n}\n"
text += """function old(ref p: int, i: int): int {
  const was = [p, p].at(i % 2)
  p = 7
  return was
}
function keeps(ref p: Unit, i: int): int {
  const was = [p, p].at(i % 2)
  p = { n: 7, m: 8 }
  return was.n
}
"""
text = text.replace("  const zero = args().length\n", "  const zero = args().length\n  let four = 4\n  let unit: Unit = { n: 4, m: 5 }\n  console.log(old(four, zero), four, keeps(unit, zero), unit.n)\n")
with tempfile.TemporaryDirectory() as d:
    path = pathlib.Path(d) / f"p.{pathlib.Path(compiler).name}"
    path.write_text(text)
    want = subprocess.run([compiler, "run", path], capture_output=True, text=True, timeout=60, env={**os.environ, "SKIP_OPTIMIZER": "1"})
    if want.returncode or want.stdout.split("\n")[0] != "4 7 4 7":
        sys.exit(f"{text}\nthis is no good program: {(want.stderr + want.stdout).strip()[:700]}")
    got = {"run": subprocess.run([compiler, "run", path], capture_output=True, text=True, timeout=60)}
    if shutil.which("clang"):
        built = f"{d}/built"
        log = subprocess.run([compiler, "build", path, "-o", built], capture_output=True, text=True, timeout=120)
        assert log.returncode == 0, log
        got["built"] = subprocess.run([built], capture_output=True, text=True, timeout=60)
    for how, r in got.items():
        if r.returncode or r.stdout != want.stdout:
            keep = pathlib.Path(tempfile.gettempdir()) / f"fuzz_parameters_{seed}{path.suffix}"
            keep.write_text(text)
            wrong = [(a, b) for a, b in zip(want.stdout.split("\n"), r.stdout.split("\n")) if a != b]
            sys.exit(f"{how} differs for {keep}, {len(wrong)} of {FUNCTIONS + 1} lines, such as {wrong[:2]} {r.stderr[:500]}")
print(f"seed {seed}: {FUNCTIONS} functions that change their parameters did the same as without the optimizer, {' and '.join(got)}")
