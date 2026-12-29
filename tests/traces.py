"""Runtime failures keep their first line and show each caller once."""
import os, pathlib, random, re, subprocess, sys, tempfile

# There the calls are only known where generated code fails by itself, which depends on the optimizer.
windows = os.name == "nt"
compiler = pathlib.Path(sys.argv[1]).resolve()
source = "main." + compiler.stem


def check(label, program, want, command="run", always=False, **env):
    path.write_text(program)
    got = subprocess.run([compiler, command, source], cwd=folder, text=True, timeout=20,
                         capture_output=True, env={**os.environ, **env})
    text = got.stderr if command == "run" else got.stdout
    lines = text.splitlines()
    if command == "test":
        assert lines[0] == "FAIL calls" and lines[-1].startswith("1 failed, 0 passed"), got
        # The lines of the library's own file can move.
        lines = [re.sub("(called from page):[0-9]+$", r"\1", line) for line in [lines[1].removeprefix("  "), *lines[2:-1]]]
    expected = [line.replace("FILE", source) for line in want]
    if windows and not always and len(lines) == 1:
        expected = expected[:1]
    assert got.returncode == 1 and lines == expected, (label, program, expected, got)
    if "SHOW_CODE" in env:
        assert "Cores {" in got.stderr, label
    if "console.log" in program:
        assert got.stdout == "once\n", got
    if label:
        print(label, "ok")


def recursive(rng, depth):
    """A function that calls itself more than once, so that the optimizer copies it into itself, also where a copied helper
    makes the call. The bits of `w` say which call of each level is made, and the last one fails."""
    arms = rng.choice([2, 2, 3])
    way = [rng.randrange(arms) for _ in range(depth)]
    kind = rng.choice(["index", "overflow", "number", "zero", "loop"])
    failure, message = {
        "index": ("[7][n + 4]", "there is no item 4 in a list or string of 1"),
        "overflow": ("9223372036854775807 + (n + 1)", "integer overflow, or division by zero"),
        "number": ('parseInt("bad")', "this string isn't a whole number"),
        "zero": ("5 % n", "integer overflow, or division by zero"),
        "loop": ("leaf(n, [1, 2])", "there is no item 2 in a list or string of 2"),
    }[kind]
    lines, frames = [], []
    if kind == "loop":
        lines += ["function pick(xs: int[], i: int): int { return xs[i] }", "function leaf(n: int, xs: int[]): int { let ys: int[] = []",
                  "  for (let i = n; i < 400; i++) ys.push(pick(xs, i))", "  return ys.length }"]
        frames += [("pick", 3), ("leaf", len(lines) + 1)]
    where = 1 if kind == "loop" else len(lines) + 1
    # The function starts here, and each call to itself has a line of its own.
    lines.append(f"function walk(n: int, w: int): int {{ if (n == 0) return {failure}")
    turns = []
    for k in range(arms):
        how = rng.choice(["direct", "direct", "helper", "two"])
        call = {"direct": "walk", "helper": f"hop{k}", "two": f"skip{k}"}[how]
        lines.append(f"  {'return ' if k == 0 else '    '}((w & 3) == {k} ? {call}(n - 1, w >> 2) : 1){'' if k == arms - 1 else ' +'}")
        turns.append((how, k, len(lines)))
    lines.append("}")
    calls = []
    for how, k, line in turns:
        if how == "direct":
            calls.append([("walk", line)])
            continue
        lines.append(f"function hop{k}(n: int, w: int): int {{ return walk(n, w) }}")
        calls.append([("walk", len(lines)), (f"hop{k}", line)])
        if how == "two":
            lines.append(f"function skip{k}(n: int, w: int): int {{ return hop{k}(n, w) }}")
            calls[-1] = [("walk", len(lines) - 1), (f"hop{k}", len(lines)), (f"skip{k}", line)]
    for k in reversed(way):
        frames += calls[k]
    # More code lets the program have more copies.
    lines += [f"function more{i}(xs: int[]): int {{ let t = 0; for (const x of xs) {{ if (x == {i}) return t; t += x * {i} % 7; if (t > 9) t -= xs[0] }}; return t }}" for i in range(20)]
    lines.append("function main() { let t = 0; " + "; ".join(f"t += more{i}([{i}])" for i in range(20)))
    lines.append(f"  t += walk({depth}, {sum(k << 2 * i for i, k in enumerate(way))}) }}")
    frames.append(("walk", len(lines)))
    trace = [f"  in {name}, called from FILE:{line}" for name, line in frames]
    if len(trace) > 12:
        trace[6:-6] = [f"  ... {len(trace) - 12} call{'s' * (len(trace) > 13)} omitted ..."]
    return "\n".join(lines), [f"FILE:{where}: {message}", *trace]


def leaving(shape, leave, fails):
    """A function that is copied into itself, and leaves a loop while that holds a text and a list of its own. The program
    ends with an error if anything stays in memory."""
    call = {"for": "visit(n - 1, own)", "list": "visit(n - 1, [name])", "last": "visit(n - 1, xs)"}[shape]
    lines = ["function visit(n: int, xs: string[]): int {", "  let t = n", {"for": "  for (const x of xs) {", "list": "  for (let i = 0; i < 3; i++) {", "last": "  for (const x of xs) {"}[shape]]
    lines.append({"for": '    const own = [x + "b"]', "list": "    const name = `a${i}`", "last": '    const own = x + "c"'}[shape])
    held = {"for": "own[0]", "list": "name", "last": "own"}[shape]
    stop = {"for": '"bb"', "list": '"a1"', "last": '"bc"'}[shape]
    lines.append(f"    if ({held} == {stop}) {leave}")
    fail = "[t][5]" if fails else "1"
    lines.append(f"    t += n < 1 ? {fail} : {call if shape != 'last' else '2'}")
    lines += ["  }", f"  return n < 1 ? t : t + visit(n - 1, xs){' + visit(n - 2, xs)' if shape == 'last' else ''}", "}"]
    # The first call that gets to `n < 1`.
    frames = [("visit", 8 if shape == "last" else 6)] * 3
    # More code lets the program have more copies.
    lines += [f"function more{i}(xs: int[]): int {{ let t = 0; for (const x of xs) {{ if (x == {i}) return t; t += x * {i} % 7; if (t > 9) t -= xs[0] }}; return t }}" for i in range(60)]
    lines.append("function main() uses Console { let t = 0; " + "; ".join(f"t += more{i}([{i}])" for i in range(60)))
    lines.append('  console.log(t); console.log(visit(3, ["a", "b", "c"])) }')
    trace = [f"  in {name}, called from FILE:{line}" for name, line in [*frames, ("visit", len(lines))]]
    return "\n".join(lines), ["FILE:6: there is no item 5 in a list or string of 1", *trace]


def nested(rng, command):
    """Build outwards from f(), recording each caller as we write its line."""
    lines = ["function startHere(f: () => int): int { return f() }"]
    named = rng.choice([True, False])
    frames = [("bad" if named else "callback", 1)]
    target, args = "startHere", ""
    methods = {
        "invoke": ("", "return g()"),
        "collect": ("x: int", "return [1].map(g)[0]"),
        "order": ("x: int, y: int", "return [2, 1].sort(g)[0]"),
        "visit": ("x: int", "let a = 0; const xs = [1]; xs.forEach(x => a = g(x)); return a"),
    }
    for i in range(rng.randint(1, 7)):
        name = f"step{i}"
        call = f"{target}({args}f)"
        kind = rng.choice(["forward", "recur", *methods])
        if kind == "recur":
            n = rng.randint(1, 4)
            lines.append(f"function {name}(n: int, f: () => int): int {{")
            lines.append(f"  if (n > 0) return {name}(n - 1, f)")
            lines.append(f"  return {call} }}")
            frames.append((target, len(lines)))
            frames.extend([(name, len(lines) - 1)] * n)
            args = f"{n}, "
        else:
            if kind in methods:
                helper = kind + str(i)
                params, body = methods[kind]
                lines.append(f"function {helper}(g: ({params}) => int): int {{ {body} }}")
                frames.extend([(target, len(lines) + 1), ("callback", len(lines))])
                target, call = helper, f"{helper}(() => {call})"
            lines.append(f"function {name}(f: () => int): int {{ return {call} }}")
            frames.append((target, len(lines)))
            args = ""
        target = name

    failure, message = rng.choice([("[1][1]", "there is no item 1 in a list or string of 1"),
                                   ("1 % 0", "integer overflow, or division by zero")])
    if named:
        lines.append(f"function bad(): int {{ return {failure} }}")
    where = len(lines) if named else len(lines) + 1
    arg = "bad" if named else f"() => {failure}"
    entry = f"{target}({args}{arg})"
    if command == "test":
        lines.append('test("calls", () => { ' + entry + ' })')
    else:
        lines.append("function main() { const result = " + entry + " }")
    frames.append((target, len(lines)))
    trace = [f"  in {name}, called from FILE:{line}" for name, line in frames]
    if len(trace) > 12:
        trace[6:-6] = [f"  ... {len(trace) - 12} call{'s' * (len(trace) > 13)} omitted ..."]
    return "\n".join(lines), [f"FILE:{where}: {message}", *trace]


with tempfile.TemporaryDirectory() as folder:
    path = pathlib.Path(folder) / source
    body = """function damage(i: int): int { return [1, 2, 3][i] }
function update(): int {
  const ok = damage(1)
  return damage(ok + 3)
}
"""
    want = ["FILE:1: there is no item 5 in a list or string of 3",
            "  in damage, called from FILE:4", "  in update, called from FILE:6"]
    for mode, env in [("optimized", {}), ("unoptimized", {"SKIP_OPTIMIZER": "1"})]:
        check("run " + mode, body + 'function main() uses Console { console.log("once"); const result = update() }', want, **env)
        check("test " + mode, body + 'test("calls", () => { const result = update() })', want, "test", **env)
        grow = """function grow(): int {
  let s = "x"
  while (s != "") s = s + s
  return s.length
}
"""
        memory = "ran out of memory. A program may use 0.125 GB here. MAX_MEMORY=0.25 allows 0.25 GB"
        check("memory run " + mode, grow + 'function main() { const n = grow() }',
              [memory, "  in grow, called from FILE:6"], MAX_MEMORY="0.125", **env)
        check("memory test " + mode, grow + 'test("calls", () => {\n  const n = grow()\n})',
              ["FILE:6: ran out of memory. A test may use 1 GB", "  in grow, called from FILE:7"], "test", **env)
        page = """function start(): int { return 0 }
function view(app: int): Html { return <button onClick={() => app++}>Add</button> }
function press(n: int): int {
  if (n == 0) return Page.click(start(), "Nope")
  return press(n - 1)
}
"""
        message = "this expectation is false: the left side is Nope, and the right is Add"
        failure = "FILE:4: " + message
        test_failure = ["FILE:7: " + message]
        call = "  in press, called from FILE:5"
        last = "  in press, called from FILE:7"
        check("page run " + mode, page + 'function main() { const n = press(0) }', [message] if windows else [failure, last], **env)
        for depth in range(5, 20):
            frames = [call] * depth + [last]
            if len(frames) > 12:
                missing = len(frames) - 12
                frames[6:-6] = [f"  ... {missing} call{'s' if missing > 1 else ''} omitted ..."]
            check(None, page + f'test("calls", () => {{ const n = press({depth}) }})',
                  test_failure if windows else [failure, *frames], "test", **env)
        check("page test " + mode, page + 'test("calls", () => { const n = press(20) })',
              test_failure if windows else [failure, *([call] * 6), "  ... 9 calls omitted ...", *([call] * 5), last], "test", **env)
    check("callback", """function apply(f: (x: int) => int): int { return f(0) }
function main() {
  const result = apply(x => parseInt("bad"))
}""", ["FILE:3: this string isn't a whole number",
       "  in callback, called from FILE:1", "  in apply, called from FILE:3"])
    check("named argument", """function damage(i: int): int { return [1][i] }
function apply(f: (x: int) => int): int { return f(1) }
function main() { const result = apply(damage) }
""", ["FILE:1: there is no item 1 in a list or string of 1",
       "  in damage, called from FILE:2", "  in apply, called from FILE:3"])
    recursion = """function down(n: int): int {
  if (n == 0) return 1 % n
  return down(n - 1)
}
function main() { const result = down(100000) }
"""
    want = ["FILE:2: integer overflow, or division by zero", *["  in down, called from FILE:3"] * 6, "  ... 99989 calls omitted ...",
            *["  in down, called from FILE:3"] * 5, "  in down, called from FILE:5"]
    # The optimizer knows that this always fails.
    check("recursion", recursion, want, always=True)
    check("recursion unoptimized", recursion, want, always=True, SKIP_OPTIMIZER="1")
    check("one call too many", recursion.replace("100000", "12"), [*want[:7], "  ... 1 call omitted ...", *want[8:]], always=True, SKIP_OPTIMIZER="1")
    check("shared loop", """function pick(xs: int[], i: int): int { return xs[i] }
function fill(xs: int[]): int[] {
  let ys: int[] = []
  for (let i = 0; i < 1000; i++) ys.push(pick(xs, i))
  return ys
}
function main() { const result = fill([0, 1]) }
""", ["FILE:1: there is no item 2 in a list or string of 2",
       "  in pick, called from FILE:4", "  in fill, called from FILE:7"], MAX_CORES="4", SHARE_ALL="1")
    check("shared loop below a recursive call", """function pick(xs: int[], i: int): int { return xs[i] }
function visit(xs: int[], n: int): int[] {
  if (n > 0) return visit(xs, n - 1)
  let ys: int[] = []
  for (let i = 0; i < 1000; i++) ys.push(pick(xs, i))
  return ys
}
function main() { const result = visit([0, 1], 2) }
""", ["FILE:1: there is no item 2 in a list or string of 2",
       "  in pick, called from FILE:5", "  in visit, called from FILE:3",
       "  in visit, called from FILE:3", "  in visit, called from FILE:8"], MAX_CORES="4", SHARE_ALL="1")
    # The checker writes `x => f(x)` where an `int` goes on as a `number`, which is one more call.
    check("another type of function", """function apply(f: () => number): number { return f() }
function pass(f: () => int): number { return apply(f) }
function main() { const result = pass(() => [1][1]) }
""", ["FILE:3: there is no item 1 in a list or string of 1", "  in callback, called from FILE:2", "  in callback, called from FILE:1",
       "  in apply, called from FILE:2", "  in pass, called from FILE:3"])
    # On one core, and before the runtime knows whether sharing pays, it calls the rounds itself.
    program = """function part(x: int, i: int): int { return 100 % (x - i) }
function fill(n: int, k: int): int[] {
  if (n > 0) return fill(n - 1, k)
  let ys: int[] = []
  for (let i = 0; i < 100000; i++) ys.push(part(k, i))
  return ys
}
function main() { const result = fill(2, 7) }
"""
    want = ["FILE:1: integer overflow, or division by zero", "  in part, called from FILE:5", "  in fill, called from FILE:3",
            "  in fill, called from FILE:3", "  in fill, called from FILE:8"]
    # On Windows the calls end at the runtime there.
    if not windows:
        check("shared loop on one core", program, want, MAX_CORES="1")
        check("the first rounds of a shared loop", program, want)
    check("shared loop that is not shared", program, want, SKIP_OPTIMIZER="1")
    # A loop that cores share notices by itself that the time is over, and knew its calls then.
    late = """function work(i: int): int { return i * 7 % 11 }
function sum(n: int): int {
  if (n > 0) return sum(n - 1)
  let t = 0
  for (let i = 0; i < 100000000000; i++) t += work(i)
  return t
}
test("calls", () => { const t = sum(2) })
"""
    for env in [{}, {"SHARE_ALL": "1", "MAX_CORES": "4"}, {"MAX_CORES": "1"}, {"SKIP_OPTIMIZER": "1"}]:
        check("out of time " + " ".join(env), late, ["FILE:8: took too long"], "test", **env)
    check("changing an argument", """function damage(ref n: int) { n = [1][n] }
function update(ref i: int) { damage(i) }
function main() { let i = 5; update(i) }
""", ["FILE:1: there is no item 5 in a list or string of 1",
       "  in damage, called from FILE:2", "  in update, called from FILE:3"])

    # These tests mention just one name. That doesn't make their callbacks
    # wrappers for a named function.
    invoke = "function invoke(f: () => int): int { return f() }\n"
    once = "function once(f: () => int): int { return invoke(f) }\n"
    twice = "function twice(f: () => int): int { return once(f) }\n"
    for label, functions, call, frames in [
        ("anonymous", invoke, "invoke(() => [1][1])", [("callback", 1), ("invoke", 2)]),
        ("captured variable", invoke, "let invoke = 0; invoke(() => { invoke++; return [1][invoke] })",
         [("callback", 1), ("invoke", 2)]),
        ("passed on once", invoke + once, "once(() => [1][1])", [("callback", 1), ("invoke", 2), ("once", 3)]),
        ("passed on twice", invoke + once + twice, "twice(() => [1][1])",
         [("callback", 1), ("invoke", 2), ("once", 3), ("twice", 4)]),
        ("captured parameter", invoke + "function keep(f: () => int): int { return invoke(() => f()) }\n",
         "keep(() => [1][1])", [("callback", 2), ("callback", 1), ("invoke", 2), ("keep", 3)]),
        ("nested in a test", invoke, "invoke(() => invoke(() => [1][1]))",
         [("callback", 1), ("invoke", 2), ("callback", 1), ("invoke", 2)]),
        ("forEach", "function visit(f: (x: int) => int) { const xs = [1]; xs.forEach(x => { const y = f(x) }) }\n",
         "visit(() => [1][1])", [("callback", 1), ("visit", 2)]),
        ("map", "function collect(f: (x: int) => int): int[] { return [1].map(f) }\n",
         "collect(() => [1][1])", [("callback", 1), ("collect", 2)]),
        ("sort", "function order(f: (x: int, y: int) => int): int[] { return [1, 2].sort(f) }\n",
         "order(() => [1][1])", [("callback", 1), ("order", 2)]),
    ]:
        program = functions + 'test("calls", () => { ' + call + ' })'
        want = [f"FILE:{frames[-1][1]}: there is no item 1 in a list or string of 1"]
        want.extend(f"  in {name}, called from FILE:{line}" for name, line in frames)
        check(label, program, want, "test")
        check(label + " unoptimized", program, want, "test", SKIP_OPTIMIZER="1")

    check("handler of a page", """type App = { n: int }
function at(i: int): int { return [1][i] }
function start(): App { return { n: 1 } }
function view(app: App): Html {
  return <button onClick={() => app.n = at(app.n)}>go</button>
}
function press(): App { return Page.click(start(), "go") }
test("calls", () => { const app = press() })
""", ["FILE:2: there is no item 1 in a list or string of 1", "  in at, called from FILE:5", "  in callback, called from page",
      "  in Page.handle, called from page", "  in Page.click, called from FILE:7", "  in press, called from FILE:8"], "test")
    program = """function fill(f: (x: int) => int, n: int): int[] {
  if (n > 0) return fill(f, n - 1)
  let ys: int[] = []
  for (let i = 0; i < 1000; i++) ys.push(f(i))
  return ys
}
test("calls", () => { fill(fill => 1 % (fill - 501), 1) })
"""
    want = ["FILE:7: integer overflow, or division by zero",
            "  in callback, called from FILE:4", "  in fill, called from FILE:2", "  in fill, called from FILE:7"]
    check("shared callback", program, want, "test", MAX_CORES="4", SHARE_ALL="1", SHOW_CODE="1")
    check("shared callback unoptimized", program, want, "test", SKIP_OPTIMIZER="1")
    # Also exercise workers independently of the heap space available
    # for reserving a whole list. The callback and its callers stay put.
    indexed = program.replace("int[] = []", "int[] = [" + ", ".join(["0"] * 1000) + "]")
    indexed = indexed.replace("ys.push(f(i))", "ys[i] = f(i)")
    check("shared indexed callback", indexed, want, "test", MAX_CORES="4", SHARE_ALL="1", SHOW_CODE="1")
    check("indexed callback unoptimized", indexed, want, "test", SKIP_OPTIMIZER="1")

    rng = random.Random(76291)
    for i in range(64):
        command = "run" if i % 2 else "test"
        program, want = nested(rng, command)
        check(None, program, want, command)
        check(None, program, want, command, SKIP_OPTIMIZER="1")
    print("64 random call chains with and without optimization, seed 76291")

    copied = 0
    for i in range(72):
        program, want = recursive(rng, 3 + i % 18)
        for env in [{}, {"SKIP_OPTIMIZER": "1"}, {"SHARE_ALL": "1", "MAX_CORES": "4"}]:
            check(None, program, want, **env)
        code = subprocess.run([compiler, "run", source], cwd=folder, text=True, timeout=20, capture_output=True, env={**os.environ, "SHOW_CODE": "1"}).stderr
        # Each call to itself is there again for each of them, if the function was copied into itself.
        copied += any(len(re.findall(rf"Call\(\s*\[[^]]*\],\s*{f},", body)) > 3 for f, body in re.findall(r"(?ms)^f(\d+) (\[.*?^\])", code))
    assert copied > 24, copied
    print(f"72 recursions with and without optimization and on several cores, {copied} copied into themselves")

    several = [{}, {"SKIP_OPTIMIZER": "1"}, {"SHARE_ALL": "1", "MAX_CORES": "4"}]
    for shape in ["for", "list", "last"]:
        # With `last`, a `return` leaves before the function gets to its calls.
        for leave in ["continue", "break", *["return t"] * (shape != "last")]:
            program, want = leaving(shape, leave, True)
            path.write_text(program)
            for env in several:
                got = subprocess.run([compiler, "run", source], cwd=folder, text=True, timeout=20, capture_output=True, env={**os.environ, **env})
                lines = [line.replace("FILE", source) for line in want]
                assert got.returncode == 1 and got.stderr.splitlines() == (lines[:1] if windows else lines), (program, env, got)
            path.write_text(leaving(shape, leave, False)[0])
            ran = [subprocess.run([compiler, "run", source], cwd=folder, text=True, timeout=20, capture_output=True, env={**os.environ, **env}) for env in several]
            assert all(r.returncode == 0 and r.stdout == ran[1].stdout for r in ran), (path.read_text(), ran)
            code = subprocess.run([compiler, "run", source], cwd=folder, text=True, timeout=20, capture_output=True, env={**os.environ, "SHOW_CODE": "1"}).stderr
            most = max(len(re.findall(rf"Call\(\s*\[[^]]*\],\s*{f},", body)) for f, body in re.findall(r"(?ms)^f(\d+) (\[.*?^\])", code))
            # A `return` from inside of a loop can't be copied.
            assert (most > 3) == (leave != "return t"), (most, path.read_text())
    print("8 functions that leave loops, copied into themselves unless they return from there")
