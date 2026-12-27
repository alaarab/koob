# Two seats at a card shop

Read one command per line from standard input. Names are single words. Ignore blank
lines. Each command prints a reply. A rejected move leaves the game unchanged.

- `join NAME` takes a free seat. Two distinct names start a round. The first seat opens.
- Each seat has five gold. The shared shop has two of each card.
  A claw costs three and scores five, a shield costs two and scores three,
  a rune costs one and scores one. A pair of runes adds three more points.
- On your turn, `buy NAME CARD` takes a card and spends gold. `pass NAME` ends
  your round. The other seat gets the next turn if still playing. Even at
  zero gold you must pass. After both pass, print both scores and the winner or draw.
- `again NAME` votes for a rematch. Two distinct votes start the next round.
  Restore gold and stock, clear hands and votes, keep the seats and rotate the opener.

The sample transcript includes a draw and a win from a pair bonus. It also checks
lobby errors, turn order, overspending, sold-out cards and duplicate votes.

## Development log

Koob came first. Both implementations started from the rules and a handwritten
30-command transcript. Elapsed seconds below start at each language's first
draft, after the shared design. They include queue waits and overlap with
work on the other implementation. They describe this exercise only.

| Language | First matching transcript | First two tests green | All three tests green | Queue waits, seconds |
|---|---:|---:|---:|---|
| Koob | 86.7 | 87.0 | 218.5 | 56, 50 |
| Rust | 51.8 | 52.1 | 167.2 | 20, 30, 45 |

Both compiled on the first attempt without diagnostics. Both initially passed
the transcript and two tests. A follow-up check for ASCII whitespace exposed
one wrong answer. Rust's `split_ascii_whitespace` left a vertical tab inside
`join\x0bA`, producing `invalid command` where Koob's `words()` gave
`waiting A`. An explicit split predicate and empty-word filter fixed it.
Both now accept space and bytes 9 through 13 as separators.

The most repetitive Koob code updates `t.players[i]` after a purchase.
A local binding would be a copy. A separate function with a `ref` parameter
would also work. Rust can bind the player once with a mutable reference.
Conversely, the Rust snapshot test needs Clone, Debug and PartialEq on three
structs, plus an explicit clone. Koob's snapshot needs only `const before = t`.
No other errors or missing calls surfaced in this game.
