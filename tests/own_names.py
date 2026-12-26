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


for kind in KINDS:
    code, out = outcome(KINDS[kind], "")
    assert code == 0, out
cases = [(k, w, n) for k in KINDS for w, all in (("function", functions), ("type", types)) for n in sorted(all)] + [("state", "function", n) for n in sorted(functions) if "." not in n]
with concurrent.futures.ThreadPoolExecutor(2) as pool:
    list(pool.map(one, cases))
print(f"{len(cases)} programs with {len(functions)} functions and {len(types)} types")
