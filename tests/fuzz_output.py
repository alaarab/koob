"""Compare a generated program with the same program run another way."""
import re
from subprocess import CompletedProcess


def without_calls(text):
    """What an executable says about a failure. Only `run` and `test` also show the calls that led to it."""
    return re.sub(r"\n  (in \S+, called from .+:\d+|\.\.\. \d+ calls? omitted \.\.\.)(?=\n|$)", "", text)


def same(want, got):
    if want.returncode != got.returncode or want.stdout != got.stdout:
        return False
    if want.returncode == 0:
        return want.stderr == got.stderr
    # A stopped program reports the error on stderr. Crashes are never a match.
    return want.returncode == 1 and bool(want.stderr.strip()) and want.stderr.strip() == got.stderr.strip()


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
    assert without_calls(calls + "\n") == "game:2: overflow\n" and without_calls("x\n  in f, called by\n") == "x\n  in f, called by\n"
    return "checked all rows, diagnostics and exit codes"
