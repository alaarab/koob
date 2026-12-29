"""Summarize raw saves without dropping outliers or adding separate medians."""
from collections import defaultdict
import json
from statistics import median
import sys

from edits import NAMES
from verify import TARGET


def span(rows, key, scale=1, digits=3):
    values = [r[key] / scale for r in rows if r[key] is not None]
    if len(values) != len(rows):
        return '-'
    return '/'.join(f'{f(values):.{digits}f}' for f in (median, min, max))


def report(path):
    groups = defaultdict(list)
    rows = [json.loads(line) for line in path.read_text().splitlines()]
    print(path.stem, len(rows), 'saves, one-minute load median/min/max', span(rows, 'load', digits=1))
    print('phase mode opt age edits n seen_s tests_s both_s instructions_M restore_or_replay_ms')
    for row in rows:
        group = tuple(row[k] for k in ('phase', 'mode', 'opt', 'minute'))
        if row['edit'] != 'repair':
            groups[group + ('all',)].append(row)
        if row['phase'] == 'loop':
            if row['edit'] in NAMES[1:6]:
                groups[group + ('numbers',)].append(row)
            groups[group + (row['edit'],)].append(row)
        if row['phase'] == 'age' and row['edit'] == 'ability':
            groups[group + ('ability',)].append(row)
    for label, group in sorted(groups.items()):
        print(*label, len(group), *(span(group, key) for key in ('seen', 'tests', 'both')),
              span(group, 'instructions', 1e6, 1), span(group, 'reload_ms', digits=2))


if __name__ == '__main__':
    for game in sys.argv[1:] or ['small', 'lanes']:
        report(TARGET / (game + '.jsonl'))
