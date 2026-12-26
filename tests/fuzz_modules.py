"""Splits programs into files that import from each other, at random, and compares their tests.

usage: fuzz_modules.py COMPILER SEED SECONDS"""
import pathlib, random, re, subprocess, sys, tempfile, time
from enough import Enough

compiler, seed, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
rnd = random.Random(seed)
root = pathlib.Path(__file__).resolve().parent.parent
ext = pathlib.Path(compiler).name
START = re.compile(r"^(?:export )?(function|type|interface|enum|const|test|never)\b[ (]*([\w.]*)")
# A type that needs no other one.
PLAIN = re.compile(r"(?:export )?(?:type|interface) (\w+)( = |\s*)(\{ (?:\w+: (?:int|number|string|boolean)(?:\[\])*(?:, )?)+ \})\s*")
# What the compiler looks for by name has to be in a file that nothing imports from.
FIXED = {"start", "update", "draw", "view", "step", "bot", "sound", "main"}


def pieces(text):
    """The definitions of a file, each with its name. A test has none. Comments stay with what follows."""
    out, lines, name = [], [], None
    for line in text.splitlines(True):
        m = START.match(line)
        if (m or line.startswith("//")) and name is not None:
            out.append((name, "".join(lines)))
            lines, name = [], None
        if m:
            name = "" if m[1] in ("test", "never") else m[2]
        lines.append(line)
    return out + [(name or "", "".join(lines))]


def outcome(path):
    r = subprocess.run([compiler, "test", path, "--no-cache", "--list"], capture_output=True, text=True, timeout=60)
    counts = re.search(r"\d+ failed, \d+ passed", r.stdout)
    assert counts, (r.stdout + r.stderr)[:2000]
    return sorted(l for l in r.stdout.splitlines() if l.startswith("pass ")), counts[0]


programs = ["tests/language", "tests/trees", "tests/change", "tests/generics", "tests/functions", "tests/lists", "examples/json/json", "examples/squeeze/squeeze", "examples/rocks/rocks", "examples/todo/todo", "examples/count/count"]
wants = {}
enough = Enough(seconds, programs=20)
count = files = decoys = same = 0
while enough.more(programs=count):
    program = rnd.choice(programs)
    source = root / f"{program}.{ext}"
    if program not in wants:
        with tempfile.TemporaryDirectory() as d:
            # Pictures and the like that it reads are next to it.
            (pathlib.Path(d) / source.name).write_text(source.read_text())
            wants[program] = outcome(d)
    all_pieces = pieces(source.read_text())
    # `Vec.add` goes where `Vec` goes.
    head = lambda n: n.split(".")[0]
    names = sorted({head(n) for n, _ in all_pieces if n})
    n = rnd.randrange(2, 7)
    where = {x: 0 if x in FIXED else rnd.randrange(n) for x in names}
    words = {x: re.compile(rf"\b{x}\b") for x in names}
    parts = [[] for _ in range(n)]
    for name, text in all_pieces:
        k = where[head(name)] if name else 0
        parts[k].append(re.sub(r"^(?=function|type|interface|enum|const)", "export ", text, flags=re.M) if name else text)
    # A file that nobody imports from can have types with the same fields as those of others.
    twins = [m for _, text in all_pieces if (m := PLAIN.fullmatch(text)) and rnd.random() < 0.5]
    with tempfile.TemporaryDirectory() as d:
        dirs = [pathlib.Path("."), pathlib.Path("a"), pathlib.Path("a/b")]
        paths = [rnd.choice(dirs) / f"part{k}" for k in range(n)]
        imports = 0
        for k in range(n):
            text = "".join(parts[k])
            uses = [x for x in names if where[x] != k and (words[x].search(text) or any(m[1] == x for m in twins))]
            top = ""
            for j in range(n):
                some = [x for x in uses if where[x] == j]
                rnd.shuffle(some)
                if some:
                    imports += 1
                    up = "../" * len(paths[k].parent.parts) or "./"
                    top += f'import {{ {", ".join(some)} }} from "{up}{paths[j].as_posix()}"\n'
            # Names that only others use can be something else in here.
            for x in names:
                if where[x] != k and x not in uses and x not in FIXED and rnd.random() < 0.3:
                    decoys += 1
                    text += f"\nfunction {x}(): int {{ return {decoys} }}\n" if x[0].islower() else f"\ntype {x} = {{ decoy{decoys}: int }}\n" if not x.isupper() else f"\nconst {x} = {decoys}\n"
            path = pathlib.Path(d) / f"{paths[k]}.{ext}"
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(top + text)
            files += 1
        if twins:
            same += len(twins)
            (pathlib.Path(d) / f"twins.{ext}").write_text("".join(f"type Twin{i} = {m[3]}\n" for i, m in enumerate(twins)))
        if not imports:
            # Then all files see each other, and a name can't be there twice.
            continue
        try:
            got = outcome(d)
            assert got == wants[program], f"{got}\ninstead of\n{wants[program]}"
        except AssertionError as e:
            keep = pathlib.Path(tempfile.gettempdir()) / f"fuzz_modules_{seed}_{count}"
            pathlib.Path(d).rename(keep) if not keep.exists() else None
            pathlib.Path(d).mkdir(exist_ok=True)
            sys.exit(f"{program} in {n} files, which are in {keep}:\n{e}")
    count += 1
print(f"seed {seed}: {count} programs did the same in {files} files, with {decoys} other things of the same names and {same} types with the same fields {enough}")
