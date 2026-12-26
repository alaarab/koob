"""Gives a program its own function or type with the name of each in the library, one after the other. What the library does stays the same.

usage: own_names.py COMPILER"""
import concurrent.futures, pathlib, re, subprocess, sys, tempfile

compiler = sys.argv[1]
root = pathlib.Path(__file__).resolve().parent.parent
ext = pathlib.Path(compiler).name
functions, types = {"map", "filter", "some", "every", "sum", "slice", "indexOf", "includes", "reverse", "reduce", "charCodeAt", "sortBy", "findIndex"}, {"Text", "Never", "Play", "Page"}
for file in ("prelude", "page"):
    text = (root / f"src/{file}.txt").read_text()
    # `Page.html` and the like are for programs.
    functions |= {n for n in re.findall(r"^function ([\w.]+)[<(]", text, re.M) if not n.startswith("Page.")}
    types |= set(re.findall(r"^(?:type|enum) (\w+)", text, re.M))
# The types that a program names itself.
PUBLIC = {"Input", "Finger", "Html", "Event"}
START = "function start(): int { return 0 }\n"
# None of these calls a function of the library by its name, but what they do needs most of them.
KINDS = {
    "plain": """test("x", () => {
  let xs = [3, 1, 2]
  xs.splice(1, 1, 5)
  const m: Record<string, int> = { a: 2 }
  expect([m["a"] ?? 0, m["b"] ?? 7, "a" in m ? 1 : 0, "b" in m ? 1 : 0, 2 ** 3]).toBe([2, 7, 1, 0, 8])
  expect(xs.sort((a, b) => b - a)).toBe([5, 3, 2])
  expect(xs.sort((a, b) => a % 2 == b % 2 ? a - b : b % 2 - a % 2)).toBe([3, 5, 2])
})
""",
    "page": START + """function view(n: int): Html { return <div class="a b"><p>Hello {n} &lt;</p><input type="checkbox" id="c" onInput={() => n += 10} /><button onClick={() => n++}>+</button></div> }
test("x", () => {
  const a = Page.click(Page.click(start(), "+"), "c")
  expect(a).toBe(11)
  expect(Page.text(view(a))).toBe("Hello 11 < +")
  expect(Page.html(view(a))).toBe("<div class=\\"a b\\"><p>Hello 11 &lt;</p><input type=\\"checkbox\\" id=\\"c\\"><button>+</button></div>")
})
""",
    "game": START + """function step(w: int, input: Input): int { return input.left ? w + 1 : w }
never("negative", (w: int) => w < 0)
""",
}


def outcome(code, own):
    with tempfile.TemporaryDirectory() as d:
        (pathlib.Path(d) / f"main.{ext}").write_text(own + code)
        r = subprocess.run([compiler, "test", d, "--no-cache"], capture_output=True, text=True, timeout=60)
        return r.returncode, (r.stdout + r.stderr).replace(d, "")


def one(case):
    kind, what, name = case
    if kind == "state":
        # The page's state has the name too, and the function an effect that no handler has.
        page = re.sub(r"\bn\b(?!:\")", name, KINDS["page"])
        code, out = outcome(page, f"function {name}() uses Console {{ console.log(1) }}\n")
        assert code == 0, f"{page}\n{out[:1500]}"
        return
    own = f"function {name}(q: boolean): int {{ return 1 }}\n" if what == "function" else f"enum {name} {{ Q(boolean) }}\n"
    code, out = outcome(KINDS[kind], own)
    if what == "type" and name in PUBLIC and code:
        assert f":1: `{name}` belongs to the language" in out, out
    else:
        assert code == 0 and " 0 failed, 1 passed" in " " + out.splitlines()[-1], f"{own}{KINDS[kind]}\n{out[:1500]}"


# Functions of lists, which a program calls as `xs.pop()`, from each place and in each position. The parser turns the language's own into other code.
OPERATIONS = {"push": "9", "pop": "", "shift": "", "splice": "0, 1", "forEach": "1", "at": "-1", "sort": "", "sortBy": "1", "reverse": "", "slice": "0", "join": "1"}
PLACES = ("same", "other", "imported", "renamed", "space", "imported space")
USES = ("const n = CALL", "const n = 0 + CALL", "let n = 0\n  n = CALL", "CALL\n  const n = 7")


def operation(case):
    name, place, use = case
    args = OPERATIONS[name]
    space = "Stack." if "space" in place else ""
    called = "other" if place == "renamed" else name
    params = "".join(f", a{i}: int" for i in range(len(args.split(",")) if args else 0))
    function = f"function {space}{called}(ref xs: int[]{params}): int {{ xs = [42]; return 7 }}\n"
    call = f"Stack.{name}(xs{', ' * bool(args)}{args})" if space else f"xs.{name}({args})"
    test = f'test("x", () => {{\n  let xs = [5, 6]\n  {use.replace("CALL", call)}\n  expect(`${{n}} ${{xs}}`).toBe("7 [42]")\n}})\n'
    imports = {"imported": name, "renamed": f"other as {name}", "imported space": "Stack"}.get(place)
    with tempfile.TemporaryDirectory() as d:
        main, other = (pathlib.Path(d) / f"{n}.{ext}" for n in ("main", "other"))
        if place in ("same", "space"):
            test = function + test
        else:
            other.write_text(("export " if imports else "") + function)
        main.write_text((f'import {{ {imports} }} from "./other"\n' if imports else "") + test)
        r = subprocess.run([compiler, "test", d, "--no-cache"], capture_output=True, text=True, timeout=60)
    assert " 0 failed, 1 passed" in " " + r.stdout, f"{case}\n{function}{test}\n{r.stdout[:800]}{r.stderr[:800]}"


# Names of what the compiler writes around a program, and cases that look like names with its mark.
ODD = {
    "game": """const at = 7
function Play.main(): int { return 1 }
function Play.run(n: int): int { return 1 }
function Play.rule_x(ref n: int) { n++ }
""",
    "page": """function Page.On1(): int { return 5 }
function Page.handle(): int { return 5 }
type A = "Handler\\u0001999999" | "Html\\u0001999999"
type B = "a\\u00011" | "a"
""",
}
for kind, own in ODD.items():
    code, out = outcome(KINDS[kind], own)
    assert code == 0, out
with tempfile.TemporaryDirectory() as d:
    (pathlib.Path(d) / f"main.{ext}").write_text(ODD["game"] + KINDS["game"])
    script = pathlib.Path(d) / "script.txt"
    script.write_text("show at\nshow world\n0.5 expect at == 7\n")
    r = subprocess.run([compiler, "drive", d, str(script)], capture_output=True, text=True, timeout=60)
    assert r.returncode == 0 and r.stdout.splitlines()[:2] == ["0.00 s  7", "0.00 s  0"], r.stdout + r.stderr
# A type can have the name of a function, also as the state of a page.
code, out = outcome(KINDS["page"].replace("n: int", "s: slice").replace("n++", "s.n++").replace("n +=", "s.n +=").replace("{n}", "{s.n}").replace("(): int { return 0 }", "(): slice { return { n: 0 } }").replace("toBe(11)", "toBe({ n: 11 })"), "type slice = { n: int }\n")
assert code == 0, out

# What only looks like an own function in the file that uses the language's, and the other way round.
FILES = [
    {"app/main": 'import { Stack } from "../stack"\ntest("x", () => { let xs = [1]\n  Stack.push(xs)\n  expect(xs).toBe([5]) })', "stack": "export function Stack.push(ref xs: int[]) { xs = [5] }"},
    {"app/main": 'import { at } from "../other"\ntest("x", () => { expect([1].at(0) + at).toBe(8) })', "other": "export const at = 7"},
    {"app/main": 'import {} from "../other"\ntest("x", () => { expect([1].at(0)).toBe(1) })', "other": "function at(): int { return 7 }"},
    {"app/main": 'import { type at, xs } from "../other"\ntest("x", () => { let ys: at = xs()\n  ys.list.push(3)\n  expect(ys.list.at(-1)).toBe(3) })', "other": "export type at = { list: int[] }\nexport function xs(): at { return { list: [1] } }"},
    {"app/main": 'function Stack.at(): int { return 7 }\nfunction f(Stack: int[]): int { return Stack.at(0) + Stack.at(-1) }\ntest("x", () => { expect(f([1, 2]) + Stack.at()).toBe(10) })'},
    {"app/main": 'function Stack.at(): int { return 7 }\ntest("x", () => { const Stack = [1, 2]\n  expect(Stack.at(-1)).toBe(2) })\ntest("y", () => { expect(Stack.at()).toBe(7) })'},
    {"app/main": 'function f(at: (xs: int[], i: int) => int): int { return [1].at(0) }\ntest("x", () => { expect(f((xs, i) => 7) + [1].at(0)).toBe(8) })'},
    {"app/main": 'function f(pop: (ref xs: int[]) => int): string { let xs = [1, 2]\n  const a = xs.pop()\n  return `${a} ${xs}` }\nfunction g(ref xs: int[]): int { xs = []\n  return 7 }\ntest("x", () => { expect(f(g)).toBe("7 []") })'},
]
for files in FILES:
    with tempfile.TemporaryDirectory() as d:
        for file, text in files.items():
            path = pathlib.Path(d) / f"{file}.{ext}"
            path.parent.mkdir(exist_ok=True)
            path.write_text(text)
        r = subprocess.run([compiler, "test", f"{d}/app", "--no-cache"], capture_output=True, text=True, timeout=60)
        assert r.returncode == 0 and "0 failed" in r.stdout, f"{files}\n{r.stdout}{r.stderr}"

for kind in KINDS:
    code, out = outcome(KINDS[kind], "")
    assert code == 0, out
cases = [(k, w, n) for k in KINDS for w, all in (("function", functions), ("type", types)) for n in sorted(all)] + [("state", "function", n) for n in sorted(functions) if "." not in n]
with concurrent.futures.ThreadPoolExecutor(2) as pool:
    list(pool.map(one, cases))
    # `sort` belongs to the language, except where a file or a space has its own.
    operations = [(n, p, u) for n in OPERATIONS for p in PLACES for u in USES if n != "sort" or p not in ("same", "other")]
    list(pool.map(operation, operations))
print(f"{len(cases) + len(operations)} programs with {len(functions)} functions and {len(types)} types")
