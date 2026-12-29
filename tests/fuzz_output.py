"""Compare a generated program with the same program run another way."""
import os, re
from subprocess import CompletedProcess


CALL = re.compile(r"\n  (?:in \S+, called from (?:page|.+:\d+)|\.\.\. (\d+) calls? omitted \.\.\.)(?=\n|$)")


def without_calls(text):
    """What an executable says about a failure. Only `run` and `test` also show the calls that led to it."""
    return CALL.sub("", text)


def same_text(want, got, built=False, windows=os.name == "nt"):
    """Whether two runs say the same. `built` is for an executable, which shows no calls. On Windows some of the outer calls can be
    missing, depending on the optimizer. The ones that both show still have to be the same."""
    if built:
        return without_calls(want) == got
    if want == got or not windows:
        return want == got
    # A call that was left out in the middle still has its place.
    calls = [[c for m in CALL.finditer(text) for c in ([None] * int(m[1]) if m[1] else [m[0]])] for text in (want, got)]
    return without_calls(want) == without_calls(got) and all(a == b or None in (a, b) for a, b in zip(*calls))


def same(want, got, built=False, windows=os.name == "nt"):
    if want.returncode != got.returncode or want.stdout != got.stdout:
        return False
    if want.returncode == 0:
        return want.stderr == got.stderr
    # A stopped program reports the error on stderr. Crashes are never a match.
    return want.returncode == 1 and bool(want.stderr.strip()) and same_text(want.stderr.strip(), got.stderr.strip(), built, windows)


def check():
    def result(text, code=0, error=""):
        return CompletedProcess([], code, text, error)

    text = "summary\ntotals\n" + "".join(f"row {i}\n" for i in range(8))
    want = result(text)
    assert same(want, result(text))
    assert not same(want, result(text.replace("row 7", "wrong")))
    assert not same(want, result(text.removesuffix("row 7\n")))
    assert not same(want, result(text + "extra\n"))
    assert not same(want, result(text, 1))
    for code in (-11, 2, 10):
        assert not same(result(text, code), result(text, code))
    failure = result("", 1, "game:2: overflow\n")
    assert same(failure, result("", 1, "game:2: overflow"))
    assert not same(failure, result("", 1, "game:3: overflow"))
    assert not same(failure, result("", 0, failure.stderr))
    calls = "game:2: overflow\n  in f, called from game:5\n  ... 1 call omitted ...\n  in g.h, called from a b:7"
    assert without_calls("overflow\n  in callback, called from page") == "overflow"
    assert without_calls(calls + "\n") == "game:2: overflow\n" and without_calls("x\n  in f, called by\n") == "x\n  in f, called by\n"
    assert same(result("", 1, calls), failure, built=True) and not same(result("", 1, calls), result("", 1, calls), built=True)
    # Outer calls can be missing on Windows, and only there.
    f, g, h = ("\n  in " + s for s in ("f, called from game:5", "g, called from game:6", "h, called from game:7"))
    top = "game:2: overflow"
    for a, b in [(top, top + f), (top + f, top + f + g)]:
        for a, b in [(a, b), (b, a)]:
            assert same_text(a, b, windows=True) and not same_text(a, b, windows=False)
            assert same(result("", 1, a), result("", 1, b), windows=True) and not same(result("", 1, a), result("", 1, b), windows=False)
    for a, b in [(top + f, top + g), (top + g, top + f + g), (top + f + h, top + f + g + h), (top + f, "game:3: overflow" + f), (top, "more\n" + top + f)]:
        assert not same_text(a, b, windows=True) and not same_text(b, a, windows=True), (a, b)
    assert not same_text(top + f, top + f.replace(":5", ":55"), windows=True)
    # Six calls, two that are left out, and six more.
    long = top + f * 6 + "\n  ... 2 calls omitted ..." + g * 6
    assert same_text(long, top + f * 7, windows=True) and same_text(long, top + f * 8 + g * 2, windows=True) and same_text(long, long, windows=False)
    for wrong in (top + f * 5 + g, top + f * 9, long.removesuffix(g) + h):
        assert not same_text(long, wrong, windows=True) and not same_text(wrong, long, windows=True), wrong
    assert not same_text(long, top + f * 7, windows=False)
    return "checked all rows, diagnostics and exit codes"
