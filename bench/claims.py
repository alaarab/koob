"""Writes the measured numbers in the README, the website and the docs from bench/languages/results.md, so that nobody copies them by hand.

usage: claims.py [--check]

They stand between <!-- numbers NAME --> and <!-- /numbers -->. --check changes nothing and fails if one differs from the results, or if the README or
the website has a measured number outside of these marks that isn't in BY_HAND below with its source."""
import html, json, pathlib, re, statistics, sys

root = pathlib.Path(__file__).resolve().parents[1]
RESULTS = "bench/languages/results.md"
FILES = ["README.md", "docs/index.html", "docs/speed.md", "READINESS.md"]
# Within 5 percent is even.
EVEN = 0.05
# Numbers that no table in the results has: how they are written, and where they come from.
BY_HAND = {
    "3.6 million": "Blood's own page, January 2027",
    "About 0.2 s": "Blood's own page, January 2027",
    "100 ms": "Rattle's own page, January 2027",
    "87 kB": "`koob web examples/grill -o page`, the size of page/index.html",
}

parts, computers = {}, {}
text = (root / RESULTS).read_text()
for about, samples in re.findall(r"^(.*; load at the start .*)\n\n<details>.*?```json\n(.*?)\n```", text, re.M | re.S):
    for title, part in json.loads(samples).items():
        assert title not in parts, f"{RESULTS} has {title} twice"
        parts[title], computers[title] = part["samples"], about


def part(start):
    """A table, and on how many threads it ran."""
    [title] = [t for t in parts if t.startswith(start)]
    return parts[title], title


def middle(title, row, way):
    return statistics.median(part(title)[0][row][way])


def ms(x):
    return f"{x:,.0f} ms"


def against_rust(title):
    """Each program with Koob's time divided by Rust's, and in which group it is."""
    groups = {"faster": [], "even": [], "slower": []}
    for row, by in part(title)[0].items():
        r = round(statistics.median(by["Koob"]) / statistics.median(by["Rust"]), 2)
        groups["faster" if r < 1 - EVEN else "slower" if r > 1 + EVEN else "even"].append((r, row.split(",")[0]))
    return {k: sorted(v) for k, v in groups.items()}


ONE, ALL, EDIT = "Running time on one core", "Running time on all cores", "From saving"
FEW, MANY = "a rule, one test reaches it", "a rule, many tests reach it"
RUSTS = {"Rust, 12 packages": "Rust in 12 packages", "Rust": "Rust in one package"}


def count(title):
    g = {k: len(v) for k, v in against_rust(title).items()}
    return f"faster in {g['faster']}, about the same in {g['even']} and slower in {g['slower']}"


def table(title):
    g = against_rust(title)
    rows = ["| Koob is faster | About the same | Rust is faster |", "|---|---|---|"]
    for i in range(max(map(len, g.values()))):
        rows.append("| " + " | ".join(f"{v[i][1]} {v[i][0]:.2f}" if i < len(v) else "" for v in g.values()) + " |")
    return "\n".join(rows).replace("|  |", "| |").replace("|  |", "| |")


def bars(title):
    """Every program as a bar from Rust's time, which is at two thirds of the width, to Koob's. What goes beyond the right end stops there."""
    out = []
    for kind, programs in against_rust(title).items():
        for r, name in programs:
            at = min(66.667 * r, 97.5) if r <= 1 else 66.667 + min((r - 1) / (against_rust(title)["slower"] or [(2, "")])[-1][0] * 52, 30.8)
            left, width = min(at, 66.667), abs(at - 66.667)
            out.append(f'<li class="{kind}"><b>{name}</b><span class="lane"><i style="left:{left:.1f}%;width:{width:.1f}%"></i><u style="left:{at:.1f}%"></u></span><em>{r:.2f}×</em></li>')
    return '<ul class="race">' + "\n".join(out) + "</ul>"


def edits():
    rows = ["| | Koob `watch` | " + " | ".join(RUSTS.values()) + " | Blood |", "|---|---|---|---|---|"]
    for name, row in (("One test reaches the edit", FEW), ("Many tests reach it", MANY)):
        rows.append(f"| {name} | **{ms(middle(EDIT, row, 'Koob watch'))}** | " + " | ".join(ms(middle(EDIT, row, w)) for w in (*RUSTS, "Blood")) + " |")
    return "\n".join(rows)


def skewers():
    out = []
    for name, row in (("One test reaches the edit", FEW), ("Many tests reach it", MANY)):
        times = sorted((middle(EDIT, row, way), who) for way, who in {"Koob watch": "Koob", "Blood": "Blood", **RUSTS}.items())
        out.append(f'      <div><h3>{name}</h3><ul class="skewers">' + "\n".join(
            f'<li><span class="who">{who}</span><span class="blade"><i class="meat" style="width:max({t / times[-1][0] * 100:.2f}%,14px)"></i></span><span class="ms">{ms(t)}</span></li>'
            for t, who in times) + "</ul></div>")
    return "\n".join(out)


def span(way):
    low, high = (middle(EDIT, row, way) for row in (FEW, MANY))
    return f"{low:,.0f} to {ms(high)}"


def spread(title):
    all_of = [x for v in against_rust(title).values() for x in v]
    return f"from {min(all_of)[0]:.2f} to {max(all_of)[0]:.2f} times as long as plain Rust in {len(all_of)} programs"


def sources():
    rows = ["| Number | Where it comes from |", "|---|---|"]
    for title, about in computers.items():
        computer, threads, koob = re.match(r"(.*?), (\d+) threads; .*?koob (v[\d.]+(?: \(.*?\))?)", about).groups()
        commit = re.search(r"#(\w{7})", koob)
        rows.append(f"| {title} | [results]({'../' + RESULTS}): {computer.replace('(R)', '').replace('(TM)', '')}, {1 if title == ONE else threads} {'thread' if title == ONE else 'threads'} "
                    f"for each language, Koob {koob.split()[0][1:]}" + (f" at {commit[1]}" if commit else "") + " |")
    return "\n".join(rows + [f"| {n} | {s} |" for n, s in BY_HAND.items()])


BLOCKS = {
    "one-core": lambda: table(ONE), "one-core-count": lambda: count(ONE), "one-core-bars": lambda: bars(ONE), "one-core-spread": lambda: spread(ONE),
    "all-cores": lambda: table(ALL), "all-cores-count": lambda: count(ALL),
    "edits": edits, "edits-bars": skewers, "edits-koob": lambda: span("Koob watch"), "edits-rust": lambda: span("Rust, 12 packages"), "sources": sources,
}
MARK = re.compile(r"(<!-- numbers ([\w-]+) -->)(.*?)(<!-- /numbers -->)", re.S)
MEASURED = re.compile(r"\d[\d.,]*(?: million)?\s?(?:ms|ns|µs|s|kB|KiB|MB|GB|×|%|percent|times)(?![\w-])|\d[\d.,]* million")
wrong, used = [], set()


def fill(m):
    used.add(m[2])
    line = "\n" if "\n" in m[3] else ""
    return m[1] + line + BLOCKS[m[2]]() + line + m[4]


for name in FILES:
    path = root / name
    old = path.read_text()
    assert old.count("<!-- numbers ") == old.count("<!-- /numbers -->") == len(MARK.findall(old)), f"{name}: a mark is missing"
    new = MARK.sub(fill, old)
    if "--check" not in sys.argv:
        path.write_text(new)
    elif new != old:
        wrong.append(f"{name}: a number differs from {RESULTS}. Run bench/claims.py.")
    if name in ("README.md", "docs/index.html"):
        rest = html.unescape(re.sub(r"<(style|script|svg)\b.*?</\1>|<[^>]*>", " ", MARK.sub(" ", new), flags=re.S))
        for n in BY_HAND:
            rest = rest.replace(n, " ")
        wrong += [f"{name}: {m[0]!r} has no source, in: {rest[max(m.start() - 50, 0):m.end() + 20]!r}" for m in MEASURED.finditer(rest)]
if missing := set(BLOCKS) - used:
    wrong.append(f"nothing uses {sorted(missing)}")
print("\n".join(wrong) or f"{len(used)} numbers and tables are as in {RESULTS}, and every other one has a source")
sys.exit(bool(wrong))
