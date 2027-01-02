"""A loop over `s.words()` finds one word at a time, unless the cores share its rounds. Nothing but the time may change: not if
the loop is left early, changes the text that it goes through, or keeps a word for longer than its round. Random loops run
without the optimizer, which makes the whole list first, with it, and with every loop on several cores. Some are built with
checks for memory that is used after it was given back, or never given back.
Usage: python3 tests/fuzz_words.py COMPILER SEED SECONDS"""
import collections, os, pathlib, random, re, subprocess, sys, tempfile
from enough import Enough
from fuzz_copies import checking

shapes = collections.Counter()
TEXTS = ["", "  ", " a", "ab c  é\\n\\tab dd", "é é ab ab c", "x" * 40 + " y", "\\r\\n a\\t", "c b a ab é c b a ab é", "ab"]


def use(n, text):
    shapes[n] += 1
    return text


def statement(depth, w):
    pad = "  " * (depth + 1)
    texts = ["last", "t", "best", w]
    kinds = [
        lambda: use("kept as the last one", f"last = {w}"),
        lambda: use("kept as the best one", f"if ({w}.length > best.length) best = {w}"),
        lambda: use("added to a list", f"kept.push({w})"),
        lambda: use("put into a new list", f"kept = {rnd.choice([f'[{w}]', '[]', f'[last, {w}]'])}"),
        lambda: use("counted", f"counts[{w}] = (counts[{w}] ?? 0) + 1"),
        lambda: use("put into an object", f"b.text = {w}"),
        lambda: use("the text grows", f"t += {w}"),
        lambda: use("the text is another", f"t = {rnd.choice(texts)}"),
        lambda: f"n += {w}.length * {rnd.randint(1, 8)}",
        lambda: f"n += {w}.charCodeAt(n % {w}.length)",
        lambda: "if (kept.length > 0) last = kept[kept.length - 1]",
        lambda: use("continue", f"if (n % {rnd.randint(2, 5)} == 0) continue"),
        lambda: use("break", f"if (kept.length > {rnd.randint(1, 6)}) break"),
        lambda: use("return", f'if ({w} == "{rnd.choice(["ab", "é", "c"])}") return {rnd.choice([w, "last", "`${n}` + t"])}'),
    ]
    if depth < 4:
        kinds += [
            lambda: f"if (n % {rnd.randint(2, 3)} == 1) {{\n{block(depth + 1, w)}{pad}}}",
            lambda: use("a loop over words in one", words(depth, rnd.choice(["s", "t", "last", "b.text", f'({w} + " " + last)']), f"w{depth}")),
            lambda: f"for (let k{depth} = 0; k{depth} < {rnd.randint(1, 3)}; k{depth}++) {{\n{block(depth + 1, w)}{pad}}}",
        ]
    return f"{pad}{rnd.choice(kinds)()}\n"


def block(depth, w):
    return "".join(statement(depth, w) for _ in range(rnd.randint(1, 4)))


def words(depth, text, w):
    pad = "  " * (depth + 1)
    return f"for (const {w} of {text}.words()) {{\n{block(depth + 1, w)}{pad}}}"


def program():
    code = ["type Bag = { text: string }"]
    for k in range(4):
        code.append(f"""function f{k}(s: string): string {{
  let t = s
  let last = ""
  let best = ""
  let n = 0
  let kept: string[] = []
  let counts: Record<string, int> = {{}}
  let b: Bag = {{ text: s }}
  {words(0, rnd.choice(["s", "t", "b.text"]), "w")}
  return `${{last}}|${{best}}|${{n}}|${{kept}}|${{counts}}|${{b}}|${{t.length}}`
}}""")
    texts = ", ".join(f'"{s}"' for s in TEXTS)
    code += ["function main() uses Console {", f"  for (const s of [{texts}]) {{"] + [f"    console.log(f{k}(s))" for k in range(4)] + ["  }", "}"]
    return "\n".join(code) + "\n"


def run(*cmd, **env):
    try:
        r = subprocess.run([str(c) for c in cmd], capture_output=True, encoding="utf-8", errors="backslashreplace", timeout=60, env={**os.environ, **env})
    except subprocess.TimeoutExpired:
        return "took too long"
    return r.stdout + (f"exit {r.returncode}: {(r.stderr or r.stdout)[:3000]}" if r.returncode else "")


def main():
    count, checked, one_by_one = 0, 0, 0
    name = pathlib.Path(compiler).stem
    with tempfile.TemporaryDirectory() as d:
        clang = checking(pathlib.Path(d))
        enough = Enough(seconds, programs=20, **({"with_checked_memory": 5} if clang else {}))
        path = pathlib.Path(d) / f"p.{name}"
        while enough.more(programs=count, with_checked_memory=checked):
            code = program()
            path.write_text(code, encoding="utf-8")
            count += 1
            want = run(compiler, "run", path, SKIP_OPTIMIZER="1")
            assert "exit" not in want and want.count("\n") == 4 * len(TEXTS), f"{code}\n{want}"
            ways = {"with the optimizer": run(compiler, "run", path)}
            if count % 4 == 0:
                ways["on several cores"] = run(compiler, "run", path, SHARE_ALL="1")
            if count % 4 == 1 and clang:
                checked += 1
                ways["with checked memory"] = run(compiler, "build", path, "-o", f"{d}/built", CLANG=str(clang)) or run(f"{d}/built")
            if count <= 20:
                # Without this, a change to the optimizer could bring the lists back and nobody would see it here.
                shown = subprocess.run([compiler, "run", str(path)], capture_output=True, encoding="utf-8", errors="replace", env={**os.environ, "SHOW_CODE": "1"}).stderr
                one_by_one += len(re.findall(r'"slice",', shown)) > 1
            for how, got in ways.items():
                if got != want:
                    keep = pathlib.Path(tempfile.gettempdir()) / f"fuzz_words_{seed}_{count}.{name}"
                    keep.write_text(code, encoding="utf-8")
                    sys.exit(f"{keep} is wrong {how}. It says\n{got[:3000]}\nand should say\n{want[:3000]}")
    assert one_by_one >= 15, f"only {one_by_one} of 20 programs took one word at a time"
    missing = [k for k in ALL if not shapes[k]]
    assert not missing, f"these never came: {missing}"
    memory = "memory checks skipped on Windows" if clang is None else f"{checked} ran with checked memory"
    print(f"seed {seed}: {count} programs do the same with one word at a time. {memory} {enough}")


ALL = ["kept as the last one", "kept as the best one", "added to a list", "put into a new list", "counted", "put into an object", "the text grows",
    "the text is another", "continue", "break", "return", "a loop over words in one"]
if __name__ == "__main__":
    compiler, seed, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
    rnd = random.Random(seed)
    main()
