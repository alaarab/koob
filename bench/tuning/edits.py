"""One atomic save per change, including the new field and the repair."""
from pathlib import Path

ROOT = Path(__file__).resolve().parent
NAMES = ['start', 'damage', 'speed', 'cost', 'range', 'wave', 'condition',
         'target', 'order', 'ability', 'wrong', 'repair']
VALUES = [2, 1, 3, 1, 4]
KEYS = ['damage', 'speed', 'cost', 'reach', 'wave']


def replace(text, old, new):
    assert text.count(old) == 1, old
    return text.replace(old, new)


def number(key, n, rust):
    if rust:
        return f'fn {key}() -> i32 {{ {n} }}'
    return f'function {key}(): int {{ return {n} }}'


def ability(text, rust):
    if rust:
        changes = [
            ('\n}\n\npub fn start()', '\n    charge: i32,\n}\n\npub fn start()'),
            ('self.tick += 1;', 'self.tick += 1;\n        self.charge = (self.charge + 1) % 24;'),
            ('        h\n    }\n\n    pub fn paint', '        mix(h, self.charge)\n    }\n\n    pub fn paint'),
            ('bonus(_g: &Game) -> i32 { 0 }', 'bonus(g: &Game) -> i32 { (g.charge == 0) as i32 }'),
        ]
    else:
        changes = [
            ('tick: int,', 'tick: int, charge: int,'),
            ('tick: 0,', 'tick: 0, charge: 0,'),
            ('g.tick++', 'g.tick++\n  g.charge = (g.charge + 1) % 24'),
            ('return h\n}', 'return mix(h, g.charge)\n}'),
            ('bonus(g: Game): int { return 0 }', 'bonus(g: Game): int { return g.charge == 0 ? 1 : 0 }'),
        ]
    if rust and 'built: usize' in text:
        changes.append(('alive: 0,', 'alive: 0, charge: 0,'))
    for old, new in changes:
        text = replace(text, old, new)
    return text


def variants(game, rust, data=False):
    folder = ROOT / game
    text = (folder / ('game.rs' if rust else 'game.koob')).read_text()
    if rust:
        text += (ROOT / 'checks.rs').read_text()
    if data:
        for i, (key, n) in enumerate(zip(KEYS, VALUES)):
            text = replace(text, number(key, n, True), number(key, f'setting({i})', True))
        text += (ROOT / 'settings.rs').read_text()
    values = VALUES.copy()
    for i, name in enumerate(NAMES[:6] if data else NAMES):
        if i in (1, 2, 3, 4, 5, 10, 11):
            j = i - 1 if i <= 5 else 0
            n = 0 if i == 10 else 3 if i == 11 else values[j] + 1
            if not data:
                text = replace(text, number(KEYS[j], values[j], rust), number(KEYS[j], n, rust))
            values[j] = n
        elif i == 6:
            text = replace(text, 'gold >= cost()', 'gold > cost()')
        elif i == 7:
            text = replace(text, 'x > best', 'x < best')
        elif i == 8:
            text = replace(text, '(hp - damage()).max(0) + 1', '(hp + 1 - damage()).max(0)') if rust else replace(
                text, 'Math.max(0, hp - damage()) + 1', 'Math.max(0, hp + 1 - damage())')
        elif i == 9:
            text = ability(text, rust)
        hit = max(0, 1 - values[0]) if i >= 8 else 1
        rules = (i < 6) + 2 * (i >= 7) + 4 * hit
        pixel = (0x200000 + sum(x * y for x, y in zip(values, [1, 8, 32, 256, 1024]))
                 + rules * 8192 + (i >= 9) * 524288)
        yield name, text, ' '.join(map(str, values)), pixel
