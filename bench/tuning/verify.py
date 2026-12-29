import os
import re
import shutil
import tempfile
from pathlib import Path

from edits import ROOT, variants
from server import build, run

KOOB = os.getenv('KOOB', 'koob')
TARGET = Path(os.getenv('CARGO_TARGET_DIR', ROOT / 'target')).resolve()
TARGET.mkdir(exist_ok=True, parents=True)


def prepare(folder, game, rust):
    for path in (ROOT / game).glob('*.rs' if rust else '*.koob'):
        shutil.copy(path, folder)
    shutil.copy(ROOT / ('lib.rs' if rust else 'page.koob'), folder)


def verify(game):
    with tempfile.TemporaryDirectory(dir=TARGET) as tmp:
        folder = Path(tmp)
        prepare(folder, game, False)
        prepare(folder, game, True)
        expected = {}
        for name, code, _, _ in variants(game, False):
            (folder / 'game.koob').write_text(code)
            expected[name] = run([KOOB, 'run', '.'], folder).splitlines()
            assert len(expected[name]) == 1000, name
            if len(expected) > 1:
                assert expected[name] != list(expected.values())[-2], f"{name} did not change the match"
        for data in [False, True]:
            for name, code, numbers, _ in variants(game, True, data):
                (folder / 'numbers').write_text(numbers)
                if not data or name == 'start':
                    (folder / 'game.rs').write_text(code)
                    build(folder, 0, False)
                trace = run(['./tests', '--ignored', '--nocapture', '--test-threads=1'], folder)
                actual = re.findall(r'^([0-9]+)$', trace.replace('trace ... ', '\n'), re.M)
                if expected[name] != actual:
                    mismatch = next((i for i, (a, b) in enumerate(zip(expected[name], actual)) if a != b), 0)
                    raise ValueError((name, mismatch, expected[name][mismatch], actual[mismatch:mismatch+1], trace[:100]))
                print(game, 'data' if data else 'code', name, len(actual), actual[-1], flush=True)


if __name__ == '__main__':
    import sys
    for game in sys.argv[1:] or ["small", "lanes"]:
        verify(game)
