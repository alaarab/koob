"""Check the compute path with a Vulkan CPU driver. Pass the release binary as argv[1]."""
from pathlib import Path
import subprocess
import sys
import tempfile


def run(*args, failure=None, contests=0):
    command = [sys.argv[1], "--gpu", "cpu", *args]
    proc = subprocess.run(command, text=True, capture_output=True, timeout=30)
    if failure is None:
        assert proc.returncode == 0, proc.stdout + proc.stderr
        assert "driver version" in proc.stdout, proc.stdout
        if contests:
            batches = contests if "--first-only" in args else 2 * contests
            assert proc.stdout.count("including waits") == batches, proc.stdout
            assert proc.stdout.count("retained") == batches - 1, proc.stdout
        else:
            assert "checked all 10000 margins" in proc.stdout, proc.stdout
    else:
        assert proc.returncode != 0 and failure in proc.stderr, proc.stdout + proc.stderr


run()
# A partial workgroup, new balance values, unit 192 and a second seed slice.
run("--contest", "65", "25", "200", "0", "--contest", "10003", "4", "20", "8", contests=2)
run("--slice", "63", "--contest", "129", "100", "200", "8", contests=1)
run("--slice", "10001", "--contest", "1", "1", "1", "0", failure="matches per submission")
run("--offset", "4294967293", "--contest", "2", "100", "65", "7", contests=1)
run("--first-only", "--contest", "1", "20000", "200", "8", contests=1)
run("--rules", str(Path(__file__).with_name("fixed.koob")))
with tempfile.TemporaryDirectory() as root:
    path = Path(root) / "rules.koob"

    # Changed table contents reuse one shader. A changed expression must not.
    paths = []
    for i, (points, cost) in enumerate([(4, 3), (2, 3), (2, 1)]):
        edit = Path(root) / f"edit{i}.koob"
        edit.write_text("function runMatch(x: int): int {\n"
                        f"  const table = [0, {points}]\n"
                        f"  return table[x & 1] - {cost}\n}}\n")
        paths.append(str(edit))
    output = subprocess.check_output([sys.argv[1], "--gpu", "cpu", "--edits", *paths],
                                     text=True, timeout=30)
    print(output, end="")
    assert output.count("new pipeline") == 2 and output.count("retained pipeline") == 1, output

    assert "streak wins 0, draws 0, steady wins 10000" in output, output

    def check(body, failure=None):
        path.write_text("function runMatch(x: int): int {\n" + body + "\n}\n")
        run("--rules", str(path), failure=failure)

    # Negative operands, large intermediates, masked shifts and sign extension.
    check("return ((-x * 1000000007) % -97) + ((-x << 65) >> 1)")
    check("return ((1 << 63) % x) + (x >> -1)")
    check("return (1 << 62) * -2")
    check("return Math.trunc((1 << 63) / x) + Math.trunc(x / -3)")
    check("return Math.trunc(x / (x - 7))", "seed 7 line 2: division by zero")
    check("return Math.trunc((1 << 63) / -x)", "seed 1 line 2: integer overflow")
    # The branch must not speculatively fail, even when glslc can see a bad index.
    check("""const table = [7, 13, 21]
if (x < 3 && table[x] > 0) return table[x]
return -x""")
    check("const table = [7, 13]\nreturn table[x]", "seed 2 line 3: index outside fixed list")
    check("return 9223372036854775807 + x", "seed 1 line 2: integer overflow")
    check("return (1 << 63) - x", "seed 1 line 2: integer overflow")
    check("return (1 << 62) * x", "seed 2 line 2: integer overflow")
    check("return x % (x - 7)", "seed 7 line 2: remainder by zero")
    check("return (1 << 63) % -x", "seed 1 line 2: integer overflow")
print("Vulkan CPU checks passed")
