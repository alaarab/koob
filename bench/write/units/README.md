# Unit table checker

Read one UTF-8, tab-separated table from standard input. Its first line
must be `id<TAB>hp<TAB>cost<TAB>upgrade`. Skip empty lines. No quoting.
Check every row in order, reporting the first problem per row with
its 1-based line number. Check the following rules in order.

1. Exactly four fields.
2. ID has one or more ASCII letters, digits or underscores.
3. ID has not already appeared in a locally valid row.
4. HP is an unsigned decimal integer from 1 through 1,000,000.
5. Cost is an unsigned decimal integer from 1 through 1,000,000.
6. Upgrade is a dash for no upgrade, or a valid ID.

After these checks, resolve upgrades among locally valid rows.
Allow forward references. Report each unresolved target or target
that does not cost more in source order. Strict increases prevent cycles.
Print local problems first, then reference problems, one per line. For a
clean table print the number of units, sum of HP and sum of costs.
A missing or incorrect header yields just `1: header`.

## Writing log

The brief, broken input and seven expected diagnostics came before either
draft. Prior reading and the board game supplied familiarity with the
language. Times include waiting for a build slot. Rust came first here.
The first versions were on disk about 25 seconds after starting each.

| First draft | Start UTC | First matching output | All checks green | Lines with tests |
| --- | --- | --- | --- | --- |
| Rust | 22:46:23.860 | 63.70 s | 63.86 s | 109 |
| Koob | 22:47:33.241 | 68.75 s | 69.12 s | 94 |

No compiler diagnostics, failing checks or rewrites on either side.
Both passed four tests and printed all seven diagnostics in the expected
order. The tests include a clean table with a forward reference and CRLF,
an overflowing number, a bad ID, a missing target and a self upgrade.

- In Rust, `let &[id, hp, cost, upgrade] = fields.as_slice() else`
  names and checks the fields in one step. Getting there required
  collecting the split iterator and spelling out the reference pattern.
  A plain tuple sufficed to keep each pending upgrade. The blank line
  still counted toward row numbers with `enumerate()`.
- In Koob, four separate field indexes must stay in step with the header
  after checking the width. Pending upgrades need a named record.
  Number validation takes two conversions on every valid field, first
  `isInt` and then `parseInt`. A conversion with a fallback of zero
  would work here because zero is invalid. Both versions explicitly
  exclude leading plus signs. Neither needed a separate TSV library.

See the [comparison](../../../docs/research/write-in-koob.md) for counts
and how they were collected.
