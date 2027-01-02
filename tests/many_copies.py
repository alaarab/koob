"""Compiles a program with hundreds of variables that get each other's values. Learning which of them are numbers must not
follow every way from one to the next, as there are far too many of those.

usage: many_copies.py COMPILER"""
import os, pathlib, subprocess, sys, tempfile, time

compiler = pathlib.Path(sys.argv[1]).resolve()
LAYERS, WIDTH, EACH, MOST = 4, 1, 180, 5


def program(circle):
    """All variables only ever get values of others, and a loop that the cores can share only puts them into its lists.
    They get them from those of the next layer, and in a circle the last layer from the first."""
    names = [f"v{k}" for k in range(LAYERS * WIDTH)]
    text = "function total(l: int[]): int { let t = 0; for (const x of l) t += x; return t }\n"
    text += "function work(" + ", ".join(f"{v}: int" for v in names) + ", b: int): int {\n  let out = [" + ", ".join(names) + "]\n"
    text += "  for (let i = 0; i < 9; i++) out.push(i * b)\n  return total(out)\n}\n"
    text += "function mix(n: int, by: int): int {\n" + "".join(f"  const s{k} = n * {k + 3} % 1009\n  let {v} = s{k}\n" for k, v in enumerate(names))
    text += "  for (let i = 0; i < by; i++) {\n"
    for e in range(EACH):
        for k, v in enumerate(names):
            last = k + WIDTH >= len(names)
            text += f"    if ((i * {e + 3} + {k * 7}) % {EACH + 5} == {e}) {v} = {f's{k}' if last and not circle else names[((k // WIDTH + 1) * WIDTH + e % WIDTH) % len(names)]}\n"
    text += "  }\n  let sum = 0\n  for (let i = 0; i < 500; i++) sum += work(" + ", ".join(names) + ", i)\n"
    return text + "  return sum\n}\nfunction main() uses Console { console.log(mix(5, 40), mix(9, 3)) }\n"


with tempfile.TemporaryDirectory() as folder:
    source = pathlib.Path(folder) / f"copies.{compiler.stem}"
    def run(**env):
        start = time.time()
        r = subprocess.run([compiler, "run", source], capture_output=True, text=True, timeout=300, env={**os.environ, "XDG_CACHE_HOME": folder, **env})
        return time.time() - start, r
    for circle in (False, True):
        source.write_text(program(circle))
        _, want = run(SKIP_OPTIMIZER="1")
        assert want.returncode == 0 and len(want.stdout.split()) == 2, want
        took, got = run()
        assert (got.returncode, got.stdout) == (want.returncode, want.stdout), (got, want)
        assert took < MOST, f"compiling {LAYERS * WIDTH * EACH} copies between variables took {took:.1f} s"
        shown = run(SHOW_CODE="1", SHARE_ALL="1", MAX_CORES="4")[1]
        assert shown.stdout == want.stdout and "alone: true" in shown.stderr, f"{'a circle' if circle else 'layers'}: the loop isn't shared"
print(f"{LAYERS * WIDTH * EACH} copies between variables took {took:.2f} s")
