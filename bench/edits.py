"""Twenty successive saves to the same small turn simulation, in two languages."""
from pathlib import Path

# A hand-computed answer after each save. Static errors are repaired in the next save.
EDITS = [
    ("start", 10),
    ("power", 11),
    ("double hit", 22),
    ("state field", 25),
    ("message", 29),
    ("unit kind", 34),
    ("rename across files", 34),
    ("reject old round", 30),
    ("seat check", 25),
    ("cap reward", 18),
    ("tap boundary", 20),
    ("drag threshold", 23),
    ("repeat bonus", 29),
    ("reset cooldown", 28),
    ("restore score", 37),
    ("include last tick", 41),
    ("wrong type", None),
    ("missing fields", None),
    ("missing argument", None),
    ("bad index", None),
    ("wrong expectation", 42),
]


def files(n, rust):
    """Only changed files will be saved. The rename touches the definition and both callers."""
    name = "strike" if n >= 6 else "hit"
    power = 11 if n else 10
    amount = "true" if n == 16 else "base * 2" if n >= 2 else "base"
    fields = ", shield: int" if n >= 3 else ""
    if n == 17:
        fields += ", mana: int, frozen: boolean"
    values = ", shield: 3" if n >= 3 else ""
    shield = " + s.shield" if n >= 3 else ""
    message = ", Reward" if n >= 4 else ""
    reward = "Reward" if message else "Idle"
    unit = ", Scout" if n >= 5 else ""
    kind = "Scout" if unit else "Guard"
    arg = "" if n == 18 else "s.power"
    extra = [
        (9, "score > 18", -7), (10, "x <= 30", 2), (11, "drag >= 8", 3),
        (12, "streak == 3", 6), (13, "cooldown == 0", -1),
        (14, "saved > 0", 9), (15, "tick <= 60", 4),
    ]
    # The two old awards are included by default. Edits 7 and 8 guard them.
    event = "4" if n < 7 else ("if round == 2 { 4 } else { 0 }" if rust else "round == 2 ? 4 : 0")
    points = "5" if n < 8 else ("if seat == 1 { 5 } else { 0 }" if rust else "seat == 1 ? 5 : 0")
    args = "round: int, seat: int, x: int, drag: int, streak: int, cooldown: int, saved: int, tick: int"
    inputs = "1, 0, 30, 8, 3, 0, 9, 60"
    # Keep a single named test. A success requires both an individual rule and the full score.
    expected = EDITS[n][1] or 41
    updates = ""
    for at, condition, delta in extra:
        if n >= at:
            change = {9: "score = 18", 14: "score += saved"}.get(at, f"score += {delta}")
            updates += f"    if {condition} {{ {change}; }}\n" if rust else f"    if ({condition}) {change}\n"
    if rust:
        rules = f"""pub struct State {{ pub power: int{fields.replace(', ', ', pub ')} }}
pub enum Event {{ Idle{message} }}
pub enum Unit {{ Guard{unit} }}
pub fn {name}(base: int) -> int {{ {amount} }}
"""
        play = f"""use crate::rules::*;
pub fn score({args}) -> int {{
    let s = State {{ power: {power}{values} }};
    let mut score = {name}({arg}){shield};
    score += match Event::{reward} {{ Event::Idle => 0, {f'Event::Reward => {event},' if message else ''} }};
    score += match Unit::{kind} {{ Unit::Guard => 0, {f'Unit::Scout => {points},' if unit else ''} }};
"""
        play += updates
        if n == 19:
            play += "    score += [1, 2][streak as usize];\n"
        play += "    score\n}\n"
        test = f"""#[test]
fn turn() {{
    assert_eq!(crate::rules::{name}(2), {4 if n >= 2 else 2});
    assert_eq!(crate::play::score({inputs}), {expected});
}}
"""
        return {k + ".rs": v.replace(": int", ": i64").replace("-> int", "-> i64").replace("boolean", "bool")
                for k, v in [("rules", rules), ("play", play), ("turn", test)]}
    rules = f"""type State = {{ power: int{fields} }}
enum Event {{ Idle{message} }}
enum Unit {{ Guard{unit} }}
function {name}(base: int): int {{ return {amount} }}
"""
    play = f"""function score({args}): int {{
    const s: State = {{ power: {power}{values} }}
    let score = {name}({arg}){shield}
    score += match (Event.{reward}) {{ Idle => 0; {f'Reward => {event}' if message else ''} }}
    score += match (Unit.{kind}) {{ Guard => 0; {f'Scout => {points}' if unit else ''} }}
"""
    play += updates
    if n == 19:
        play += "    score += [1, 2][streak]\n"
    play += "    return score\n}\n"
    test = f"""test("turn", () => {{
    expect({name}(2)).toBe({4 if n >= 2 else 2})
    expect(score({inputs})).toBe({expected})
}})
"""
    return {"rules.koob": rules, "play.koob": play, "turn.koob": test}


def catalog(i, rust):
    if rust:
        return f"""pub fn adjust_{i}(x: i64) -> crate::Stats {{
    let hp = x + {i % 97};
    let mut stats = crate::Stats {{ hp, armor: x % 7 }};
    if hp > 30 {{
        stats.hp -= stats.armor;
    }} else {{
        stats.hp += 1;
    }}
    stats
}}
"""
    return f"""function adjust_{i}(x: int): Stats {{
    const hp = x + {i % 97}
    let stats = {{ hp: hp, armor: x % 7 }}
    if (hp > 30) {{
        stats.hp -= stats.armor
    }} else {{
        stats.hp += 1
    }}
    return stats
}}
"""


def generate(root: Path, size, rust):
    """Exactly size source lines at baseline, including tests and module declarations."""
    root.mkdir(parents=True, exist_ok=True)
    if rust:
        (root / "Cargo.toml").write_text('[package]\nname="turn"\nversion="0.1.0"\nedition="2021"\n[workspace]\n')
    src = root / "src" if rust else root
    src.mkdir(exist_ok=True)
    base = files(0, rust)
    header = ("#![allow(unused_variables)]\npub mod rules;\npub mod play;\n#[cfg(test)] mod turn;\n"
              "pub struct Stats { pub hp: i64, pub armor: i64 }\n" if rust else
              "type Stats = { hp: int, armor: int }\n")
    count = (size - 40 - size // 1000) // 10
    for start in range(0, count, 100):
        module = f"batch{start // 100}"
        if rust:
            header += f"pub mod {module};\n"
        else:
            header += "\n"
        source = "".join(catalog(i, rust) for i in range(start, min(start + 100, count)))
        (src / (module + (".rs" if rust else ".koob"))).write_text(source)
    rest = size - count * 10 - sum(t.count("\n") for t in base.values()) - header.count("\n")
    assert 0 <= rest < 50
    (src / ("lib.rs" if rust else "stats.koob")).write_text(header + "\n" * rest)
    for path, text in base.items():
        (src / path).write_text(text)
    return src
