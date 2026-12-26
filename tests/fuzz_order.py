"""Random programs about what happens when, how often, and to which variable: inner variables with the name of an outer one,
places with an index that does something, `return` in functions inside of loops and the other way round, and `??`. Many of these
become other code before anything is checked. Each program is also written in Python, where every variable has a name of its own
and every index is looked up once. That says what is right, for the optimizer, without it, and now and then after clang.

usage: fuzz_order.py COMPILER SEED SECONDS"""
import copy, io, os, pathlib, random, subprocess, sys, tempfile, time
from collections import Counter
from enough import Enough, LONGER

compiler, seed, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
rnd = random.Random(seed)
ext = pathlib.Path(compiler).name
NAMES = ["x", "y", "xs", "rows", "n"]
HEAD = """
function say(ref log: int[], k: int): int { log.push(k); return k }
function bump(ref n: int): int { n = (n + 1) % 1000; return n }
function more(ref xs: int[], k: int): int { if (xs.length < 12) xs.push(k); return k }
function down(x: int, y: int): int { return y - x }
function odd(x: int, y: int): int { return x % 2 == y % 2 ? x * 1 - y * 1 : y % 2 - x % 2 }
"""
from functools import cmp_to_key
ORDERS = {"down": lambda x, y: y - x, "odd": lambda x, y: x - y if x % 2 == y % 2 else y % 2 - x % 2}


def say(log, k):
    log.append(k)
    return k


def splice(xs, i, count):
    i = max(i + len(xs), 0) if i < 0 else min(i, len(xs))
    del xs[i:i + count]


def order(xs, by):
    xs.sort(key=cmp_to_key(by))


class Var:
    def __init__(self, name, py, ty, change):
        self.name, self.py, self.ty, self.change = name, py, ty, change


class Writer:
    def __init__(self):
        self.count, self.used = 0, Counter()

    def new(self):
        self.count += 1
        return f"V[{self.count}]"

    def seen(self, scope, ty, change=False):
        """The variables that no inner one hides."""
        last = {v.name: v for v in scope}
        return [v for v in last.values() if v.ty == ty and (v.change or not change)]

    def int(self, scope):
        some = self.seen(scope, "int")
        r = rnd.random()
        if some and r < 0.5:
            a, b = rnd.choice(some), rnd.choice(some)
            k = rnd.randrange(9)
            return rnd.choice([(a.name, a.py), (f"({a.name} * {k} + {b.name}) % 1000", f"({a.py} * {k} + {b.py}) % 1000")])
        lists = self.seen(scope, "int[]")
        if lists and r < 0.65:
            v = rnd.choice(lists)
            return f"{v.name}.length", f"len({v.py})"
        k = rnd.randrange(100)
        if r < 0.75:
            return f"say(log, {k})", f"say(log, {k})"
        if r < 0.85:
            self.used["fallback"] += 1
            key = rnd.choice("ab")
            return f'(m["{key}"] ?? say(log, {k}))', f'(m["{key}"] if "{key}" in m else say(log, {k}))'
        return str(k), str(k)

    def place(self, scope, change=True):
        """A list in a variable, or a row whose index does something. In Python the index goes into a variable first."""
        lists, rows = self.seen(scope, "int[]", change), self.seen(scope, "int[][]", change)
        if rows and (not lists or rnd.random() < 0.6):
            v, k, at = rnd.choice(rows), rnd.randrange(3), self.new()
            self.used["index"] += 1
            return f"{v.name}[say(log, {k})]", [f"{at} = say(log, {k})"], f"{v.py}[{at}]", v
        if lists:
            v = rnd.choice(lists)
            return v.name, [], v.py, v
        return None

    def body(self, scope, depth, inside, back, own=()):
        """Some statements. `inside` says that a loop is around them, and `back` that a function is."""
        a, b, scope, here = [], [], scope[:], set(own)
        for _ in range(rnd.randrange(1, 4 if depth else 9)):
            r = rnd.random()
            if r < 0.15:
                free = [n for n in NAMES if n not in here]
                if not free:
                    continue
                name, py = rnd.choice(free), self.new()
                self.used["hidden"] += any(v.name == name for v in scope)
                if rnd.random() < 0.6:
                    x, y = self.int(scope)
                    ty = "int"
                else:
                    ks = [rnd.randrange(50) for _ in range(rnd.randrange(1, 4))]
                    x = y = str(ks)
                    ty = "int[]"
                a.append(f"let {name}: {ty} = {x}")
                b.append(f"{py} = {y}")
                here.add(name)
                scope.append(Var(name, py, ty, True))
            elif r < 0.35:
                self.change(scope, a, b)
            elif r < 0.41:
                self.store(scope, a, b)
            elif r < 0.5 and (inside or back):
                x, y = self.int(scope)
                k = rnd.randrange(2, 4)
                end = rnd.choice(["break", "continue"] * inside + ["return"] * (4 if inside else 2) * back)
                self.used["return in a loop" if end == "return" and inside else end] += 1
                a.append(f"if ({x} % {k} == 0) {end}")
                b.append(f"if {y} % {k} == 0: {end}")
            elif r < 0.6 and depth < 3:
                x, y = self.body(scope, depth + 1, inside, back)
                a += ["{", *x, "}"]
                b += ["if True:", *indent(y)]
            elif depth < 3:
                self.loop(scope, depth, back, a, b)
        return a, b or ["pass"]

    def change(self, scope, a, b):
        r = rnd.random()
        ints = self.seen(scope, "int", True)
        if r < 0.4 and ints:
            v = rnd.choice(ints)
            x, y = self.int(scope)
            if rnd.random() < 0.5:
                a.append(f"{v.name} = ({v.name} + {x}) % 1000")
                b.append(f"{v.py} = ({v.py} + {y}) % 1000")
            else:
                a.append(f"{v.name} = {x}")
                b.append(f"{v.py} = {y}")
            return
        found = self.place(scope)
        if not found:
            return
        x, first, y, v = found
        kind = rnd.choice(["push", "take", "take", "splice", "splice", "sort", "at"])
        self.used[kind] += 1
        # A place that is used twice here is written with a plain index, except in what is tested.
        plain = v.name + (f"[{first[0].rsplit(' ', 1)[1][:-1]}]" if first else "")
        if kind == "push":
            k = rnd.randrange(100)
            a.append(f"if ({plain}.length < 12) {x}.push({k})")
            b += [f"if len({self.again(first, y)}) < 12:", *indent([*first, f"{y}.append({k})"])]
        elif kind == "take":
            how, i = rnd.choice([("pop", "-1"), ("shift", "0")])
            out = self.new()
            if rnd.random() < 0.3:
                a.append(f"if ({plain}.length > 0) {x}.{how}()")
                b += [f"if len({self.again(first, y)}) > 0:", *indent([*first, f"{y}.pop({i})"])]
            else:
                a.append(f"if ({plain}.length > 0) {{ const taken = {x}.{how}(); log.push(taken + 1000) }}")
                b += [f"if len({self.again(first, y)}) > 0:", *indent([*first, f"{out} = {y}.pop({i})", f"log.append({out} + 1000)"])]
        elif kind == "splice":
            i, count = rnd.randrange(-4, 6), rnd.choice([1, 1, 0, 2])
            p, q = rnd.choice([(str(i), str(i)), (f"say(log, {i})", f"say(log, {i})")])
            a.append(f"{x}.splice({p}, {count})")
            b += [*first, f"splice({y}, {q}, {count})"]
        elif kind == "sort":
            by = rnd.choice(["down", "odd", "names"])
            if by == "names":
                p, q = rnd.sample(NAMES + ["sortFrom", "sortI"], 2)
                a.append(f"{x}.sort(({p}, {q}) => {q} % 10 - {p} % 10 || {p} - {q})")
                b += [*first, f"{y}.sort(key=lambda k: (-(k % 10), k))"]
            else:
                a.append(f"{x}.sort({by})")
                b += [*first, f"order({y}, ORDERS['{by}'])"]
        else:
            i = rnd.randrange(-3, 3)
            p, q = rnd.choice([(str(i), str(i)), (f"say(log, {i})", f"say(log, {i})")])
            a.append(f"if ({plain}.length > 2) log.push({x}.at({p}))")
            b += [f"if len({self.again(first, y)}) > 2:", *indent([*first, f"log.append({y}[{q}])"])]

    def act(self, scope, b):
        """A value that can change something. What happens goes into `b`, in TypeScript's order, and then a new name holds the value."""
        at, k = self.new(), rnd.randrange(3)
        ints, lists = self.seen(scope, "int", True), self.seen(scope, "int[]", True)
        kind = rnd.choice(["say", "read", "bump", "bump", "more", "more"])
        if kind == "bump" and ints:
            v = rnd.choice(ints)
            b += [f"{v.py} = ({v.py} + 1) % 1000", f"{at} = {v.py}"]
            return f"bump({v.name})", at
        if kind == "more" and lists:
            v = rnd.choice(lists)
            b += [f"if len({v.py}) < 12: {v.py}.append({k})", f"{at} = {k}"]
            return f"more({v.name}, {k})", at
        if kind == "read" and ints:
            v = rnd.choice(ints)
            b.append(f"{at} = {v.py}")
            return v.name, at
        b.append(f"{at} = say(log, {k})")
        return f"say(log, {k})", at

    def store(self, scope, a, b):
        """The list, the index, what was there, the value, and then it is stored."""
        lists, rows = self.seen(scope, "int[]", True), self.seen(scope, "int[][]", True)
        if not lists or not rows:
            return
        self.used["store"] += 1
        third = lambda x: f"(({x}) % 3 + 3) % 3"
        do = []
        if rnd.random() < 0.4:
            v = rnd.choice(rows)
            i, at = self.act(scope, do)
            do.append(f"{at} = {third(at)}")
            x, y, length = f"{v.name}[{third(i)}]", f"{v.py}[{at}]", None
        else:
            v = rnd.choice(lists)
            x, y, length = v.name, v.py, f"{v.name}.length > 2"
        kind = rnd.choice(["=", "+=", "|=", "push", "splice"]) if length else rnd.choice(["push", "splice"])
        if kind == "push":
            value, got = self.act(scope, do)
            line = f"{x}.push({value})"
            do.append(f"{y}.append({got})")
            length, test = f"{v.name}.length < 12", f"len({v.py}) < 12"
        elif kind == "splice":
            i, at = self.act(scope, do)
            one, first = self.act(scope, do)
            two, second = self.act(scope, do)
            line = f"{x}.splice({third(i)}, 2, {one}, {two})"
            do += [f"{at} = {third(at)}", f"{y}[{at}:{at} + 2] = [{first}, {second}]"]
            length, test = f"{v.name}.length < 12", f"len({v.py}) < 12"
        else:
            i, at = self.act(scope, do)
            do.append(f"{at} = {third(at)}")
            old = self.new()
            if kind != "=":
                do.append(f"{old} = {y}[{at}]")
            value, got = self.act(scope, do)
            line = f"{x}[{third(i)}] {kind} {value}"
            do.append(f"{y}[{at}] = {got}" if kind == "=" else f"{y}[{at}] = {old} {kind[0]} {got}")
            test = f"len({v.py}) > 2"
        a.append(f"if ({length}) {line}")
        b += [f"if {test}:", *indent(do)]

    def again(self, first, y):
        """The same place, before its index has been looked up."""
        return y if not first else y.rsplit("[V[", 1)[0] + "[" + first[0].rsplit(" ", 1)[1][:-1] + "]"

    def loop(self, scope, depth, back, a, b):
        rows = self.seen(scope, "int[][]", True)
        if rows and rnd.random() < 0.25:
            v = rnd.choice(rows)
            x, first, y, ty = v.name, [], v.py, "int[]"
        else:
            found = self.place(scope)
            if not found:
                return
            x, first, y, v = found
            ty = "int"
        name, i, item, changes, each = rnd.choice(NAMES), self.new(), self.new(), rnd.random() < 0.6, rnd.random() < 0.5
        if first or name == v.name:
            changes = False  # Only the items of a list with a name can change, and not if they have that name too.
        self.used["hidden"] += any(v.name == name for v in scope)
        self.used["changed items"] += changes
        # What the loop goes through stays there, and only grows. Its item is a part of it.
        around = [Var(w.name, w.py, w.ty, w.change and w is not v) for w in scope]
        me = Var(name, f"{y}[{i}]" if changes else item, ty, changes)
        p, q = self.body(around + [me], depth + 1, not each, each or back, [name] if each else [])
        if changes:
            # It has to be this variable, and not an inner one, so this comes first.
            if ty == "int":
                c, e = self.int(around + [me])
                p, q = [f"{name} = {c}", *p], [f"{me.py} = {e}", *q]
            else:
                p, q = [f"if ({name}.length < 12) {name}.push(7)", *p], [f"if len({me.py}) < 12: {me.py}.append(7)", *q]
            if ty == "int" and v.name != name and rnd.random() < 0.4 and not first:
                self.used["grows"] += 1
                p, q = [f"if ({v.name}.length < 12) {v.name}.push(5)", *p], [f"if len({y}) < 12: {y}.append(5)", *q]
        head = f"{x}.forEach({name} => {{" if each else f"for (const {name} of {x}) {{"
        a += [head, *p, "})" if each else "}"]
        self.used["forEach"] += each
        b += first
        run = [f"def f{i[2:-1]}():", *indent(["global V, log, m", *q]), f"f{i[2:-1]}()"] if each else q
        if changes:
            b += [f"for {i} in range(len({y})):", *indent(run)]
        else:
            b += [f"for {item} in copy.deepcopy({y}):", *indent(run)]


def indent(lines):
    return ["  " + l for l in lines]


def run(path, *how, **env):
    r = subprocess.run([compiler, *how, path], capture_output=True, text=True, timeout=30, env={**os.environ, **env})
    return r.stdout + r.stderr


# How often each of these has to come up in a hundred programs, and never less than ten times in all. Which ones a short run has is
# chance, so it goes on until all are there. If a thousand programs or the time that a busy computer gets don't bring them, that is a fault.
KINDS = {k: 5 for k in ("hidden", "store", "index", "changed items", "grows", "forEach", "return", "fallback", "take", "splice", "sort", "at")}
KINDS["return in a loop"] = 2.5
LEAST, MOST = 10, 1000


def rare():
    return [k for k, share in KINDS.items() if used[k] < max(LEAST, count * share / 100)]


def longer():
    return bool(rare()) and count < MOST and time.time() < enough.end + LONGER


enough = Enough(seconds, programs=100)
count = clang = 0
used = Counter()
with tempfile.TemporaryDirectory() as d:
    path = pathlib.Path(d) / f"main.{ext}"
    while enough.more(programs=count) or longer():
        w = Writer()
        scope = [Var("n", w.new(), "int", True), Var("xs", w.new(), "int[]", True), Var("rows", w.new(), "int[][]", True)]
        a, b = w.body(scope, 0, False, False, ["n", "xs", "rows"])
        start = [5, [1, 2, 3], [[4, 5], [6, 7, 8], [9]]]
        path.write_text(HEAD + "function main() uses Console {\n  let log: int[] = []\n  const m: Record<string, int> = { a: 77 }\n"
            + "".join(f"  let {v.name}: {v.ty} = {x}\n" for v, x in zip(scope, start)) + "\n".join(indent(a)) + "\n  console.log(n, xs, rows, log)\n}\n")
        space = {"V": dict(enumerate(copy.deepcopy(start), 1)), "log": [], "m": {"a": 77}, "say": say, "splice": splice, "order": order, "ORDERS": ORDERS, "copy": copy}
        try:
            exec("\n".join(b), space)
        except (IndexError, RecursionError) as e:
            sys.exit(f"seed {seed}: the test itself is wrong: {e!r}\n" + "\n".join(b))
        if len(space["log"]) > 100000:
            continue
        V = space["V"]
        want = f"{V[1]} {V[2]} {V[3]} {space['log']}\n"
        ways = [("the optimizer", ["run"], {}), ("no optimizer", ["run"], {"SKIP_OPTIMIZER": "1"})]
        for what, how, env in ways:
            got = run(path, *how, **env)
            if got != want:
                keep = pathlib.Path(tempfile.gettempdir()) / f"fuzz_order_{seed}.{ext}"
                keep.write_text(path.read_text())
                sys.exit(f"seed {seed}, program {count}, {what}: it is in {keep}\nwanted {want[-900:]}\ngot    {got[-900:]}\nin Python:\n" + "\n".join(b)[:3000])
        if count % 40 == 7:
            out = pathlib.Path(d) / "main"
            subprocess.run([compiler, "build", path, "-o", out], check=True, capture_output=True, timeout=60)
            got = subprocess.run([out], capture_output=True, text=True, timeout=30).stdout
            assert got == want, f"seed {seed}, program {count}, after clang"
            clang += 1
        used += w.used
        count += 1
assert not rare(), f"rare: {rare()} in {count} programs, with {used}"
print(f"seed {seed}: {count} programs did what Python did, {clang} also after clang, with {used['hidden']} hidden names, {used['index']} indices that do something and {used['return'] + used['return in a loop']} returns in `forEach` {enough}")
