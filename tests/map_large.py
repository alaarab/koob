"""A parallel map must agree with one check of the complete project."""
from pathlib import Path
import subprocess
import sys
import tempfile

compiler = Path(sys.argv[1]).resolve()
ext = compiler.stem

with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    paths = [root / f"part{i:02}.{ext}" for i in range(16)]
    for i, path in enumerate(paths):
        path.write_text(f"""function f{i}(x: int): int {{ return x + {i} }}
function g{i}(x: int): int {{ return f{i}(x) }}
test("case {i}", () => {{ expect(g{i}(0)).toBe({i}) }})
""" + "".join(f"function item{i}_{k}(x: int): int {{ return x + {k} }}\n" for k in range(700)))
    assert sum(p.stat().st_size for p in paths) > 512 * 1024

    def lookup(*args, fails=False):
        def run(*flags):
            r = subprocess.run([compiler, "map", ".", *args, *flags], cwd=root,
                               text=True, capture_output=True, timeout=20)
            assert (r.returncode != 0) == fails, r
            return r.stdout + r.stderr
        got = run()
        assert got == run("--no-cache") == run(), got
        return got

    assert '"case 15"' in lookup("f15", "--tests")
    assert len(lookup().encode()) <= 4096
    with paths[0].open("a") as source:
        source.write('test("across", () => { expect(g15(0)).toBe(15) })\n')
    assert "across" in lookup("f15", "--tests")
    with paths[-1].open("a") as source:
        source.write("function f0(x: int): int { return x }\n")
    assert "already defined" in lookup("f0", fails=True)
print("independent files, cross-file calls and conflicting declarations")
