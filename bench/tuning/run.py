"""Run from a checkout. Use a fresh project per series, warm it before timing."""
import argparse
import json
import os
import queue
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from contextlib import contextmanager
from pathlib import Path

from edits import ROOT, variants
from verify import KOOB, TARGET, prepare, verify
from report import report

sys.path.insert(0, str(ROOT.parent / 'devspeed'))
from common import counter, save

clock = time.perf_counter_ns


@contextmanager
def process(args, folder):
    p = subprocess.Popen(args, cwd=folder, env=dict(os.environ, NO_OPEN='1'),
                         stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    lines = queue.Queue()

    def drain():
        for line in p.stdout:
            if line.startswith("./") and ".koob:" in line:
                print(line.rstrip(), file=sys.stderr)
            lines.put((clock(), line.strip()))
        lines.put((clock(), None))

    threading.Thread(target=drain, daemon=True).start()

    def answer(pattern='.'):
        deadline = time.monotonic() + 30
        recent = []
        for _ in range(5000):
            try:
                t, line = lines.get(timeout=max(0, deadline - time.monotonic()))
            except queue.Empty:
                raise TimeoutError((args, pattern, recent[-10:]))
            if line is None:
                raise RuntimeError((args, recent[-10:]))
            if re.search(pattern, line):
                return t, line
            recent.append(line)
        raise RuntimeError('too much output')

    def pixels(**request):
        print(json.dumps(request), file=p.stdin, flush=True)
        t, line = answer()
        return t, json.loads(line)

    try:
        yield answer, pixels
    finally:
        p.stdin.close()
        if args[0] != 'node':
            p.terminate()
        try:
            p.wait(timeout=5)
        except subprocess.TimeoutExpired:
            p.kill()
            p.wait(timeout=5)
            raise


def series(game, mode, opt, minute, phase, trial, pixels, read):
    rust = mode != 'koob'
    data = mode == 'data'
    cmd = ([sys.executable, ROOT / 'server.py', str(opt), mode] if rust else [KOOB, 'play', '.'])
    edits = list(variants(game, rust, data))
    with tempfile.TemporaryDirectory(dir=TARGET) as tmp:
        folder = Path(tmp)
        prepare(folder, game, rust)
        code = folder / ('game.rs' if rust else 'game.koob')
        numbers = folder / 'numbers'
        code.write_text(edits[0][1])
        numbers.write_text(edits[0][2])
        with process(cmd, folder) as (answer, _):
            url = answer('playing on ')[1].split()[-1]
            times = []
            for i, (name, text, values, pixel) in enumerate(edits):
                if i:
                    before = read()
                    start = clock()
                    save(numbers if data else code, values if data else text)
                seen, (tick, replayed, ms) = pixels(url=None if i else url, pixel=pixel)
                if name == 'wrong':
                    answer(r'shots_do_damage .*FAILED' if rust else 'FAIL shots do damage')
                tests, result = answer('test result:' if rust else r'\d+ failed, \d+ passed')
                failed = int(re.search(r'(\d+) failed', result)[1])
                passed = sum(map(int, re.findall(r'(\d+) (?:passed|cached)', result)))
                assert failed == (name == 'wrong') and failed + passed == (6 if game == 'small' else 36), result
                if not i:
                    _, (previous, _, _) = pixels(pixel=pixel, to=minute * 3600 if minute else 60)
                    continue
                instructions = None if before is None else read() - before
                assert tick >= replayed >= previous and min(tests, seen) > start, (name, tick, replayed, previous)
                previous = tick
                both = (max(tests, seen) - start) / 1e9
                row = dict(game=game, mode=mode, opt=opt, minute=minute, phase=phase, trial=trial,
                           edit=name, seen=(seen-start)/1e9, tests=(tests-start)/1e9, both=both,
                           tick=tick, reload_tick=replayed, reload_ms=ms, instructions=instructions,
                           load=os.getloadavg()[0], failed=failed)
                print(json.dumps(row), file=output, flush=True)
                times.append(both)
            pixels(url="about:blank")
            median = statistics.median(times[:10])
            print(game, phase, trial, mode, opt, minute, round(median, 4), flush=True)
            return median


def measure(game, passes, smoke):
    read = counter()
    os.environ.setdefault('CHROMIUM', shutil.which('chromium') or 'chromium')
    with process(['node', ROOT / 'pixels.cjs'], ROOT) as (_, pixels):
        def run(mode, opt=0, minute=0, phase='loop', trial=0):
            return series(game, mode, opt, minute, phase, trial, pixels, read)

        if smoke:
            for mode in ['koob', 'save', 'replay', 'data']:
                run(mode, minute=1, phase='smoke')
            return
        scores = {}
        for opt in (0, 1):
            for mode in ('save', 'replay'):
                scores[mode, opt] = run(mode, opt, phase='pilot')
        mode, opt = min(scores, key=scores.get)
        for trial in range(passes):
            for name in (['koob', mode] if trial % 2 == 0 else [mode, 'koob']):
                run(name, 0 if name == 'koob' else opt, trial=trial)
            run('data', opt, trial=trial)
        for minute in [1, 5, 10]:
            for name in ['koob', 'replay', 'save']:
                run(name, 0 if name == 'koob' else opt, minute, 'age')


if __name__ == '__main__':
    parser = argparse.ArgumentParser()
    parser.add_argument('games', nargs='*', default=['small', 'lanes'])
    parser.add_argument('--smoke', action='store_true')
    parser.add_argument('--capture-only', action='store_true')
    parser.add_argument('--passes', type=int, default=5)
    args = parser.parse_args()
    for game in args.games:
        if not args.capture_only:
            verify(game)
        path = TARGET / (game + ('-smoke' if args.smoke else '') + '.jsonl')
        with path.open('w') as output:
            measure(game, args.passes, args.smoke)
        print(path)
        if not args.smoke:
            report(path)
