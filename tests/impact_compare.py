"""Compare the full impact reports from two builds on the same random programs.
Usage: python3 tests/impact_compare.py BEFORE AFTER SEED COUNT
"""
from pathlib import Path
import random
import subprocess
import sys
import tempfile

before, after = map(Path, sys.argv[1:3])
seed, count = map(int, sys.argv[3:])
rng = random.Random(seed)
assert before.stem == after.stem
stats = [0, 0, 0]


def program(keys):
    initial = rng.randrange(-50, 51)
    modulus = rng.randrange(10, 100)
    factor = rng.randrange(-3, 4)
    value = rng.choice(["(input.left ? -1 : 1)", "input.letters", "int(input.x)"]) if keys else "input"
    return f"""type State = {{ x: int, steps: int }}
function start(): State {{ return {{ x: {initial}, steps: 0 }} }}
function step(w: State, input: {"Input" if keys else "int"}): State {{
  w.steps++
  w.x = (w.x * {factor} + {value} * RATE) % {modulus}
  return w
}}
"""


def recording(keys):
    commands = ["press D", "hold A", "press Space", "touch 3 4", "lift", "random 13"] if keys else [
        "input 0", "input -1", "input world.x % 3", "input 7"]
    commands += ["set world.x = 0", "always world.steps >= 0", "expect world.x < 100",
                 "show world.x", "until world.steps >= 5", "every 0.1 show world.steps"]
    first = "chance 17" if keys else f"input {rng.randrange(-9, 10)}"
    rest = [f"+0.0{rng.randrange(1, 10)} {rng.choice(commands)}" for _ in range(rng.randrange(1, 7))]
    return "\n".join([first, *rest, "+0.1", ""])


def report(compiler):
    r = subprocess.run([compiler, "impact", new, "--against", old], capture_output=True, timeout=15)
    assert r.returncode in range(3), r
    return r.returncode, r.stdout, r.stderr


with tempfile.TemporaryDirectory() as folder:
    old, new = (Path(folder) / name for name in ("old", "new"))
    for directory in old, new:
        (directory / "replays").mkdir(parents=True)

    for i in range(count):
        keys = rng.choice([True, False])
        code = program(keys)
        plays = [recording(keys) for _ in range(8)]
        if i % 5 == 0:
            plays[3] += "expect world.x == 1000\n"
        if i % 7 == 0:
            plays[5] += "expect world.unknown == 0\n"
        if i % 11 == 0:
            plays[1] += "badcommand\n"
        for directory, rate in [(old, 1), (new, rng.randrange(-2, 3))]:
            source = code.replace("RATE", str(rate))
            if directory == new and i % 9 == 0:
                source += 'never("too long", (w: State) => w.steps > 14)\n'
            (directory / f"main.{before.stem}").write_text(source)
            for j, text in enumerate(plays):
                (directory / "replays" / f"{j}.play").write_text(text)

        expected = report(before)
        actual = report(after)
        assert actual == expected, (seed, i, code, plays, expected, actual)
        stats[expected[0]] += 1

print(f"seed {seed}, {count} programs, reports identical (same, changed, incomplete): {stats}")
