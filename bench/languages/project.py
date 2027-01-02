"""Writes the same program in Koob, Rust and Blood: 100 modules of 20 functions, a test for each, and a unit that every module uses.

Functions form chains of five, and each chain starts from the hub, module 0. The Rust is written twice: as one package, and as a
workspace of 12, so that a change needs fewer of them built again."""
import pathlib, random, re

MODULES, FUNCS = 100, 20
# What one edit changes: the file it is in, and which function there. A leaf is reached by one test, the hub's first function by many.
LEAF, HUB = (50, 4), (0, 0)
FIRST = {"field": "armor", "value": 2}


class Koob:
    main = "main.koob"
    path = staticmethod(lambda m: f"m{m}.koob")
    unit_path = "unit.koob"

    def call(self, m, f, here):
        return f"m{m}_f{f}(x)"

    def function(self, m, f, start, number, rule, turns, factor):
        return (f"function m{m}_f{f}(x: int): int {{\n  let total = {start} % 1000 + {number}\n  {self.rule(*rule)}\n  let i = 0\n"
                f"  while (i < {turns}) {{\n    if (total % 2 == 0) {{\n      total = total + i * {factor}\n    }} else {{\n      total = total - i\n    }}\n"
                f"    i = i + 1\n  }}\n  return total\n}}\n")

    def rule(self, kind, limit, by):
        return f"if (total > {limit}) total = total - {by}" if kind else f"total = Math.min(total, {limit}) - {by}"

    def test(self, m, f):
        return f'test("m{m} f{f}", () => {{\n  expect(m{m}_f{f}(3) > -100000)\n}})\n'

    def guard(self, m, number):
        return (f"function m{m}_guard(x: int): int {{\n  const u = makeUnit(x + {number})\n  return left(u) + {number}\n}}\n"
                f'test("m{m} guard", () => {{\n  expect(m{m}_guard(3) > -100000)\n}})\n')

    def unit(self, field, value):
        return (f"type Unit = {{ hp: int, {field}: int }}\nfunction makeUnit(hp: int): Unit {{ return {{ hp, {field}: {value} }} }}\n"
                f"function left(u: Unit): int {{ return u.hp - u.{field} }}\n")

    def module(self, m, functions, tests, guard):
        return "\n".join(functions + tests + [guard])

    def write(self, root, modules, unit, calls):
        save(root / self.unit_path, unit)
        for m, text in enumerate(modules):
            save(root / self.path(m), text)
        save(root / self.main, "function main() uses Console {\n  const x = args().length\n  let total = 0\n"
             + "".join(f"  total += {self.call(m, f, None)}\n" for m, f in calls) + "  console.log(total)\n}\n")


class Rust:
    path = staticmethod(lambda m: f"src/m{m}.rs")
    unit_path = "src/unit.rs"

    def call(self, m, f, here):
        return f"f{f}(x)" if m == here else f"{self.crate(m, here)}::m{m}::f{f}(x)"

    def crate(self, m, here):
        return "crate"

    def function(self, m, f, start, number, rule, turns, factor):
        return (f"pub fn f{f}(x: i64) -> i64 {{\n    let mut total = {start} % 1000 + {number};\n    {self.rule(*rule)}\n    let mut i = 0;\n"
                f"    while i < {turns} {{\n        if total % 2 == 0 {{\n            total = total + i * {factor};\n        }} else {{\n"
                f"            total = total - i;\n        }}\n        i = i + 1;\n    }}\n    total\n}}\n")

    def rule(self, kind, limit, by):
        return f"if total > {limit} {{ total = total - {by}; }}" if kind else f"total = total.min({limit}) - {by};"

    def test(self, m, f):
        return f"    #[test]\n    fn f{f}() {{\n        assert!(super::f{f}(3) > -100000);\n    }}\n"

    def guard(self, m, number):
        return (f"pub fn guard(x: i64) -> i64 {{\n    let u = {self.crate('unit', m)}::unit::Unit::new(x + {number});\n    u.left() + {number}\n}}\n",
                "    #[test]\n    fn guard() {\n        assert!(super::guard(3) > -100000);\n    }\n")

    def unit(self, field, value):
        return (f"pub struct Unit {{\n    pub hp: i64,\n    pub {field}: i64,\n}}\nimpl Unit {{\n    pub fn new(hp: i64) -> Unit {{\n"
                f"        Unit {{ hp, {field}: {value} }}\n    }}\n    pub fn left(&self) -> i64 {{\n        self.hp - self.{field}\n    }}\n}}\n")

    def module(self, m, functions, tests, guard):
        return "\n".join(functions + [guard[0]]) + "\n#[cfg(test)]\nmod tests {\n" + "\n".join(tests + [guard[1]]) + "}\n"

    def write(self, root, modules, unit, calls):
        save(root / self.unit_path, unit)
        for m, text in enumerate(modules):
            save(root / self.path(m), text)
        save(root / "src/lib.rs", "pub mod unit;\n" + "".join(f"pub mod m{m};\n" for m in range(len(modules))))
        save(root / "Cargo.toml", '[package]\nname = "project"\nversion = "0.1.0"\nedition = "2024"\n')
        self.write_main(root / "src/main.rs", calls, lambda m: "project")

    def write_main(self, path, calls, crate):
        save(path, "fn main() {\n    let x = std::env::args().count() as i64 - 1;\n    let mut total = 0;\n"
             + "".join(f"    total += {crate(m)}::m{m}::f{f}(x);\n" for m, f in calls) + '    println!("{total}");\n}\n')


class Crates(Rust):
    """The hub and the unit are one package, every ten other modules another, and the program is the last one."""
    path = staticmethod(lambda m: f"{Crates.of(m)}/src/m{m}.rs")
    unit_path = "base/src/unit.rs"

    @staticmethod
    def of(m):
        return "base" if m in (0, "unit") else f"part{m // 10}"

    def crate(self, m, here):
        return "crate" if self.of(m) == self.of(here) else self.of(m)

    def write(self, root, modules, unit, calls):
        save(root / self.unit_path, unit)
        for m, text in enumerate(modules):
            save(root / self.path(m), text)
        parts = [f"part{i}" for i in range(len(modules) // 10)]
        package = lambda name, needs: (f'[package]\nname = "{name}"\nversion = "0.1.0"\nedition = "2024"\n\n[dependencies]\n'
                                       + "".join(f'{n} = {{ path = "../{n}" }}\n' for n in needs))
        for name in ["base", *parts]:
            own = [m for m in range(len(modules)) if self.of(m) == name]
            save(root / name / "src/lib.rs", "pub mod unit;\n" * (name == "base") + "".join(f"pub mod m{m};\n" for m in own))
            save(root / name / "Cargo.toml", package(name, [] if name == "base" else ["base"]))
        save(root / "project/Cargo.toml", package("project", ["base", *parts]))
        self.write_main(root / "project/src/main.rs", calls, self.of)
        save(root / "Cargo.toml", '[workspace]\nresolver = "3"\nmembers = [' + ", ".join(f'"{n}"' for n in ["base", *parts, "project"]) + "]\n")


class Blood:
    path = staticmethod(lambda m: f"m{m}.blood")
    unit_path = "unit.blood"

    def call(self, m, f, here):
        return f"f{f}(x)" if m == here else f"project.m{m}.f{f}(x)"

    def function(self, m, f, start, number, rule, turns, factor):
        return (f"pub fn f{f}(x: i64) -> i64 {{\n    let total = {start} % 1000 + {number}\n    {self.rule(*rule)}\n    let i: i64 = 0\n"
                f"    while i < {turns} {{\n        if total % 2 == 0 {{\n            total = total + i * {factor}\n        }} else {{\n"
                f"            total = total - i\n        }}\n        i = i + 1\n    }}\n    total\n}}\n")

    def rule(self, kind, limit, by):
        return f"if total > {limit} {{ total = total - {by} }}" if kind else f"total = std.num.min(total, {limit}) - {by}"

    def test(self, m, f):
        return f'test "m{m} f{f}" {{\n    assert f{f}(3) > -100000\n}}\n'

    def guard(self, m, number):
        return (f"pub fn guard(x: i64) -> i64 {{\n    let u = project.unit.Unit.new(x + {number})\n    u.left() + {number}\n}}\n",
                f'test "m{m} guard" {{\n    assert guard(3) > -100000\n}}\n')

    def unit(self, field, value):
        return (f"namespace project.unit\n\npub struct Unit {{ pub hp: i64, pub {field}: i64 }}\n"
                f"pub fn Unit.new(hp: i64) -> Unit {{ Unit {{ hp, {field}: {value} }} }}\npub fn Unit.left(u: Unit) -> i64 {{ u.hp - u.{field} }}\n")

    def module(self, m, functions, tests, guard):
        return [f"namespace project.m{m}\n\n" + "\n".join(part) for part in (functions + [guard[0]], tests + [guard[1]])]

    def write(self, root, modules, unit, calls):
        save(root / self.unit_path, unit)
        for m, (text, tests) in enumerate(modules):
            save(root / self.path(m), text)
            save(root / f"m{m}_tests.blood", tests)
        save(root / "package.blood", 'Package {\n    name: "project"\n    src: "."\n    entry: "project.main"\n}\n')
        save(root / "main.blood", "namespace project\n\npub fn main() fails { std.sys.IoError } {\n    provide { std.sys.Host } {\n"
             "        let x = std.os.args().len().to_i64()\n        let total: i64 = 0\n"
             + "".join(f"        total += {self.call(m, f, None)}\n" for m, f in calls) + '        std.sys.Stdio.write_out("$total\\n")?\n    }\n}\n')


LANGUAGES = {"Koob": Koob(), "Rust": Rust(), "Rust, 12 packages": Crates(), "Blood": Blood()}


def save(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)


def write(root, language, modules=MODULES):
    """The random numbers start anew for each language, so each gets the same ones."""
    lang, rng, out = LANGUAGES[language], random.Random(1), []
    for m in range(modules):
        functions, tests = [], []
        for f in range(FUNCS):
            number, turns, factor, rule = rng.randrange(1, 100), rng.randrange(3, 9), rng.randrange(2, 50), (f % 2, rng.randrange(400, 900), rng.randrange(1, 50))
            start = lang.call(m, f - 1, m) if f % 5 else lang.call(0, rng.randrange(FUNCS), m) if m else "x"
            functions.append(lang.function(m, f, start, number, rule, turns, factor))
            tests.append(lang.test(m, f))
        out.append(lang.module(m, functions, tests, lang.guard(m, rng.randrange(1, 100))))
    lang.write(root, out, lang.unit(FIRST["field"], FIRST["value"]), [(m, f) for m in range(modules) for f in range(4, FUNCS, 5)])


def edit(root, language, kind, turn, broken):
    """Saves one change that the project has never had before. A broken one makes at least one test fail."""
    lang = LANGUAGES[language]
    what, _, where = kind.partition(" ")
    worth = 10**9 if broken else turn % 90 + 1
    if what == "field":
        save(root / lang.unit_path, lang.unit(f"extra{turn}", worth))
        return
    m, f = LEAF if where == "leaf" else HUB
    path = root / lang.path(m)
    lines = path.read_text().split("\n")
    start = next(i for i, line in enumerate(lines) if re.search(rf"\bf{f}\(x: |\bm{m}_f{f}\(x: ", line))
    if what == "number":
        line, old = re.fullmatch(r"(.* % 1000 \+ )-?\d+(;?)", lines[start + 1]), None
        lines[start + 1] = f"{line[1]}{-worth * 1000 - turn if broken else -1000 - turn}{line[2]}"
    else:
        indent = lines[start + 2][: len(lines[start + 2]) - len(lines[start + 2].lstrip())]
        # The other kind of rule each time, with a limit that is new.
        lines[start + 2] = indent + lang.rule(0 if broken else turn // 2 % 2, 1000 + turn, worth)
    path.write_text("\n".join(lines))


def lines(root):
    return sum(p.read_text().count("\n") for p in root.rglob("*") if p.suffix in (".koob", ".rs", ".blood"))
