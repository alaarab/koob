"""Optimized build of 2,000 functions and the cost of changing one leaf, in Koob and in Rust as one package.

Rust builds it twice: as `cargo build --release` does it, and with CARGO_INCREMENTAL=1, which keeps what didn't change.

usage: python3 bench/rebuild.py target/release/koob [--perf]
"""
import os, pathlib, re, shutil, subprocess, sys, tempfile, time

import conditions

compiler = pathlib.Path(sys.argv[1]).resolve()
name = compiler.stem
count = "--perf" in sys.argv
threads = len(os.sched_getaffinity(0)) if hasattr(os, "sched_getaffinity") else os.cpu_count()
conditions.show({"Koob": threads, "Rust": threads}, sys.argv[1])
with tempfile.TemporaryDirectory() as d:
    root = pathlib.Path(d)
    env = {**os.environ, "XDG_CACHE_HOME": str(root / "cache")}
    subprocess.run([sys.executable, pathlib.Path(__file__).with_name("generate.py"), root, "100", name], check=True)
    source, exe = root / "lang", root / ("built.exe" if os.name == "nt" else "built")
    # Reach every chain of five and keep the input unknown until the program starts.
    calls = "".join(f"  total += m{m}_f{f}(x)\n" for m in range(100) for f in range(4, 20, 5))
    (source / f"main.{name}").write_text("function main() uses Console {\n  const x = args().length\n  let total = 0\n"
                                         + calls + "  console.log(total)\n}\n")

    def build(label):
        print(label, flush=True)
        cmd = [compiler, "build", source, "-o", exe]
        if count:
            cmd = ["perf", "stat", "-e", "instructions:u,cache-misses:u", *cmd]
        start = time.perf_counter()
        subprocess.run(cmd, env=env, check=True)
        if not count:
            print(f"{time.perf_counter() - start:.3f} s")
        return int(subprocess.check_output([exe], env=env))

    before = build("cold")
    leaf = source / f"m50.{name}"
    lines = leaf.read_text().splitlines(keepends=True)
    i = next(i for i, line in enumerate(lines) if line.startswith("function m50_f4(")) + 1
    prefix, old = lines[i].rsplit(" + ", 1)
    lines[i] = prefix + " + 1001\n"
    leaf.write_text("".join(lines))
    after = build("one line")
    assert after == before + 1001 - int(old)
    assert build("unchanged") == after
    assert int(subprocess.check_output([compiler, "run", source], env=env)) == after

    # The same program in Rust, with the same change.
    for way, keep in (("Rust", "0"), ("Rust, CARGO_INCREMENTAL=1", "1")) if shutil.which("cargo") else ():
        project = root / f"rust-{keep}"
        shutil.copytree(root / "rust", project)
        sums = "".join(f"    total += bench::m{m}::f{f}(x);\n" for m in range(100) for f in range(4, 20, 5))
        (project / "src/main.rs").write_text("fn main() {\n    let x = std::env::args().count() as i64 - 1;\n    let mut total = 0;\n" + sums + '    println!("{total}");\n}\n')

        def cargo(label):
            start = time.perf_counter()
            subprocess.run(["cargo", "build", "-q", "--release", "--offline"], cwd=project, check=True, env={**os.environ, **conditions.NO_CACHE, "CARGO_INCREMENTAL": keep, "CARGO_TARGET_DIR": str(project / "target")})
            print(f"{way}: {label}\n{time.perf_counter() - start:.3f} s", flush=True)
            return int(subprocess.check_output([project / "target/release/bench"]))

        assert cargo("cold") == before
        unit = project / "src/m50.rs"
        text = unit.read_text()
        spot = list(re.finditer(r"%\s?1000 \+ (-?\d+)", text))[4]
        assert spot[1] == old.strip().rstrip(";"), (spot[1], old)
        unit.write_text(text[: spot.start(1)] + "1001" + text[spot.end(1) :])
        assert cargo("one line") == after
        assert cargo("unchanged") == after
