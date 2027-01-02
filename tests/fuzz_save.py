"""A value that one version of the code saved, and another one reads. Both have random types: the second one has fields and cases that
moved, went, came, or have another type now. This keeps the value in Python too, and does there what `restore` says it does.
Usage: python3 tests/fuzz_save.py SEED SECONDS. Give it a folder as a third argument to keep the programs."""
import collections, copy, json, os, pathlib, random, shutil, subprocess, sys, tempfile, time
from enough import LONGER, Enough

seed, seconds = int(sys.argv[1]), float(sys.argv[2])
rnd = random.Random(seed)
root = pathlib.Path(__file__).resolve().parent.parent
name = next(l.split('"')[1] for l in (root / "Cargo.toml").read_text().splitlines() if l.startswith("name"))
seen = collections.Counter()

# Types are "int", "number", "boolean", "string", ("list", item), ("map", key, value), and ("type", name).
# A program has {name: ("struct", [(field, type)]) or ("enum", [(case, [type])])}, in an order in which each only needs earlier ones.
PLAIN = ["int", "number", "boolean", "string"]


def some_type(known, all_names, keys, deep=0):
    r = rnd.random()
    if r < 0.4 or deep > 2:
        return rnd.choice(PLAIN)
    if r < 0.6:
        # Inside of a list, a type can also contain itself.
        return ("list", some_type(all_names, all_names, keys, deep + 1))
    if r < 0.75:
        return ("map", rnd.choice(["int", "string"] + [("type", k) for k in keys]), some_type(all_names, all_names, keys, deep + 1))
    return ("type", rnd.choice(known)) if known else rnd.choice(PLAIN)


def program():
    names, types = [f"T{i}" for i in range(rnd.randrange(2, 6))] + ["World"], {}
    keys = [n for n in names[:-1] if rnd.random() < 0.3]
    for i, n in enumerate(names):
        if n in keys:
            types[n] = ("enum", [(f"C{k}", []) for k in range(rnd.randrange(1, 6))])
        elif n != "World" and rnd.random() < 0.4:
            types[n] = ("enum", [(f"C{k}", [some_type(names[:i], names[:-1], keys) for _ in range(rnd.choice([0, 0, 1, 1, 2, 3]))]) for k in range(rnd.randrange(1, 5))])
        else:
            least = 2 if n == "World" else 0
            types[n] = ("struct", [(f"f{k}", some_type(names[:i], names[:-1], keys)) for k in range(rnd.randrange(least, 7))])
    return types, keys


def changed(types, keys):
    """The next version of the code."""
    names, new, now = list(types), {}, {}
    for n in names:
        now[n] = n + "x" if n != "World" and rnd.random() < 0.08 else n
        seen["a type with another name"] += now[n] != n

    def again(t):
        if isinstance(t, str):
            return t
        return ("type", now[t[1]]) if t[0] == "type" else (t[0], *map(again, t[1:]))
    for i, n in enumerate(names):
        kind, parts = types[n]
        known, everyone, new_keys = [now[x] for x in names[:i]], [now[x] for x in names[:-1]], [now[k] for k in keys]
        other = lambda: some_type(known, everyone, new_keys)
        parts = [(p, again(t)) for p, t in parts] if kind == "struct" else [(p, [again(t) for t in ts]) for p, ts in parts]
        if len(parts) > 1 and rnd.random() < 0.4:
            parts.pop(rnd.randrange(len(parts)))
            seen[f"a part of a {kind} is gone"] += 1
        if rnd.random() < 0.3:
            fresh = other() if kind == "struct" else [] if n in keys else [other() for _ in range(rnd.randrange(3))]
            parts.insert(rnd.randrange(len(parts) + 1), ("fresh" if kind == "struct" else "Fresh", fresh))
            seen[f"a new part of a {kind}"] += 1
        if rnd.random() < 0.3:
            rnd.shuffle(parts)
            seen[f"another order in a {kind}"] += 1
        if parts and n not in keys and rnd.random() < 0.25:
            k = rnd.randrange(len(parts))
            p, t = parts[k]
            if kind == "struct":
                parts[k] = (p, other())
            else:
                parts[k] = (p, (t + [other()]) if not t or rnd.random() < 0.4 else t[:-1] if rnd.random() < 0.5 else [other()] + t[1:])
            seen[f"another type in a {kind}"] += 1
        new[now[n]] = (kind, parts)
    return new, new_keys


def fits(types):
    """A struct holds at most 64 values, with those of the structs and enums inside of it."""
    size = {}
    for n, (kind, parts) in types.items():
        of = lambda t: 1 if isinstance(t, str) or t[0] == "list" else 2 if t[0] == "map" else size[t[1]]
        size[n] = sum(of(t) for _, t in parts) if kind == "struct" else 1 + sum(of(t) for _, ts in parts for t in ts)
    return max(size.values()) <= 64


def value(types, t, deep=0):
    """Structs are dicts, enums (number of the case, values), lists lists, and maps lists of pairs in the order of the keys."""
    few = rnd.choice([0, 1, 2, 3]) if deep < 5 else 0
    if t == "int":
        return rnd.choice([0, 1, -1, 63, 64, -64, -65, 8191, 8192, 2**31, -(2**53), 2**62, 2**63 - 1, -(2**63), rnd.randrange(-300, 300)])
    if t == "number":
        return rnd.choice([0.0, 0.5, -1.25, 1024.75, float(rnd.randrange(-99, 99)) / 4])
    if t == "boolean":
        return rnd.random() < 0.5
    if t == "string":
        return "".join(rnd.choice(["a", "b", "\n", '"', "é", " ", "long text " * 9]) for _ in range(rnd.randrange(5)))
    if t[0] == "list":
        return [value(types, t[1], deep + 1) for _ in range(few)]
    if t[0] == "map":
        pairs = {}
        for _ in range(few):
            k = value(types, t[1], 9)
            pairs[k if isinstance(k, (int, str)) else k[0]] = (k, value(types, t[2], deep + 1))
        return ordered(list(pairs.values()))
    kind, parts = types[t[1]]
    if kind == "struct":
        return {p: value(types, x, deep + 1) for p, x in parts}
    # Where it gets deep, only the cases with the least in them.
    k = rnd.randrange(len(parts)) if deep < 5 else min(range(len(parts)), key=lambda k: len(parts[k][1]))
    return (k, [value(types, x, deep + 1) for x in parts[k][1]])


def ordered(pairs):
    return sorted(pairs, key=lambda p: p[0].encode() if isinstance(p[0], str) else p[0] if isinstance(p[0], int) else p[0][0])


def empty(types, t):
    if isinstance(t, str):
        return {"int": 0, "number": 0.0, "boolean": False, "string": ""}[t]
    if t[0] != "type":
        return []
    kind, parts = types[t[1]]
    return {p: empty(types, x) for p, x in parts} if kind == "struct" else (0, [empty(types, x) for x in parts[0][1]])


def restore(old, a, x, new, b, place):
    """What `x` of the type `a` becomes as a `b`, where `place` was before."""
    # A type is the same if it is called the same.
    if a != b or not isinstance(a, str) and a[0] == "type" and old[a[1]][0] != new[b[1]][0]:
        return place
    if isinstance(a, str):
        return x
    if a[0] == "list":
        return [restore(old, a[1], i, new, b[1], empty(new, b[1])) for i in x]
    if a[0] == "map":
        gone = object()
        pairs = [(restore(old, a[1], k, new, b[1], gone), restore(old, a[2], v, new, b[2], empty(new, b[2]))) for k, v in x]
        seen["a key that is gone"] += any(k is gone for k, _ in pairs)
        return ordered([p for p in pairs if p[0] is not gone])
    (kind, had), (_, has) = old[a[1]], new[b[1]]
    if kind == "struct":
        types = dict(had)
        return {p: restore(old, types[p], x[p], new, t, place[p]) if p in types else place[p] for p, t in has}
    k = next((k for k, c in enumerate(has) if c[0] == had[x[0]][0]), None)
    if k is None:
        seen["a case that is gone"] += 1
        return place
    # The same case in the value before also has something for what is new in it.
    before = isinstance(place, tuple) and place[0] == k
    seen["the same case before"] += before and len(has[k][1]) > 0
    parts = list(place[1]) if before else [empty(new, t) for t in has[k][1]]
    for i, (ta, tb) in enumerate(zip(had[x[0]][1], has[k][1])):
        parts[i] = restore(old, ta, x[1][i], new, tb, parts[i])
    return (k, parts)


def show(types, t, x):
    """As Rust writes it."""
    if t == "string":
        return json.dumps(x, ensure_ascii=False)
    if isinstance(t, str):
        return str(x).lower() if t == "boolean" else repr(x)
    if t[0] == "list":
        return "[" + ", ".join(show(types, t[1], i) for i in x) + "]"
    if t[0] == "map":
        return "{" + ", ".join(f"{show(types, t[1], k)}: {show(types, t[2], v)}" for k, v in x) + "}"
    kind, parts = types[t[1]]
    if kind == "struct":
        return t[1] + (" { " + ", ".join(f"{p}: {show(types, q, x[p])}" for p, q in parts) + " }" if parts else "")
    case, ts = parts[x[0]]
    return case + ("(" + ", ".join(show(types, q, i) for q, i in zip(ts, x[1])) + ")" if ts else "")


def written(t):
    if isinstance(t, str):
        return t
    return {"list": lambda: written(t[1]) + "[]", "map": lambda: f"Record<{written(t[1])}, {written(t[2])}>", "type": lambda: t[1]}[t[0]]()


def code(types, x):
    out = []
    for n, (kind, parts) in types.items():
        if kind == "struct":
            out.append(f"type {n} = {{ " + ", ".join(f"{p}: {written(t)}" for p, t in parts) + " }")
        else:
            out.append(f"enum {n} {{ " + ", ".join(p + (f"({', '.join(map(written, ts))})" if ts else "") for p, ts in parts) + " }")
    lines = []

    def make(t, x):
        """The code of a value. Lists, maps and structs get a variable, so that their type is known."""
        if t == "string":
            return json.dumps(x, ensure_ascii=False)
        if t == "int":
            return "(-9223372036854775807 - 1)" if x == -(2**63) else str(x)
        if isinstance(t, str):
            return str(x).lower() if t == "boolean" else repr(x)
        if t[0] == "type" and types[t[1]][0] == "enum":
            case, ts = types[t[1]][1][x[0]]
            return f"{t[1]}.{case}" + (f"({', '.join(make(q, i) for q, i in zip(ts, x[1]))})" if ts else "")
        after = []
        if t[0] == "list":
            text = "[" + ", ".join(make(t[1], i) for i in x) + "]"
        elif t[0] == "map":
            text, after = "{}", [(make(t[1], k), make(t[2], v)) for k, v in rnd.sample(x, len(x))]
        else:
            text = "{ " + ", ".join(f"{p}: {make(q, x[p])}" for p, q in types[t[1]][1]) + " }"
        v = f"v{len(lines)}"
        lines.append(f"  {'let' if after else 'const'} {v}: {written(t)} = {text}")
        lines.extend(f"  {v}[{k}] = {i}" for k, i in after)
        return v
    result = make(("type", "World"), x)
    return "\n".join(out + ["function make(): World {"] + lines + [f"  return {result}", "}"]) + "\n"


def main():
    env = {**os.environ}
    build = subprocess.run(["cargo", "build", "-q", "--release", "--manifest-path", root / "tests/built/Cargo.toml", "--features", "live", "--bin", "save"], capture_output=True, text=True, env=env)
    if build.returncode:
        sys.exit(build.stderr[-2000:])
    binary = pathlib.Path(env.get("CARGO_TARGET_DIR", root / "tests/built/target")) / "release" / ("save.exe" if os.name == "nt" else "save")
    count, enough = 0, Enough(seconds, values=200)
    started = time.time()
    # Each of these has to come often enough. Chance alone can leave one out, so it goes on for a while until they all came.
    def too_rare():
        return [k for k in ["a type with another name", "a part of a struct is gone", "a part of a enum is gone", "a new part of a struct", "a new part of a enum", "another order in a struct",
        "another order in a enum", "another type in a struct", "another type in a enum", "a key that is gone", "a case that is gone", "the same case before"] if seen[k] < count / 200]
    world = ("type", "World")
    while enough.more(values=count) or too_rare() and time.time() < started + seconds + LONGER:
        d = pathlib.Path(sys.argv[3] if len(sys.argv) > 3 else tempfile.mkdtemp())
        for i in range(50):
            while True:
                old, keys = program()
                new, _ = changed(old, keys)
                if fits(old) and fits(new):
                    break
            x, place = value(old, world), value(new, world)
            at = d / str(i)
            # A save knows its types by their file, so both versions have the same one.
            for version, text in (("old", code(old, x)), ("new", code(new, place))):
                (at / version).mkdir(parents=True, exist_ok=True)
                (at / version / f"rules.{name}").write_text(text)
            wants = [show(old, world, x), show(new, world, restore(old, world, x, new, world, empty(new, world))), show(new, world, restore(old, world, x, new, world, copy.deepcopy(place)))]
            (at / "want").write_text("\n".join(wants) + "\n")
        r = subprocess.run([binary, d], capture_output=True, text=True)
        if r.returncode or r.stdout.strip() != "50":
            sys.exit(f"seed {seed}, kept in {d}: {(r.stdout + r.stderr)[:3000]}")
        count += 50
        if len(sys.argv) > 3:
            break
        shutil.rmtree(d)
    rare = too_rare()
    if rare and len(sys.argv) < 4:
        sys.exit(f"these came too rarely in {count} values: { {k: seen[k] for k in rare} }")
    print(f"seed {seed}: {count} saved values were right in changed code, and in the same {enough}")


main()
