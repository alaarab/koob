"""Edits files at random moments while `watch` runs, saving in the ways that editors do, and
checks that the last result is right once the edits stop.

usage: fuzz_watch.py COMPILER SEED SECONDS"""
import os, pathlib, random, re, subprocess, sys, tempfile, threading, time
from enough import Enough

compiler, seed, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
rng = random.Random(seed)
FILES = 5
enough = Enough(seconds, rounds=30)
rounds = edits = 0
with tempfile.TemporaryDirectory() as d:
    values = [1] * FILES

    def save(i):
        path = pathlib.Path(d, f"m{i}.{pathlib.Path(compiler).name}")
        code = f"function f{i}(): int {{ return {values[i]} }}\ntest(\"t{i}\", () => {{ expect(f{i}() + f{(i + 1) % FILES}() * 0 == 1) }})\n" + "// more\n" * 500
        how = rng.randrange(3)
        if how == 0:
            path.write_text(code)
        elif how == 1:
            new = path.with_suffix(".new")
            new.write_text(code)
            for wait in range(200):
                try:
                    os.replace(new, path)
                    break
                except PermissionError:
                    # Windows refuses it while someone reads the old one, and an editor tries again.
                    if sys.platform != "win32" or wait == 199:
                        raise
                    time.sleep(0.005)
        else:
            with open(path, "w") as f:
                time.sleep(rng.random() * 0.004)
                f.write(code[:3000])
                f.flush()
                time.sleep(rng.random() * 0.004)
                f.write(code[3000:])

    for i in range(FILES):
        save(i)
    w = subprocess.Popen([compiler, "watch", d], stdout=subprocess.PIPE, text=True)
    results, heard = [], [time.time()]

    def listen():
        failed = set()
        for line in w.stdout:
            heard[0] = time.time()
            if m := re.match(r"FAIL (\S+)", line):
                failed.add(m[1])
            elif " cached. " in line:
                results.append(failed)
                failed = set()

    threading.Thread(target=listen, daemon=True).start()
    try:
        while enough.more(rounds=rounds):
            for _ in range(rng.randrange(1, 6)):
                i = rng.randrange(FILES)
                values[i] = rng.randrange(1, 4)
                save(i)
                edits += 1
                time.sleep(rng.random() * 0.012)
            want = {f"t{i}" for i in range(FILES) if values[i] != 1}
            stop = time.time() + 3
            while time.time() < stop and not (results and results[-1] == want):
                time.sleep(0.001)
            time.sleep(0.02)
            if not results or results[-1] != want:
                sys.exit(f"seed {seed}, edit {edits}: watch says {results[-1:]}, not {want}")
            rounds += 1
    finally:
        # Otherwise it goes on after a mistake here, and whoever started this waits for it.
        w.kill()
        w.wait()
print(f"seed {seed}: {edits} edits, and the last result was right in all {rounds} rounds {enough}")
