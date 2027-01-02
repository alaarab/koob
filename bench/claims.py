"""Writes the measured numbers in the README, the website and the docs from bench/languages/results.md, so that nobody copies them by hand.

usage: claims.py [--check]

They stand between <!-- numbers NAME --> and <!-- /numbers -->. --check changes nothing and fails if one differs from the results, or if the README or
the website has a measured number outside of these marks that isn't in BY_HAND below with its source."""
import html, json, math, pathlib, re, statistics, sys

root = pathlib.Path(__file__).resolve().parents[1]
RESULTS = "bench/languages/results.md"
# The same tables measured a second time. Both count together, so that we can't pick the better one.
AGAIN = "bench/languages/results-again.md"
FILES = ["README.md", "docs/index.html", "docs/speed.md", "READINESS.md"]
# Within 5 percent is even.
EVEN = 0.05
# Numbers that no table in the results has: how they are written, and where they come from.
BY_HAND = {
    "5 %": "EVEN in `bench/claims.py`",
    "3.6 million": "Blood's own page, January 2027",
    "About 0.2 s": "Blood's own page, January 2027",
    "100 ms": "Rattle's own page, January 2027",
    "90 kB": "`koob web examples/grill -o page`, the size of page/index.html",
}

parts, computers = {}, {}
for file in (RESULTS, AGAIN):
    seen = set()
    for about, samples in re.findall(r"^(.*; load at the start .*)\n\n<details>.*\n\n```json\n(.*)\n```", (root / file).read_text("utf-8"), re.M):
        for title, part in json.loads(samples).items():
            assert title not in seen, f"{file} has {title} twice"
            seen.add(title)
            if file == RESULTS:
                parts[title], computers[title] = part.get("samples", part), about
                continue
            # Everything but the load and the repeated runs has to be the same.
            same = lambda line: re.sub(r"load at the \w+ [\d.]+|\d+ runs repeated[^;]*", "", line)
            assert same(about) == same(computers[title]), f"{AGAIN} has {title} from another computer, day or version"
            for row, by in part["samples"].items():
                for way, times in by.items():
                    parts[title][row][way] += times


def part(start):
    """A table, and on how many threads it ran."""
    [title] = [t for t in parts if t.startswith(start)]
    return parts[title], title


def middle(title, row, way):
    return statistics.median(part(title)[0][row][way])


def ms(x):
    return f"{x:,.0f} ms"


def rust(by):
    """The fastest way that Rust has in a row, so that Koob is never compared with a slower one."""
    return min(statistics.median(times) for way, times in by.items() if way.startswith("Rust"))


def against_rust(title):
    """Each program with Koob's time divided by Rust's, and in which group it is. On all cores without those that can't be split."""
    groups = {"faster": [], "even": [], "slower": []}
    for row, by in part(title)[0].items():
        if row.endswith(", on one core"):
            continue
        r = round(statistics.median(by["Koob"]) / rust(by), 2)
        groups["faster" if r < 1 - EVEN else "slower" if r > 1 + EVEN else "even"].append((r, row))
    return {k: sorted(v) for k, v in groups.items()}


ONE, ALL, EDIT, BUILD = "Running time on one core", "Running time on all cores", "From saving", "An optimized build"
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
    """Every program as a bar from Rust's time, which is at two thirds of the width, to Koob's. Twice as long and half as long are equally far from it."""
    groups = against_rust(title)
    far = [math.log2(r) for v in groups.values() for r, _ in v]
    wide = min(30.8 / max(max(far), 0.01), 63 / max(-min(far), 0.01), 33.333)
    out = []
    for kind, programs in groups.items():
        for r, name in programs:
            at = 66.667 + wide * math.log2(r)
            out.append(f'<li class="{kind}"><b>{name}</b><span class="lane"><i style="left:{min(at, 66.667):.1f}%;width:{abs(at - 66.667):.1f}%"></i><u style="left:{at:.1f}%"></u></span><em>{r:.2f}×</em></li>')
    return '<ul class="race">' + "\n".join(out) + "</ul>"


def cells(title, ways):
    """Every program with the median of each language, and Koob's time divided by the fastest Rust's."""
    rows = ["| milliseconds | " + " | ".join(ways) + " | Koob / fastest Rust |", "|---|" + "---|" * (len(ways) + 1)]
    for row, by in part(title)[0].items():
        ms = [statistics.median(by[w]) for w in ways]
        rows.append(f"| {row} | " + " | ".join(f"{x:,.0f}" if x >= 20 else f"{x:.1f}" for x in ms) + f" | {ms[0] / rust(by):.2f} |")
    return "\n".join(rows)


def conditions(title, link=False):
    """On which computer, when, with how many cores and with which versions a table was measured."""
    about = computers[part(title)[1]]
    cpu = re.sub(r"\(R\)|\(TM\)|^\d+th Gen | CPU.*", "", about.split(",")[0]).strip()
    day = re.search(r"; (\d{4}-\d\d-\d\d)", about)[1]
    cores = "1" if title == ONE else re.search(r"cores for each language: (\d+)", about)[1]
    koob, commit = re.search(r"koob v([\d.]+)", about)[1], re.search(r"#(\w{7})\w*\)", about)
    rust, blood = re.search(r"rustc ([\d.]+)", about)[1], re.search(r"blood ([\d.]+)", about)[1]
    command = re.search(r"`run.py (.*?)`", about)[1]
    return (f"{cpu}, {day}, {cores} {'core' if cores == '1' else 'cores'} for each language, Koob {koob}" + (f" at {commit[1]}" if commit else "")
            + f", Rust {rust}, Blood {blood}, medians of {len(list(part(title)[0].values())[-1]['Koob'])} runs" + f", `bench/languages/run.py {command.strip()}`" * link)


def edits():
    rows = ["| | Koob `watch`, keeps running | Koob, started anew | " + " | ".join(RUSTS.values()) + " | Blood |", "|---|---|---|---|---|---|"]
    for name, row in (("One test reaches the edit", FEW), ("Many tests reach it", MANY)):
        rows.append(f"| {name} | **{ms(middle(EDIT, row, 'Koob watch'))}** | " + " | ".join(ms(middle(EDIT, row, w)) for w in ("Koob", *RUSTS, "Blood")) + " |")
    return "\n".join(rows)


def skewers():
    out = []
    for name, row in (("One test reaches the edit", FEW), ("Many tests reach it", MANY)):
        times = sorted((middle(EDIT, row, way), who) for way, who in {"Koob watch": "Koob", "Koob": "Koob, anew", "Blood": "Blood", "Rust": "Rust", "Rust, 12 packages": "Rust, split"}.items())
        out.append(f'      <div><h3>{name}</h3><ul class="skewers">' + "\n".join(
            f'<li><span class="who">{who}</span><span class="blade"><i class="meat" style="width:max({t / times[-1][0] * 100:.2f}%,14px)"></i></span><span class="ms">{ms(t)}</span></li>'
            for t, who in times) + "</ul></div>")
    return "\n".join(out)


def span(way):
    low, high = (middle(EDIT, row, way) for row in (FEW, MANY))
    return f"{low:,.0f} to {ms(high)}"


def unchanged():
    row = "nothing changed"
    return f"{ms(middle(EDIT, row, 'Koob'))}, in Rust {min(middle(EDIT, row, w) for w in RUSTS):,.0f} and in Blood {middle(EDIT, row, 'Blood'):,.0f}"


def sizes():
    ways = ["Koob", "Rust", "Blood"]
    rows = ["| KiB | " + " | ".join(ways) + " |", "|---|---|---|---|"]
    return "\n".join(rows + [f"| {row} | " + " | ".join(f"{by[w][0]:,.0f}" for w in ways) + " |" for row, by in parts["sizes"].items()])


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
    "edits": edits, "edits-bars": skewers, "edits-koob": lambda: span("Koob watch"), "edits-anew": lambda: span("Koob"), "edits-unchanged": unchanged, "sizes": sizes, "edits-rust": lambda: span("Rust, 12 packages"), "sources": sources,
    "one-core-all": lambda: cells(ONE, ["Koob", "Rust", "Rust, checked", "Blood"]), "all-cores-all": lambda: cells(ALL, ["Koob", "Rust", "Rust, checked", "Blood"]),
    "builds": lambda: cells(BUILD, ["Koob", "Rust", "Rust, 12 packages", "Blood"]),
    "one-core-line": lambda: conditions(ONE), "all-cores-line": lambda: conditions(ALL), "edits-line": lambda: conditions(EDIT),
    "one-core-command": lambda: conditions(ONE, True), "all-cores-command": lambda: conditions(ALL, True), "edits-command": lambda: conditions(EDIT, True), "builds-command": lambda: conditions(BUILD, True),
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
    old = path.read_text("utf-8")
    assert old.count("<!-- numbers ") == old.count("<!-- /numbers -->") == len(MARK.findall(old)), f"{name}: a mark is missing"
    new = MARK.sub(fill, old)
    if "--check" not in sys.argv:
        path.write_text(new, "utf-8")
    elif new != old:
        wrong.append(f"{name}: a number differs from {RESULTS}. Run bench/claims.py.")
    if name in ("README.md", "docs/index.html"):
        rest = MARK.sub(" ", new)
        # Only the website has tags. In the README a < is part of a program, and those have no measured numbers.
        rest = re.sub(r"```.*?```", " ", rest, flags=re.S) if name.endswith(".md") else html.unescape(re.sub(r"<(style|script|svg)\b.*?</\1>|<[^>]*>", " ", rest, flags=re.S))
        for n in BY_HAND:
            rest = rest.replace(n, " ")
        wrong += [f"{name}: {m[0]!r} has no source, in: {rest[max(m.start() - 50, 0):m.end() + 20]!r}" for m in MEASURED.finditer(rest)]
if missing := set(BLOCKS) - used:
    wrong.append(f"nothing uses {sorted(missing)}")
print("\n".join(wrong) or f"{len(used)} numbers and tables are as in {RESULTS}, and every other one has a source")
sys.exit(bool(wrong))
