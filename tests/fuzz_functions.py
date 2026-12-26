"""Writes random programs in which functions get other functions, and the same with the code of all
of them written out in the place of each call. Both have to say the same.

usage: fuzz_functions.py COMPILER SEED SECONDS"""
import os, pathlib, random, subprocess, sys, tempfile, time
from enough import Enough

compiler, seed, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
rnd = random.Random(seed)
ext = pathlib.Path(compiler).name

LIBRARY = """
type Bat = { hp: int, name: string, bag: int[] }
enum Batch<T> { Items(T[]), Empty }
function visit<T>(batch: Batch<T>, f: (x: T) => void) {
  match (batch) { Items(xs) => { for (const x of xs) f(x) }, Empty => {} }
}
function each<T>(xs: T[], f: (x: T) => void) { for (const x of xs) f(x) }
function passed<T>(xs: T[], f: (x: T) => void) { each(xs, f) }
function wrapped<T>(xs: T[], f: (x: T) => void) { each(xs, x => f(x)) }
function change<T>(ref xs: T[], f: (ref x: T) => void) { for (const x of xs) f(x) }
function changeAt<T>(ref xs: T[], i: int, f: (ref x: T) => void) {
  if (i >= xs.length) return
  f(xs[i])
  changeAt(xs, i + 1, f)
}
function mapped<T, U>(xs: T[], f: (x: T) => U): U[] {
  let out: U[] = []
  for (const x of xs) out.push(f(x))
  return out
}
function mapped2<T, U>(xs: T[], f: (x: T) => U): U[] { return mapped(xs, f) }
function folded<T, A>(xs: T[], i: int, a: A, f: (a: A, x: T) => A): A { return i >= xs.length ? a : folded(xs, i + 1, f(a, xs[i]), f) }
function rangeEach(lo: int, hi: int, f: (i: int) => void) {
  if (lo >= hi) return
  const mid = (lo + hi) >> 1
  rangeEach(lo, mid, f)
  f(mid)
  rangeEach(mid + 1, hi, f)
}
function times(n: int, f: (i: int) => void) { for (let i = 0; i < n; i++) f(i) }
function both<T>(x: T, f: (x: T) => void, g: (x: T) => void) {
  f(x)
  g(x)
}
function until(n: int, f: (i: int) => boolean): int {
  let i = 0
  while (i < n && !f(i)) i++
  return i
}
"""
ITEMS = {"int[]": "int", "string[]": "string", "Bat[]": "Bat"}


class Writer:
    """Writes one program in both ways at the same time."""
    def __init__(self):
        self.names = 0

    def new(self, what="v"):
        self.names += 1
        return f"{what}{self.names}"

    def value(self, t, scope):
        """An expression of type `t`, which is the same in both programs."""
        some = [n for n, u, _ in scope if u == t]
        if some and rnd.random() < 0.6:
            return rnd.choice(some)
        n = rnd.randrange(9)
        if t == "int":
            bats = [n for n, u, _ in scope if u == "Bat"]
            lists = [n for n, u, _ in scope if u in ITEMS]
            choices = [str(n)]
            if some:
                choices += [f"({rnd.choice(some)} * {n} + {rnd.choice(some)}) % 1000"] * 2
            if bats:
                choices.append(rnd.choice(bats) + ".hp")
            if lists:
                choices.append(rnd.choice(lists) + ".length")
            return rnd.choice(choices)
        if t == "string":
            ints = [n for n, u, _ in scope if u in ("int", "Bat", "int[]")]
            return f'`{n}${{{rnd.choice(ints)}}}`.slice(0, 40)' if ints else f'"s{n}"'
        if t == "Bat":
            return f'{{ hp: {self.value("int", scope)}, name: "b{n}", bag: [{n}] }}'
        return "[" + ", ".join(self.value(ITEMS[t], scope) for _ in range(rnd.randrange(1, 4))) + "]"

    def simple(self, scope):
        """A statement that changes a variable."""
        some = [(n, t) for n, t, c in scope if c]
        if not some:
            return None
        n, t = rnd.choice(some)
        if t == "int":
            return f"{n} = ({n} * 3 + {self.value('int', scope)}) % 10007"
        if t == "string":
            return f"{n} = ({n} + {self.value('string', scope)}).slice(-30)"
        if t == "Bat":
            return rnd.choice([f"{n}.hp = ({n}.hp + {self.value('int', scope)}) % 1000", f"{n}.bag.push({self.value('int', scope)})", f"{n} = {self.value('Bat', scope)}"])
        return f"if ({n}.length < 30) {n}.push({self.value(ITEMS[t], scope)})"

    def body(self, scope, depth):
        """Some statements: how they are with functions, and without."""
        a, b, scope = [], [], scope[:]
        for _ in range(rnd.randrange(1, 4 if depth else 7)):
            r = rnd.random()
            if r < 0.25:
                n, t = self.new(), rnd.choice(["int", "string", "Bat", "int[]", "string[]", "Bat[]"])
                v, change = self.value(t, scope), rnd.random() < 0.7
                line = f"{'let' if change else 'const'} {n}: {t} = {v}"
                a.append(line)
                b.append(line)
                scope.append((n, t, change))
            elif r < 0.5 or depth > 2:
                line = self.simple(scope)
                if line:
                    a.append(line)
                    b.append(line)
            else:
                x, y, more = self.call(scope, depth)
                a += x
                b += y
                scope += more
        return a, b

    def function(self, scope, depth, params, change=False):
        """`(x) => { ... }`, and what is in it. Nothing outside can have the name of its parameters."""
        names = [self.new("x") for _ in params]
        inner = scope + [(n, t, change) for n, t in zip(names, params)]
        a, b = self.body(inner, depth + 1)
        head = names[0] if len(names) == 1 and rnd.random() < 0.7 else "(" + ", ".join(names) + ")"
        return names, inner, head, a, b

    def call(self, scope, depth):
        block = lambda lines: "{ " + "\n".join(lines) + " }"
        kind = rnd.randrange(8)
        listed = rnd.choice(list(ITEMS))
        item = ITEMS[listed]
        xs = self.value(listed, scope)
        dot = lambda f, x, rest: f"{f}({x}, {rest})" if x[0] == "[" or rnd.random() < 0.5 else f"{x}.{f}({rest})"
        if kind == 0:
            [x], _, head, a, b = self.function(scope, depth, [item])
            f = rnd.choice(["each", "passed", "wrapped", "visit"])
            source = f"Batch.Items({xs})" if f == "visit" else xs
            own = self.new()
            return [dot(f, source, f"{head} => {block(a)}")], [f"const {own}: {listed} = {xs}", f"for (const {x} of {own}) {block(b)}"], []
        if kind == 1:
            places = [(n, t) for n, t, c in scope if c and t in ITEMS]
            if not places:
                return [], [], []
            n, t = rnd.choice(places)
            # The function can't use what `change` changes.
            [x], _, head, a, b = self.function([s for s in scope if s[0] != n], depth, [ITEMS[t]], True)
            i = self.new("i")
            loop = f"for (let {i} = 0; {i} < {n}.length; {i}++) {{ let {x} = {n}[{i}]\n" + "\n".join(b) + f"\n{n}[{i}] = {x} }}"
            if rnd.random() < 0.5:
                return [f"changeAt({n}, 0, {head} => {block(a)})"], [loop], []
            return [dot("change", n, f"{head} => {block(a)}")], [loop], []
        if kind in (2, 3):
            [x], inner, head, a, b = self.function(scope, depth, [item])
            t = rnd.choice(["int", "string", "Bat"])
            v, out, own = self.value(t, inner), self.new(), self.new()
            back = "return " if rnd.random() < 0.5 else ""
            if t == "Bat":
                back = "return "
                a, b = a + [f"const r{out}: Bat = {v}"], b + [f"const r{out}: Bat = {v}"]
                v = "r" + out
            f = f"{head} => {v}" if not a else f"{head} => {block(a + [back + v])}"
            first = [f"const {out}: {t}[] = {dot(rnd.choice(['mapped', 'mapped2']), xs, f)}"]
            return first, [f"const {own}: {listed} = {xs}", f"let {out}: {t}[] = []", f"for (const {x} of {own}) {block(b + [f'{out}.push({v})'])}"], [(out, t + "[]", False)]
        if kind == 4:
            t = rnd.choice(["int", "string"])
            (acc, x), inner, _, a, b = self.function(scope, depth, [t, item])
            v, out, own, first = self.value(t, inner), self.new(), self.new(), self.value(t, scope)
            return ([f"const {out}: {t} = folded({xs}, 0, {first}, ({acc}, {x}) => {block(a + ['return ' + v])})"],
                [f"const {own}: {listed} = {xs}", f"let {out}: {t} = {first}", f"for (const {x} of {own}) {block([f'const {acc} = {out}'] + b + [f'{out} = {v}'])}"], [(out, t, False)])
        if kind == 5:
            [i], _, head, a, b = self.function(scope, depth, ["int"])
            n = rnd.randrange(7)
            call = rnd.choice(["times(", "rangeEach(0, "])
            return [f"{call}{n}, {head} => {block(a)})"], [f"for (const {i} of {list(range(n)) if n else '[0].slice(1)'}) {block(b)}"], []
        if kind == 6:
            # Two functions can't use what one of them changes, so the second one sees only constants.
            t = rnd.choice(["int", "string", "Bat"])
            [x], _, head, a, b = self.function(scope, depth, [t])
            [y], _, second, c, d = self.function([s for s in scope if not s[2]], depth, [t])
            v, own = self.value(t, [s for s in scope if not s[2]]), self.new()
            if t == "Bat":
                return [f"const {own}: Bat = {v}", f"both({own}, {head} => {block(a)}, {second} => {block(c)})"], [f"const {own}: Bat = {v}", block([f"const {x} = {own}"] + b), block([f"const {y} = {own}"] + d)], []
            return [f"both({v}, {head} => {block(a)}, {second} => {block(c)})"], [f"const {own} = {v}", block([f"const {x} = {own}"] + b), block([f"const {y} = {own}"] + d)], []
        [i], inner, head, a, b = self.function(scope, depth, ["int"])
        n, out, stop = rnd.randrange(1, 5), self.new(), self.value("int", inner)
        return ([f"const {out} = until({n}, {head} => {block(a + [f'return {stop} % 3 == 0'])})"],
            [f"let {out} = 0", f"while ({out} < {n}) {block([f'const {i} = {out}'] + b + [f'if ({stop} % 3 == 0) break', f'{out}++'])}"], [(out, "int", False)])


def run(code, d, name):
    path = pathlib.Path(d) / f"{name}.{ext}"
    path.write_text(code)
    r = subprocess.run([compiler, "run", path], capture_output=True, text=True, timeout=30, env=env)
    return r.stdout + r.stderr + str(r.returncode)


enough = Enough(seconds, programs=100)
count = lines = 0
with tempfile.TemporaryDirectory() as d:
    while enough.more(programs=count):
        env = {**os.environ, **({"SKIP_OPTIMIZER": "1"} if rnd.random() < 0.3 else {})}
        w = Writer()
        scope = [("n0", "int", True), ("s0", "string", True), ("b0", "Bat", True), ("p0", "Bat[]", True), ("k0", "int[]", True)]
        a, b = w.body(scope, 0)
        head = LIBRARY + 'function main() uses Console {\n  let n0 = 1\n  let s0 = "a"\n  let b0: Bat = { hp: 3, name: "b", bag: [] }\n  let p0: Bat[] = [b0, { ...b0, hp: 5 }]\n  let k0 = [1, 2, 3]\n  const old = k0\n'
        tail = "\nconsole.log(n0, s0, b0, p0, k0, old)\n}\n"
        want, got = run(head + "\n".join(b) + tail, d, "plain"), run(head + "\n".join(a) + tail, d, "functions")
        if got != want or not want.endswith("\n0"):
            for name in ("plain", "functions"):
                (pathlib.Path(tempfile.gettempdir()) / f"fuzz_functions_{seed}_{name}.{ext}").write_text((pathlib.Path(d) / f"{name}.{ext}").read_text())
            sys.exit(f"seed {seed}, program {count} differs. Both are in {tempfile.gettempdir()}\nwithout functions:\n{want[-600:]}\nwith:\n{got[-600:]}")
        count += 1
print(f"seed {seed}: {count} programs with functions as arguments did the same as with their code written out {enough}")
