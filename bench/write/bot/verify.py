"""Check every schedule and plan against an independent model."""

from functools import cache
from itertools import product
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory


@cache
def breaches(wave, power, scouts):
    # Key each enemy by its arrival tick. Position follows from its age.
    speeds = {0: 1, 2: 1, 4: 1, 6: 1}
    if scouts:
        speeds.update({1: 2, 5: 2})
    health = {start: wave + (speed == 1) for start, speed in speeds.items()}
    escaped = 0
    for tick in range(11):  # Final arrival at 6 can take five shots.
        targets = [start for start in health if start <= tick]
        if targets:
            target = max(targets, key=lambda start: ((tick - start) * speeds[start], -start))
            health[target] -= power
        for start in targets:
            if health[start] <= 0:
                del health[start]
            elif (tick - start + 1) * speeds[start] >= 5:
                escaped += 1
                del health[start]
    return escaped


def play(schedule, moves):
    hp = 8
    for wave, heavy in enumerate(schedule, 1):
        if wave > len(moves):
            return hp, wave - 1, f"next {heavy}"
        for lane in "LR":
            power = 1 + moves[:wave].count(lane)
            hp -= breaches(wave, power, lane == heavy)
        if hp <= 0:
            return 0, wave, "lost"
    return hp, len(schedule), "won"


def cases():
    games, plans = {}, {}
    strings = [["".join(p) for p in product("LR", repeat=n)] for n in range(9)]
    for length in range(1, 9):
        for schedule in strings[length]:
            options = []
            for size in range(length + 1):
                for moves in strings[size]:
                    hp, wave, status = play(schedule, moves)
                    result = f"{wave} {hp} {status}"
                    games[f"{schedule} {moves}".rstrip()] = result
                    if size == length:
                        options.append((-hp, -wave, moves[:wave], result))
            _, _, moves, result = min(options)
            plans[schedule] = f"{moves} {result}"
    return games, plans


def verify(folder, expected, compiler, temp):
    koob, rust = temp / "koob-game", temp / "rust-game"
    subprocess.run([compiler, "build", folder, "-o", koob], check=True)
    subprocess.run(["rustc", "--edition=2021", "-O", folder / "main.rs", "-o", rust], check=True)
    extras = {"\vL\f\t\r": expected["L"], "Ｌ": "invalid", "L\u00a0R": "invalid",
              "L\vR": "1 8 won" if folder.name == "fight" else "invalid"}
    inputs = {**expected, **extras}
    rows = "\n".join(inputs) + "\n"
    for cmd in ([compiler, "run", folder], [koob], [rust]):
        lines = subprocess.check_output(cmd, input=rows, text=True).splitlines()
        if len(lines) != len(inputs):
            raise SystemExit(f"{cmd} returned {len(lines)} rows, expected {len(inputs)}")
        for (row, want), got in zip(inputs.items(), lines):
            if got != want:
                raise SystemExit(f"{cmd} on {row!r} gave {got!r}, expected {want!r}")
    print(f"{folder.name} passed {len(expected):,} cases and {len(extras)} input checks live, built and in Rust")


if __name__ == "__main__":
    compiler = sys.argv[1] if len(sys.argv) > 1 else "target/release/koob"
    root = Path(__file__).resolve().parents[1]
    games, plans = cases()
    with TemporaryDirectory() as temp:
        verify(root / "fight", games, compiler, Path(temp))
        verify(root / "bot", plans, compiler, Path(temp))
