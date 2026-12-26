"""Give a function a part of a map by ref and a copy of it, then change the map in
a later argument. Follow the part and the copies through callbacks in Python too.

usage: fuzz_calls.py COMPILER SEED SECONDS"""
import os, pathlib, random, subprocess, sys, tempfile
from enough import Enough

LIBRARY = """
enum Choice { None, Some(int[]) }
type Item = { key: string, xs: int[] }
type Box<T> = { value: T, log: int[] }
type Row<T> = { box: Box<T> }

function grow<T>(ref m: Record<string, Row<T>[]>, ref at: int, depth: int): int {
  m["a"] = m["k"]
  m["k"].push(m["k"][at])
  at = 1 - at
  return depth
}
function once(f: () => void) { f() }
function visit<T>(ref x: Box<T>, old: Box<T>, i: int, f: (ref b: Box<T>, n: int) => int): Box<T> {
  if (i == 0) {
    f(x, i)
    return x
  }
  x.log.push(f(x, i) + old.log.length)
  return passOn(x, old, i - 1, f)
}
function passOn<T>(ref x: Box<T>, old: Box<T>, i: int, f: (ref b: Box<T>, n: int) => int): Box<T> {
  return visit(x, old, i, f)
}
"""

# Every value holds the same small integer. Read it out again after the calls.
TYPES = [
    ("int", "n", "v"),
    ("number", "n / 2", "int(v * 2)"),
    ("string", "String(n)", "parseInt(v)"),
    ("int[]", "[n]", "v[0]"),
    ("Choice", "Choice.Some([n])", "match (v) { Some(xs) => xs[0], None => -1 }"),
    ("Item", '{ key: "k", xs: [n] }', "v.xs[0]"),
]


def example(rnd, k, start, ty):
    t, make, read = ty
    at, depth, stop = rnd.randrange(2), rnd.randrange(1, 7), rnd.randrange(3)
    add, times = rnd.randrange(1, 10), rnd.randrange(1, 4)
    part = ['m["k"][at].box', 'm["k"].at(at - 2).box'][(k + start) % 2]
    change = f"calls += {add}; b.log.push(calls); b.value = extra"
    nested = rnd.choice([True, False])
    if nested:
        change = f"once(() => {{ {change} }})"
    callback = f"""(b, i) => {{
    calls += i
    saved = b
    if (i % 3 == {stop}) return calls
    {change}
    return calls * {times}
  }}"""
    args = f"{part}, grow(m, at, {depth}), {callback}"
    call = rnd.choice([f"{part}.visit({args})", f"visit({part}, {args})"])
    keep = rnd.choice([True, False])
    code = f"""
function make{k}(n: int): {t} {{ return {make} }}
function read{k}(v: {t}): int {{ return {read} }}
function check{k}(n: int) uses Console {{
  let m: Record<string, Row<{t}>[]> = {{ k: [
    {{ box: {{ value: make{k}(n), log: [n] }} }},
    {{ box: {{ value: make{k}(n+1), log: [n+1] }} }}
  ] }}
  let at = {at}
  const extra = make{k}(n+2)
  let saved = {part}
  let calls = n
  {'const result = ' if keep else ''}{call}
  m["k"][{at}].box.log.push(99)
"""
    places = [f'm["k"][{at}].box', 'm["k"][at].box', 'm["k"][2].box', f'm["a"][{at}].box', 'saved']
    if keep:
        places.append("result")
    values = ", ".join(f"read{k}({p}.value), {p}.log" for p in places)
    code += f"  console.log(at, calls, {values})\n}}\n"

    calls = start
    value = start + at
    log = [value]
    original = (value, log.copy())
    for i in range(depth, -1, -1):
        calls += i
        saved = (value, log.copy())
        result = calls
        if i % 3 != stop:
            calls += add
            log.append(calls)
            value = start + 2
            result = calls * times
        if i:
            log.append(result + 1)
    other = start + 1 - at
    boxes = [(value, log + [99]), (other, [other]), original, original, saved]
    if keep:
        boxes.append((value, log))
    want = f"{1 - at} {calls}" + "".join(f" {v} {xs}" for v, xs in boxes)
    return code, want


def program(rnd, bits, start):
    examples = [example(rnd, k, start, ty) for k, ty in enumerate(TYPES)]
    calls = "\n".join(f"  check{k}(n)" for k in range(len(examples)))
    code = f"const FLOAT_BITS = {bits}\n" + LIBRARY + "".join(c for c, _ in examples)
    code += f"function main() uses Console {{\n  const n = parseInt(readInput().trim())\n{calls}\n}}\n"
    return code, "".join(s + "\n" for _, s in examples)


def main(compiler, seed, seconds):
    rnd = random.Random(seed)
    enough = Enough(seconds, programs=12)
    count = 0
    with tempfile.TemporaryDirectory() as d:
        path = pathlib.Path(d) / ("calls." + pathlib.Path(compiler).name)
        while enough.more(programs=count):
            start = rnd.randrange(1, 100)
            code, want = program(rnd, [32, 64][count % 2], start)
            path.write_text(code)
            for skip in [False, True]:
                env = {**os.environ, **({"SKIP_OPTIMIZER": "1"} if skip else {})}
                got = subprocess.run([compiler, "run", path], input=str(start), capture_output=True, text=True, timeout=20, env=env)
                if got.returncode or got.stderr or got.stdout != want:
                    saved = pathlib.Path(tempfile.gettempdir()) / f"fuzz_calls_{seed}{path.suffix}"
                    saved.write_text(code)
                    sys.exit(f"seed {seed}, program {count}, input {start}, skip {skip}, in {saved}\nexpected:\n{want}got:\n{got.stdout}{got.stderr}")
            count += 1
    print(f"seed {seed}: {count} programs with ref arguments and callbacks agreed with Python {enough}")


if __name__ == "__main__":
    main(sys.argv[1], int(sys.argv[2]), float(sys.argv[3]))
