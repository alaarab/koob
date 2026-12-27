"""Break either end of a delivery and replay the shortest failing order."""
from pathlib import Path
import subprocess
import sys
import tempfile

compiler = Path(sys.argv[1]).resolve()
examples = Path(__file__).resolve().parents[1] / "examples" / "orders"


def check(name, count, before, after, order, limit=None):
    good = examples / f"{name}.{compiler.stem}"
    source = good.read_text()
    assert before in source
    # A fresh variant imports the same library as the example.
    with tempfile.TemporaryDirectory(dir=examples.parents[1] / "target") as d:
        game = Path(d) / good.name
        broken = source.replace('"./orders"', '"../../examples/orders/orders"').replace(before, after)
        game.write_text(broken)
        replay = Path(d) / f"{name}.play"

        def run(status, *args):
            r = subprocess.run([compiler, *args], cwd=d, capture_output=True, text=True, timeout=10)
            out = r.stdout + r.stderr
            assert r.returncode == status, out
            return out

        if limit is not None:
            game.write_text(broken.replace("], 3, start()", f"], {limit}, start()"))
            assert "tried 9 orders up to 2 events" in run(0, "test", game, "--no-cache")
            assert not replay.exists()
            game.write_text(broken)
        replay.write_text("# keep this recording\n")
        out = run(1, "test", game, "--no-cache")
        assert f"tried {count} orders" in out and f"shortest failure: [{order}]" in out, out
        assert replay.read_text() == "# keep this recording\n"
        saved = replay.with_name(f"{name}-1.play")
        assert saved.read_text().splitlines()[::2] == [
            *("input " + event for event in order.split(", ")), "expect valid(world)"
        ]
        assert "this expectation is false" in run(1, "drive", game, saved)
        assert "ok, played" in run(0, "drive", good, saved)
        assert f"tried {count} orders" in run(0, "test", good, "--no-cache")


check("beacon", 15, "cmd.seen == b.address", "cmd.seen.target == b.address.target",
      "Event.Queue, Event.Restart, Event.Deliver", limit=2)
check("parcel", 4, "cmd.seen == p.address", "cmd.seen.round == p.address.round",
      "Event.Replace, Event.Deliver")
# A missing observation at the sender must also fail, as must rejecting all commands.
check("beacon", 15, "w.client = observe(w.beacon)", "", "Event.Restart, Event.Queue, Event.Deliver")
check("parcel", 4, "cmd.seen == p.address", "false", "Event.Deliver")
print("late and current commands checked at both ends, shortest failures replayed")
