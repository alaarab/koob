"""Keys that overlap, and input of a type that the game itself has, in scripts. usage: drive_input.py COMPILER"""

import subprocess
import sys
import tempfile
from pathlib import Path


def check(compiler):
    with tempfile.TemporaryDirectory() as folder:
        game = Path(folder) / "game.koob"
        script = Path(folder) / "script.txt"

        def drive(commands, error=None):
            script.write_text(commands)
            run = subprocess.run([compiler, "drive", folder, script], capture_output=True, text=True, timeout=30)
            out = run.stdout + run.stderr
            assert run.returncode == (1 if error else 0), commands + "\n" + out
            if error:
                assert error in out, out

        game.write_text("""
type World = { shots: int, right: int, held: int, letter: int, digit: int }
function start(): World { return { shots: 0, right: 0, held: 0, letter: 0, digit: 0 } }
function step(w: World, input: Input): World {
  if (input.fired) w.shots++
  if (input.fire) w.held++
  if (input.right) w.right++
  if (input.keyDown("D")) w.letter++
  if (input.keyDown("7")) w.digit++
  return w
}
""")
        drive("""0 press Space
0.05 hold Right
0.2 expect world.held == 6 && world.right == 9 && world.shots == 1
""")
        drive("""0 hold Right
0 press D 7
0.05 release Right
0.05 press Space 7
0.2 expect world.right == 6 && world.letter == 6 && world.digit == 9
expect world.held == 6 && world.shots == 1
""")
        drive("""0 press Space
0.05 hold Space
0.2 release Space
0.3 expect world.held == 12 && world.shots == 1
hold Space
release Space
+0.1 expect world.shots == 2 && world.held == 12
""")

        game.write_text("""
type World = { x: int }
type Move = { dx: int }
function start(): World { return { x: 0 } }
function step(w: World, cmd: Move): World { w.x += cmd.dx; return w }
""")
        drive("""0 set world.x = 3
0 input { dx: Math.trunc(10 / world.x) }
0.1 expect world.x == 21
""")
        drive("""0 input { dx: 0 }
1 input { dx: 1 }
expect world.x == 0
2 expect world.x == 60
""")
        for command in ["1 input { dx: 1 }", "+0.1", "until world.x > 0"]:
            drive("0 show world\n" + command, "script.txt:2: begin with what the player does")

        # A seeded start must consume the same sequence as a test with fake Random.
        game.write_text("""
function start(): int[] uses Random { return [randomInt(1000000000), randomInt(1000000000)] }
function step(w: int[], input: Input): int[] { return w }
""")
        drive(f"chance {0x5bd1e995}\n1 expect world == [194355700, 471545679]\n")

        # Rebuilding the bot's moves and showing the states both call start again.
        game.write_text("""
function start(): int uses Random { return randomInt(1000000) + 1 }
function bot(w: int, seed: int): int { return w }
function step(w: int, by: int): int { return w + by }
never("doubled", (a: int, b: int) => b == a * 2)
""")
        run = subprocess.run([compiler, "test", folder], capture_output=True, text=True, timeout=30)
        assert run.returncode == 1 and 'never "doubled"' in run.stdout, run
        saved = (Path(folder) / "replays" / "doubled.play").read_text()
        assert "chance 1\n" in saved, saved
        move = int(saved.split(" input ")[1].splitlines()[0])
        assert f"before: {move}\n    after:  {move * 2}" in run.stdout, run.stdout
        drive(saved, 'never "doubled"')

        # A bot replay for a rule broken by start() consists of just a timestamp.
        source = """
function start(): int { return -1 }
function step(world: int, input: int): int { return input }
never("negative", (w: int) => w < 0)
"""
        game.write_text(source)
        drive("0.00\n", 'never "negative", but this was true, after 0.00 s')
        game.write_text(source.replace("return -1", "return 0"))
        drive("0.00\n")


if __name__ == "__main__":
    check(sys.argv[1])
    print("each key ends on its own, and input is worked out where the script says it")
