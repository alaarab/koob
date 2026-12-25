"""Compares ordinary code with the same in Rust: usage: python3 bench/suite.py [RUNS]"""
import pathlib, re, subprocess, sys, tempfile

here = pathlib.Path(__file__).resolve().parent
name = re.search(r'^name = "(.+)"', (here.parent / "Cargo.toml").read_text(), re.M)[1]
compiler = here.parent / "target/release" / name
runs = int(sys.argv[1]) if len(sys.argv) > 1 else 3


def times(*cmd):
    best = {}
    for _ in range(runs):
        lines = subprocess.run(cmd, check=True, capture_output=True, text=True).stdout.split("\n")
        for what, ms in zip(lines[::2], lines[1::2]):
            best[what] = min(int(ms), best.get(what, 10**9))
    return best


with tempfile.TemporaryDirectory() as d:
    subprocess.run([compiler, "build", here / "suite/lang", "-o", f"{d}/built"], check=True)
    rust = ["rustc", "--edition=2021", "-Copt-level=3", "-Ctarget-cpu=x86-64-v2", here / "suite/suite.rs", "-o"]
    subprocess.run([*rust, f"{d}/rust"], check=True)
    subprocess.run([*rust, f"{d}/checked", "-Coverflow-checks=on"], check=True)
    built, ran = times(f"{d}/built"), times(compiler, "run", here / "suite/lang")
    rust, checked = times(f"{d}/rust"), times(f"{d}/checked")

assert built.keys() == ran.keys() and rust.keys() == checked.keys()
print(f"{'':10}{'build':>8}{'run':>8}{'Rust':>8}{'checked':>9}{'build/Rust':>12}")
for a, b in zip(built, rust):
    # Float text differs a little between the two languages, so this compares numbers.
    (what, x), (_, y) = a.split(), b.split()
    assert float(x) == float(y), (a, b)
    print(f"{what:10}{built[a]:8}{ran[a]:8}{rust[b]:8}{checked[b]:9}{built[a] / max(rust[b], 1):12.2f}")
