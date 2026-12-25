"""Writes the same program in this language, Rust and Go: MODULES modules of 20 functions, with a
test for each function. Module 0 is a hub that every other module calls.

usage: generate.py OUT MODULES NAME"""
import pathlib, random, sys

out, modules, NAME = pathlib.Path(sys.argv[1]), int(sys.argv[2]), sys.argv[3]
rng = random.Random(1)
FUNCS = 20


def write(path, text):
    path = out / path
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)


rust_mods = []
for m in range(modules):
    own, rs, go, own_t, rs_t, go_t = [], [], [], [], [], []
    hub_used = m > 0
    for f in range(FUNCS):
        a, b, c = rng.randrange(2, 50), rng.randrange(1, 100), rng.randrange(3, 9)
        # Functions form chains of five, and each chain starts from the hub.
        if f % 5:
            call = {k: s for k, s in (("own", f"m{m}_f{f-1}(x)"), ("rs", f"f{f-1}(x)"), ("go", f"F{f-1}(x)"))}
        elif m:
            h = rng.randrange(FUNCS)
            call = {"own": f"m0_f{h}(x)", "rs": f"crate::m0::f{h}(x)", "go": f"m0.F{h}(x)"}
        else:
            call = dict.fromkeys(("own", "rs", "go"), "x")
        loop = f"while i < {c} {{\n        if total % 2 == 0 {{\n            total = total + i * {a};\n        }} else {{\n            total = total - i;\n        }}\n        i = i + 1;\n    }}"
        own_loop = loop.replace(";", "").replace(f"while i < {c}", f"while (i < {c})").replace("if total % 2 == 0", "if (total % 2 == 0)")
        own.append(f"function m{m}_f{f}(x: int): int {{\n    let total = {call['own']} % 1000 + {b}\n    let i = 0\n    {own_loop}\n    return total\n}}\n")
        rs.append(f"pub fn f{f}(x: i64) -> i64 {{\n    let mut total = {call['rs']} % 1000 + {b};\n    let mut i = 0;\n    {loop}\n    total\n}}\n")
        go_loop = loop.replace(";", "").replace("while", "for")
        go.append(f"func F{f}(x int64) int64 {{\n    total := {call['go']}%1000 + {b}\n    var i int64\n    {go_loop}\n    return total\n}}\n")
        own_t.append(f'test("m{m} f{f}", () => {{\n    expect(m{m}_f{f}(3) > -100000)\n}})\n')
        rs_t.append(f"    #[test]\n    fn t{f}() {{\n        assert!(super::f{f}(3) > -100000);\n    }}\n")
        go_t.append(f"func TestF{f}(t *testing.T) {{\n    if F{f}(3) <= -100000 {{\n        t.Fatal()\n    }}\n}}\n")
    write(f"lang/m{m}.{NAME}", "\n".join(own + own_t))
    write(f"rust/src/m{m}.rs", "\n".join(rs) + "\n#[cfg(test)]\nmod tests {\n" + "\n".join(rs_t) + "}\n")
    imp = 'import "bench/m0"\n\n' if hub_used else ""
    write(f"go/m{m}/m.go", f"package m{m}\n\n{imp}" + "\n".join(go))
    write(f"go/m{m}/m_test.go", f'package m{m}\n\nimport "testing"\n\n' + "\n".join(go_t))
    rust_mods.append(f"pub mod m{m};")
write("rust/src/lib.rs", "\n".join(rust_mods) + "\n")
write("rust/Cargo.toml", '[package]\nname = "bench"\nversion = "0.1.0"\nedition = "2021"\n')
write("go/go.mod", "module bench\n\ngo 1.24\n")
