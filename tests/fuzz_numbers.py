"""Compare arithmetic on literals and on input with Python, at both precisions.
Usage: python3 tests/fuzz_numbers.py COMPILER SEED SECONDS"""
import math, os, pathlib, random, struct, subprocess, sys, tempfile
from enough import Enough

compiler, seed, seconds = sys.argv[1], int(sys.argv[2]), float(sys.argv[3])
rnd = random.Random(seed)
low, high = -(1 << 63), (1 << 63) - 1
edges = [low, low + 1, -65, -64, -63, -1, 0, 1, 63, 64, 65, 1 << 24, 1 << 53, high]


def literal(n):
    return "(-9223372036854775807 - 1)" if n == low else str(n)


def trail(bits):
    """Independent updates can run in lanes. The last update needs the preceding element."""
    def number(x):
        return struct.unpack("f", struct.pack("f", x))[0] if bits == 32 else x

    start, n = rnd.randrange(3), rnd.randrange(24)
    xs = [number(rnd.uniform(-10, 10)) for _ in range(n)]
    a, b = number(rnd.uniform(-2, 2)), number(rnd.uniform(-2, 2))
    want = xs.copy()
    for i in range(start, n):
        want[i] = number(number(want[i] * a) + b)
    for i in range(1, n):
        want[i] = number(want[i] - want[i - 1])
    return f"""  let trail: number[] = {xs}
  const before = trail
  for (let i = {start}; i < trail.length; i++) trail[i] = trail[i] * {a} + {b}
  for (let i = 1; i < trail.length; i++) trail[i] -= trail[i - 1]
  console.log(before == {xs}, trail == {want})"""


def motion():
    """Two adjacent lanes can share work. A read of the previous result cannot."""
    n, steps = rnd.randrange(1, 35), rnd.randrange(1, 14)
    items = [[rnd.randrange(-40, 41) for _ in range(4)] for _ in range(n)]
    start = ", ".join(f"{{ x: {x}.0, y: {y}.0, vx: {vx}.0, vy: {vy}.0 }}" for x, y, vx, vy in items)
    wind = rnd.randrange(-8, 9) / 8
    result = []
    for x, y, vx, vy in items:
        for _ in range(steps):
            vx += wind
            vy += 0.25
            x += vx
            y += vy
            x -= vx
            y -= x
        result.append(f"{{ x: {x}, y: {y}, vx: {vx}, vy: {vy} }}")
    return f"""  let units: Unit[] = [{start}]
  const saved = units
  for (let tick = 0; tick < {steps}; tick++) {{
    for (const u of units) {{
      u.vx += {wind}
      u.vy += 0.25
      u.x += u.vx
      u.y += u.vy
    }}
    for (const u of units) {{
      u.x -= u.vx
      u.y -= u.x
    }}
  }}
  console.log(saved == [{start}], units == [{", ".join(result)}])"""


def program(bits):
    # x goes all the way from subnormal to near the largest finite number.
    first, last = (-149, 127) if bits == 32 else (-1074, 1023)
    source = [f"""const FLOAT_BITS = {bits}
type Unit = {{ x: number, y: number, vx: number, vy: number }}
// FNV-1a over the bytes of b, and a sum that a loop can share between lanes or cores.
function fold(a: int, b: int): int {{
  let h = a
  let sum = b
  for (let i = 0; i < 64; i += 8) h = (h ^ (b >> i & 0xff)) *% 0x100000001b3
  for (let i = 0; i < 9; i++) sum = sum +% (a *% i -% b)
  return h ^ sum
}}
function value(x: number, limit: number): number {{
  if (x < 0.0) return limit
  return x
}}
function winner(xs: number[], limit: number): int {{
  let best = limit
  let hit = -1
  for (let i = 0; i < xs.length; i++) {{
    const v = value(xs[i], limit)
    if (v < best) {{
      best = v
      hit = i
    }}
  }}
  return hit
}}
function show(a: int, b: int, x: number) uses Console {{
  let v = [a, a]
  v[0] <<= b
  v[1] >>= b
  const divisor = b == 0 || (b == -1 && a == -9223372036854775807 - 1) ? 1 : b
  console.log(v[0], v[1], remainder(a, b | 1), Math.floor(a / 64), a % 64, a % divisor)
  let w = [a, a, a]
  w[0] +%= b
  w[1] -%= b
  w[2] *%= b
  console.log(a +% b, a -% b, a *% b, w[0] == a +% b, w[1] == a -% b, w[2] == a *% b, fold(a, b))
  console.log(Math.lowestBit(a), Math.highestBit(a), Math.countBits(a), Math.lowestBit(a & b), Math.highestBit(a & b), Math.countBits(a & b))
  console.log(Math.sin(x), Math.cos(x), Math.hypot(x, 0), parseFloat(String(x)) == x)
}}
function main() uses Console {{
  const words = readInput().words()
  for (let i = 0; i < words.length; i += 3) show(parseInt(words[i]), parseInt(words[i + 1]), parseFloat(words[i + 2]))"""]
    lines, want = [], []
    for i in range(64):
        a = rnd.choice(edges) if i % 2 else rnd.randint(low, high)
        b = rnd.choice(edges) if i % 3 else rnd.randint(low, high)
        x = math.ldexp(rnd.uniform(-1.99, 1.99), rnd.randint(first, last))
        if bits == 32:
            x = struct.unpack("f", struct.pack("f", x))[0]
        lines.append(f"{a} {b} {x}")
        left = ((a << (b & 63)) - low) % (1 << 64) + low
        right = a >> (b & 63)
        rem = abs(a) % 64 * (-1 if a < 0 else 1)
        signed = abs(a) % abs(b or 1) * (-1 if a < 0 else 1)
        want.append(f"{left} {right} {a % abs(b | 1)} {a // 64} {rem} {signed}")
        wrap = lambda n: (n - low) % (1 << 64) + low
        h = a
        for k in range(0, 64, 8):
            h = wrap((h ^ (b >> k & 0xff)) * 0x100000001b3)
        fold = h ^ wrap(b + sum(a * k - b for k in range(9)))
        want.append(f"{wrap(a + b)} {wrap(a - b)} {wrap(a * b)} true true true {fold}")
        places = lambda n: f"{(n & -n).bit_length() - 1 if n else 64} {(n % (1 << 64)).bit_length() - 1} {(n % (1 << 64)).bit_count()}"
        want.append(f"{places(a)} {places(a & b)}")
        want.append((math.sin(x), math.cos(x), abs(x)))
    for n in rnd.sample(range(len(lines)), 6):
        a, b, x = lines[n].split()
        source.append(f"  show({literal(int(a))}, {literal(int(b))}, {x})")
        want.extend(want[4 * n:4 * n + 4])
    # Ties, misses, NaNs and values that tie only after rounding.
    for _ in range(8):
        choices = ["-1.0", "-0.0", "0.0", "0 / 0", "1 / 0", "16777216.0", "16777217.0"]
        values = rnd.choices(choices, k=rnd.randrange(1, 24))
        limit = rnd.choice(choices)
        def decimal(x):
            v = {"0 / 0": math.nan, "1 / 0": math.inf}.get(x)
            if v is None:
                v = float(x)
            return struct.unpack("f", struct.pack("f", v))[0] if bits == 32 else v
        best, hit = decimal(limit), -1
        for i, x in enumerate(map(decimal, values)):
            if x >= 0 and x < best:
                best, hit = x, i
        source.append(f"  console.log(winner([{', '.join(values)}], {limit}))")
        want.append(str(hit))
    source.append(motion())
    want.append("true true")
    source.append(trail(bits))
    want.append("true true")
    return "\n".join(source) + "\n}\n", "\n".join(lines), want


def run(*cmd, data="", **env):
    p = subprocess.run(cmd, input=data, text=True, capture_output=True, timeout=20, env={**os.environ, **env})
    assert p.returncode == 0, (cmd, p.stdout, p.stderr)
    return p.stdout.splitlines()


def compare(got, want, bits):
    assert len(got) == len(want), (len(got), len(want))
    for i, (row, expected) in enumerate(zip(got, want)):
        if isinstance(expected, str):
            assert row == expected, (i, row, expected)
            continue
        a, b, c, d = row.split()
        assert d == "true", (i, row)
        tol = 1e-7 if bits == 32 else 1e-15
        assert abs(float(a) - expected[0]) < tol and abs(float(b) - expected[1]) < tol, (i, row, expected)
        length = struct.unpack("f", struct.pack("f", float(c)))[0] if bits == 32 else float(c)
        assert length == expected[2], (i, row, expected)


enough = Enough(seconds, programs=4, built=2)
count = built = 0
with tempfile.TemporaryDirectory() as d:
    path = pathlib.Path(d) / ("numbers." + pathlib.Path(compiler).name)
    exe = pathlib.Path(d) / "built"
    # Remainder must still fail on the overflowing division, even though
    # the mathematical remainder would be zero.
    path.write_text("""function main() uses Console {
  const words = readInput().words()
  console.log(parseInt(words[0]) % parseInt(words[1]))
}
""")
    run(compiler, "build", path, "-o", exe)
    for cmd in ([compiler, "run", path], [exe]):
        for a, b in [(low, -1), (low, 0), (17, 0), (0, 0)]:
            p = subprocess.run(cmd, input=f"{a} {b}", text=True, capture_output=True, timeout=20)
            assert p.returncode and ":3: integer overflow" in p.stderr + p.stdout, (seed, a, b, p)

    while enough.more(programs=count, built=built):
        bits = 32 if count % 2 else 64
        source, data, want = program(bits)
        path.write_text(source)
        try:
            compare(run(compiler, "run", path, data=data), want, bits)
            compare(run(compiler, "run", path, data=data, SKIP_OPTIMIZER="1"), want, bits)
            if count % 20 < 2:
                run(compiler, "build", path, "-o", exe)
                compare(run(exe, data=data), want, bits)
                built += 1
        except Exception:
            print(seed, count, source, data, sep="\n")
            raise
        count += 1
print(f"{count} programs, {built} built {enough}")
