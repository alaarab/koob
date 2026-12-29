"""Random programs with loops, lists that change, and mistakes such as overflow. Each has to
do the same with and without the optimizer, and also when clang compiles it.
Usage: python3 tests/fuzz_opt.py COMPILER SEED SECONDS"""
import os, pathlib, random, re, subprocess, sys, tempfile, time
from enough import Enough
from fuzz_output import same

compiler, seed, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
rnd = random.Random(seed)
TYPES = ["int", "number", "boolean", "string", "int[]", "int[][]", "S", "S[]", "boolean[]", "string[]", "E", "E[]", "Record<string, int>"]
HEAD = """type S = { a: int, on: boolean, x: number, name: string, xs: int[], kind: Kind }
type Kind = "one" | "two" | "three"
enum E { None, Num(int), Pair(number, boolean), Many(int[]) }
function contents(e: E): int[] { return match (e) { Many(xs) => xs, _ => [] } }
function takeContents(ref e: E): int[] {
  return match (e) { Many(xs) => { e = E.None; xs }, _ => [] }
}
function paths(n: int, x: int, ref seen: int): int {
  seen++
  if (n < 2) return x
  return paths(n - 1, x, seen) + paths(n - 2, x, seen)
}
function value(e: E): int { return match (e) { None => 0, Num(n) => n, Pair(x, b) => b ? 1 : Math.trunc(x), Many(l) => l.length } }
"""
MAP = TYPES[-1]
is_list = lambda t: t.endswith("[]")


class Gen:
    def __init__(self):
        self.out, self.funcs, self.n = [], [], 0

    def name(self, p):
        self.n += 1
        return f"{p}{self.n}"

    def pick(self, t, var=False):
        c = [v for v, vt, m in self.vars if vt == t and (m or not var)]
        return rnd.choice(c) if c else None

    # Expressions. `d` is how deep they may still get.
    def expr(self, t, d=2):
        v = self.pick(t)
        if v and rnd.random() < 0.45:
            return v
        calls = [f for f in self.funcs if f[2] == t]
        if calls and d > 0 and rnd.random() < 0.15:
            return self.call(rnd.choice(calls))
        if is_list(t):
            return self.ints(d) if t == "int[]" else self.items(t[:-2], d)
        return getattr(self, "map" if t == MAP else t)(d)

    def call(self, f):
        args, roots = [], set()
        for t, ref in zip(f[1], f[3]):
            # An index in a place could be out of range, which is fine too.
            some = [p for p, pt in self.places(0) if pt == t and re.match(r"\w+", p)[0] not in roots] if ref else [self.expr(t, 1)]
            if not some:
                return self.expr(f[2], 0) if f[2] else "Math.abs(0)"
            args.append(rnd.choice(some))
            if ref:
                roots.add(re.match(r"\w+", args[-1])[0])
        return f"{f[0]}({', '.join(args)})"

    def index(self, l):
        r = rnd.random()
        i = self.expr("int", 0)
        if r < 0.02:
            return i
        return f"remainder({i}, Math.max({l}.length, 1))"

    def int(self, d):
        if d <= 0 or rnd.random() < 0.3:
            return str(rnd.choice([0, 1, 2, 3, 7, 8, 100, 4096, 10**9] * 6 + [2**62, 2**63 - 1]))
        k = rnd.randrange(13)
        a = lambda: self.expr("int", d - 1)
        if k == 11:
            return f"({a()} {rnd.choice(['&', '|', '^', '+%', '-%', '*%'])} {a()})"
        if k == 12:
            by = rnd.choice(["1", "4", "16", "63", a()])
            return rnd.choice([f"({a()} << {by})", f"({a()} >> {by})", f"~{a()}", f"({a()} & {rnd.choice(['1', '255', '0xffffffff', '-1'])})", f"({a()} | 0)", f"Math.{rnd.choice(['lowestBit', 'highestBit', 'countBits'])}({a()})"])
        if k < 4:
            return f"({a()} {rnd.choice('+-*')} {a()})"
        if k == 4:
            b = rnd.choice(["2", "3", "8", "64", "1", a()])
            return rnd.choice([f"({a()} % {b})", f"Math.trunc({a()} / {b})", f"Math.floor({a()} / {b})"])
        if k == 5:
            return f"Math.{rnd.choice(['min', 'max'])}({a()}, {a()})"
        if k == 6:
            return f"({self.expr('boolean', d - 1)} ? {a()} : {a()})"
        if k == 7:
            return f"value({self.expr('E', d - 1)})"
        for t in rnd.sample(["int[]", "int[][]", "S[]", "S", "string", MAP], 6):
            l = self.pick(t)
            if not l:
                continue
            if t == "S":
                return f"{l}.a"
            if rnd.random() < 0.4:
                return f"{l}.length"
            if t == MAP:
                return f"({l}[{self.expr('string', 0)}] ?? {a()})"
            if t == "string":
                return f"{l}.charCodeAt({self.index(l)})"
            tail = {"int[]": "", "S[]": ".a", "int[][]": ".length"}[t]
            return f"{l}[{self.index(l)}]{tail}"
        return f"Math.abs({a()} % 1000)"

    def number(self, d):
        if d <= 0 or rnd.random() < 0.3:
            return rnd.choice(["0.0", "1.5", "-2.25", "1000.0", "0.1"])
        a = lambda: self.expr("number", d - 1)
        return rnd.choice([
            lambda: f"({a()} {rnd.choice('+-*/')} {a()})", lambda: f"({self.expr('int', d - 1)} / {rnd.choice(['1', '2', '10'])})", lambda: f"Math.sqrt(Math.abs({a()}))",
            lambda: f"Math.sin({a()})", lambda: f"Math.{rnd.choice(['min', 'max'])}({a()}, {a()})", lambda: f"({a()} % {a()})"])()

    def boolean(self, d):
        if d <= 0 or rnd.random() < 0.15:
            return rnd.choice(["true", "false"])
        t = rnd.choice(["int"] * 5 + ["number", "string", "int[]", "S", "E"])
        k = rnd.random()
        if k < 0.6:
            op = rnd.choice(["==", "!="] if t in ("S", "E", "int[]") else ["==", "!=", "<", "<=", ">", ">="])
            return f"({self.expr(t, d - 1)} {op} {self.expr(t, d - 1)})"
        if k < 0.9:
            return f"({self.expr('boolean', d - 1)} {rnd.choice(['&&', '||'])} {self.expr('boolean', d - 1)})"
        l = self.pick("string")
        if l and rnd.random() < 0.6:
            return f"({l}[{self.index(l)}] {rnd.choice(['==', '!=', '<', '>='])} \"{rnd.choice('abo')}\")"
        return f"!{self.expr('boolean', d - 1)}"

    def string(self, d):
        if d <= 0 or rnd.random() < 0.4:
            return rnd.choice(['""', '"a"', '"some longer text"', '"b"'])
        return rnd.choice([lambda: f"({self.expr('string', d - 1)} + {self.expr('string', d - 1)})", lambda: f"String({self.expr('int', d - 1)} % 10)", lambda: f"`${{{self.expr('int', d - 1)}}}{rnd.choice('abc')}`"])()

    def items(self, t, d):
        return "[" + ", ".join(self.expr(t, d - 1) for _ in range(rnd.randrange(1, 4))) + "]"

    def ints(self, d):
        l = self.pick("int[]")
        if l and d > 0 and rnd.random() < 0.4:
            x = self.name("x")
            self.vars.append((x, "int", False))
            body, test = self.expr("int", 1), self.expr("boolean", 1)
            self.vars.pop()
            # Like push, spread can grow the very list that sets a loop's
            # upper bound. Keep reading its current length on every turn.
            spread = f"({l}.length < 40 ? [...{l}, {body.replace(x, '0')}] : {l})"
            return rnd.choice([f"{l}.map({x} => {body})", f"{l}.filter({x} => {test})", f"{l}.sort()", spread, f"{l}.slice({self.expr('int', 0)})"])
        return self.items("int", d)

    def map(self, d):
        return "{ " + ", ".join(f"[{self.expr('string', d - 1)}]: {self.expr('int', d - 1)}" for _ in range(rnd.randrange(1, 4))) + " }"

    def S(self, d):
        l = self.pick("S[]")
        if l and rnd.random() < 0.5:
            return f"{l}[{self.index(l)}]"
        e = lambda t: self.expr(t, d - 1)
        return f"{{ a: {e('int')}, on: {e('boolean')}, x: {e('number')}, name: {e('string')}, xs: {e('int[]')}, kind: \"{rnd.choice(['one', 'two', 'three'])}\" }}"

    def E(self, d):
        l = self.pick("E[]")
        if l and rnd.random() < 0.4:
            return f"{l}[{self.index(l)}]"
        e = lambda t: self.expr(t, d - 1)
        return rnd.choice([lambda: "E.None", lambda: f"E.Num({e('int')})", lambda: f"E.Pair({e('number')}, {e('boolean')})", lambda: f"E.Many({e('int[]')})"])()

    # Statements.
    def put(self, pad, s):
        self.out.append("  " * pad + s)

    def block(self, pad, d, loop, n=None):
        k = len(self.vars)
        for _ in range(n or rnd.randrange(1, 5)):
            self.stmt(pad, d, loop)
        del self.vars[k:]

    def places(self, d=1):
        """Things that can change: how to write each, and its type."""
        out = []
        for v, t, m in self.vars:
            if not m:
                continue
            out.append((v, t))
            i = self.index(v)
            if t in ("int[]", "boolean[]", "string[]", "S[]", "E[]", "int[][]"):
                out += [(f"{v}[{i}]", t[:-2])] * 2
            if t == "S[]":
                out += [(f"{v}[{i}].{f}", ft) for f, ft in (("a", "int"), ("on", "boolean"), ("x", "number"), ("xs", "int[]"), ("name", "string"))]
            if t == "S":
                out += [(f"{v}.a", "int"), (f"{v}.xs", "int[]"), (f"{v}.x", "number")]
            if t == "int[][]":
                j = self.expr("int", 0)
                out += [(f"{v}[{i}][remainder({j}, Math.max({v}[{i}].length, 1))]", "int")] * 2
            if t == MAP:
                out.append((f"{v}[{self.expr('string', d)}]", "int"))
        return out

    def stmt(self, pad, d, loop):
        k = rnd.random()
        changing = [f for f in self.funcs if any(f[3])]
        if changing and rnd.random() < 0.1:
            f = rnd.choice(changing)
            if all(any(pt == t for _, pt in self.places(0)) for t, ref in zip(f[1], f[3]) if ref):
                call = self.call(f)
                if call.startswith(f[0] + "("):
                    return self.put(pad, call)
        if k < 0.25 or not self.vars:
            t, v, m = rnd.choice(TYPES), self.name("v"), rnd.random() < 0.7
            self.put(pad, f"{'let' if m else 'const'} {v}: {t} = {self.expr(t)}")
            self.vars.append((v, t, m))
        elif k < 0.62:
            places = self.places()
            if not places:
                return
            p, t = rnd.choice(places)
            if is_list(t) and rnd.random() < 0.6:
                r = rnd.random()
                if r < 0.75:
                    self.put(pad, f"if ({p}.length < 40) {p}.push({self.expr(t[:-2], 1)})")
                elif r < 0.9:
                    self.put(pad, f"if ({p}.length > 1) {p}.pop()")
                else:
                    self.put(pad, f"if ({p}.length > 0) {p}.shift()")
            elif t in ("int", "number") and rnd.random() < 0.5 and "\"" not in p:
                self.put(pad, f"{p} {rnd.choice(['+=', '-=', '*='] + (['&=', '|=', '^=', '>>='] if t == 'int' else []))} {self.expr(t, 1)}")
            elif t == "string":
                self.put(pad, f"if ({p}.length < 200) {p} = {self.expr(t, 1)}")
            else:
                self.put(pad, f"{p} = {self.expr(t)}")
        elif k < 0.75 and d > 0:
            self.put(pad, f"if ({self.expr('boolean')}) {{")
            self.block(pad + 1, d - 1, loop)
            if rnd.random() < 0.5:
                self.put(pad, "} else {")
                self.block(pad + 1, d - 1, loop)
            self.put(pad, "}")
        elif k < 0.93 and d > 0:
            if rnd.random() < 0.1 and self.pick("S[]"):
                # Sums that a C compiler can work on with several items at once.
                x, s, l = self.name("x"), self.name("s"), self.pick("S[]")
                self.put(pad, f"let {s} = 0.0")
                skip = rnd.choice(["", f"if ({x}.x < {self.expr('number', 0)}) continue; "])
                self.put(pad, f"for (const {x} of {l}) {{ {skip}const a = {x}.x - {self.expr('number', 0)}; {s} += a / Math.sqrt(a * a + {rnd.choice(['0.01', '1', x + '.x'])}) }}")
                return self.vars.append((s, "number", True))
            if rnd.random() < 0.12:
                return self.relay(pad)
            i = self.name("i")
            lists = [t for t in ("int[]", "S[]", "boolean[]") if self.pick(t)]
            r = rnd.random()
            if r < 0.3 and lists:
                t = rnd.choice(lists)
                self.put(pad, f"for (const {i} of {self.pick(t)}) {{")
                self.vars.append((i, t[:-2], False))
                self.block(pad + 1, d - 1, True)
                self.vars.pop()
            elif r < 0.75:
                any_list = self.pick(rnd.choice(["int[]", "S[]", "int[][]"]))
                end = f"{any_list}.length" if any_list and rnd.random() < 0.7 else str(rnd.randrange(12))
                self.put(pad, f"for (let {i} = {rnd.choice(['0', '0', '1', '-2'])}; {i} < {end}; {i}++) {{")
                self.vars.append((i, "int", False))
                self.block(pad + 1, d - 1, True)
                self.vars.pop()
            else:
                self.put(pad, f"let {i} = {rnd.randrange(4)}")
                self.put(pad, f"while ({i} < {rnd.randrange(12)} && {self.expr('boolean', 1)}) {{")
                self.vars.append((i, "int", False))
                self.put(pad + 1, f"{i} += {rnd.randrange(1, 3)}")
                self.block(pad + 1, d - 1, True)
                self.put(pad, "}")
                return
            self.put(pad, "}")
        elif k < 0.96 and loop:
            self.put(pad, f"if ({self.expr('boolean')}) {rnd.choice(['break', 'continue'])}")
        elif self.ret:
            self.put(pad, f"if ({self.expr('boolean')}) return {self.expr(self.ret, 1)}")

    def relay(self, pad):
        """Ints that get their values from each other, in this round or an earlier one, or keep what they had before the loop."""
        vs = [self.name("r") for _ in range(rnd.randrange(2, 5))]
        for v in vs:
            self.put(pad, f"let {v} = {rnd.choice(['0', '1', '3', '-5', self.expr('int', 0)])}")
        i = self.name("i")
        self.put(pad, f"for (let {i} = 0; {i} < {rnd.randrange(6)}; {i}++) {{")
        some = list(vs)
        for _ in range(rnd.randrange(2, 7)):
            value = rnd.choice(some) + rnd.choice(["", "", " + 1", " - 1", f" + ({rnd.choice(some)} & 3)"])
            r = rnd.random()
            if r < 0.25:
                some.append(self.name("c"))
                self.put(pad + 1, f"const {some[-1]} = {value}")
            elif r < 0.6:
                self.put(pad + 1, f"{rnd.choice(vs)} = {value}")
            elif r < 0.85:
                test = rnd.choice([f"{i} > {rnd.randrange(7)}", f"{rnd.choice(some)} < {rnd.randrange(-6, 6)}", self.expr("boolean", 1)])
                self.put(pad + 1, f"if ({test}) {rnd.choice([f'{rnd.choice(vs)} = {value}'] * 4 + ['continue', 'break'])}")
            else:
                j = self.name("i")
                self.put(pad + 1, f"for (let {j} = {rnd.randrange(3)}; {j} < 2; {j}++) {{ {rnd.choice(vs)} = {value} }}")
        self.put(pad, "}")
        # What the optimizer thinks it knows about them decides these.
        for v in vs:
            self.vars.append((v, "int", True))
            b = self.name("b")
            self.put(pad, f"const {b} = [{', '.join(f'{v} {op} {rnd.randrange(-6, 6)}' for op in ('<', '==', '>='))}]")
            self.vars.append((b, "boolean[]", False))

    def func(self, main=False):
        params = [(self.name("p"), rnd.choice(TYPES), rnd.random() < 0.5) for _ in range(0 if main else rnd.randrange(4))]
        refs = [m and rnd.random() < 0.5 for _, _, m in params]
        self.ret = None if main else rnd.choice(TYPES)
        self.vars = list(params)
        f = "main" if main else self.name("f")
        text = ", ".join(f"{'ref ' if ref else ''}{n}: {t}" for (n, t, _), ref in zip(params, refs))
        self.put(0, f"function {f}({text}) uses Console {{" if main else f"function {f}({text}): {self.ret} {{")
        if main:
            self.put(1, "let seen = 0")
            self.put(1, f"console.log(paths({rnd.randrange(2, 9)}, {self.expr('int', 0)}, seen), seen)")
            # A match can give back a list that outlives the call, even if an arm replaces the enum.
            self.put(1, f"let box = E.Many({self.ints(1)})")
            self.put(1, "let copy = contents(box)")
            self.put(1, f"copy.push({rnd.randrange(100)})")
            self.put(1, "console.log(copy, takeContents(box), box)")
        # A function that changes a parameter has to return it, or change a copy.
        for k, (n, t, m) in enumerate(params):
            if m and not refs[k] and t != self.ret:
                self.put(1, f"let {n}own = {n}")
                self.vars[k] = (f"{n}own", t, True)
        for _ in range(rnd.randrange(3, 9)):
            self.stmt(1, 3, False)
        if main:
            for v, t, _ in self.vars:
                self.put(1, f"console.log(hash({v}))" + (f"; console.log({v})" if t in ("int", "number", "string", "boolean") else ""))
        else:
            self.put(1, "return " + self.expr(self.ret))
        self.put(0, "}")
        self.funcs.append((f, [t for _, t, _ in params], self.ret, refs))


def run(*cmd, **env):
    return subprocess.run([str(c) for c in cmd], capture_output=True, text=True, timeout=20, env={**os.environ, **env})


why = ""
enough, count, failed, built, invalid = Enough(seconds, programs=50, built=2), 0, 0, 0, 0
with tempfile.TemporaryDirectory() as d:
    path = pathlib.Path(d) / f"p.{pathlib.Path(compiler).name}"
    while enough.more(programs=count - invalid, built=built):
        g = Gen()
        for _ in range(rnd.randrange(1, 5)):
            g.func()
        g.func(main=True)
        path.write_text(rnd.choice(["", "const FLOAT_BITS = 32\n"]) + HEAD + "\n".join(g.out) + "\n")
        want = run(compiler, "run", path, SKIP_OPTIMIZER="1")
        count += 1
        if re.search(r"\d+ errors?\n$", want.stdout + want.stderr):
            invalid += 1
            why = why or (want.stdout + want.stderr)
            continue
        failed += f"{path}:" in want.stderr
        got = {"optimized": run(compiler, "run", path)}
        if count % 20 == 1:
            built += 1
            out = run(compiler, "build", path, "-o", f"{d}/built")
            assert out.returncode == 0 and not (out.stdout + out.stderr).strip(), out
            got["built"] = run(f"{d}/built")
        for how, text in got.items():
            if not same(want, text, how == "built"):
                keep = pathlib.Path(tempfile.gettempdir()) / f"fuzz_opt_{seed}_{count}.{pathlib.Path(compiler).name}"
                keep.write_text(path.read_text())
                sys.exit(f"{how} differs for {keep}\nwithout the optimizer:\n{want.returncode} {(want.stdout + want.stderr)[-600:]}\n{how}:\n{text.returncode} {(text.stdout + text.stderr)[-600:]}")
print(f"seed {seed}: {count} programs did the same with the optimizer. {failed} stopped with a failure, {invalid} weren't valid, and {built} were also built with clang {enough}")
assert invalid < count / 5, why
