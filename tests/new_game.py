"""Create, test and play the starter from a terminal and with taps. Usage: new_game.py COMPILER"""
import pathlib, subprocess, sys, tempfile

compiler = pathlib.Path(sys.argv[1]).resolve()
name = compiler.stem

with tempfile.TemporaryDirectory() as folder:
    def call(*args, code=0):
        result = subprocess.run([compiler, *args], cwd=folder, capture_output=True, text=True, timeout=15)
        assert result.returncode == code, result.stdout + result.stderr
        return result.stdout + result.stderr

    root = pathlib.Path(folder)
    out = call("new")
    assert "0 failed, 2 passed" in out and "#####.." in out, out
    game = root / "game"
    assert (game / "AGENTS.md").read_text().startswith(call("guide", "--short"))
    assert f"{name} play ." in (game / "AGENTS.md").read_text()
    assert "0 failed, 2 passed" in call("test", game, "--no-cache")
    assert "All on in 3 moves" in call("run", game, "147")
    assert "All on" not in call("run", game, "14")
    script = root / "taps.play"
    script.write_text("""0 touch 60 135
0.1 lift
0.2 touch 300 135
0.3 lift
0.4 touch 540 135
0.5 expect won(world) && world.moves == 3
draw
press Space
0.6 expect world == start()
""")
    call("drive", game, script)

    # Starting a game runs tests immediately. Never include someone else's files.
    occupied = root / "busy"
    occupied.mkdir()
    original = occupied / f"other.{name}"
    original.write_text('test("old", () => { expect(false) })')
    assert "empty" in call("new", occupied, "--game", code=2)
    assert list(occupied.iterdir()) == [original]
    assert original.read_text() == 'test("old", () => { expect(false) })'
    assert "empty" in call("new", code=2)
    assert "All on in 3 moves" in call("run", game, "147")
    for args in [("new", "--game", "with spaces"), ("new", "nested/here", "--game")]:
        assert "0 failed, 2 passed" in call(*args)
    call("new", "--oops", code=2)
    assert not (root / "--oops").exists()

    call("new", "app")
    assert "pass greet" in call("test", "app", "--list")

# A person at a terminal can finish the puzzle in the same command. Use
# pipes above to verify that redirected commands never wait for input.
if sys.platform in ("linux", "darwin"):
    import os, pty
    with tempfile.TemporaryDirectory() as folder:
        master, slave = pty.openpty()
        try:
            with subprocess.Popen([compiler, "new"], cwd=folder, stdin=slave, stdout=slave, stderr=slave) as p:
                os.write(master, b"7\n")
                try:
                    assert p.wait(timeout=15) == 0
                finally:
                    if p.poll() is None:
                        p.kill()
                output = os.read(master, 4096).decode()
                assert "#####.." in output and "All on in 3 moves" in output, output
        finally:
            os.close(master)
            os.close(slave)

print("created, tested, solved and restarted a game without a window")
