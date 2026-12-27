# Daily putting

Give one round per line on standard input. Use an unsigned day number
(0 to 99,999,999, for instance YYYYMMDD), then strokes like `R9 U3`.
A stroke has a direction U, D, L or R followed by a power from 1 to 9.
A day alone previews the course. Start each round on a new line.
Within a line, separate words with a space, tab, vertical tab, form feed
or carriage return. Ignore blank lines. Reject a malformed round with
`invalid`. Validate every stroke, even after a win.

The board runs from (0,0) at the top left to (12,8). The tee is (0,4).
On day d, put the cup at (9 + d % 4, 1 + d % 7). Water covers four
vertical squares starting at (4 + floor(d/4) % 4, floor(d/7) % 6).
One stroke costs a point. Roll one square per power, bouncing at edges.
On touching water, take another point and return to the start of the stroke.
On touching the cup, stop the round immediately. Lowest winning score wins.

Print the day, score and `won` or `playing`, then the board. B marks
the ball, O the cup, `*` a sunk ball and `~` water. Try `0 R9 U3`.

## Writing log

Shared reading of the guide and examples began at 22:41:14 UTC. The brief
and expected boards came before either implementation. The times below
include waiting in the build queue.
Both checks used the same five rounds, including an invalid final stroke.

| First draft | Start UTC | First matching output | All checks green | Lines with tests |
| --- | --- | --- | --- | --- |
| Koob | 22:43:28.471 | 75.63 s | 75.96 s | 91 |
| Rust | 22:44:12.701 | 41.55 s | 41.72 s | 151 |

Both compiled on the first attempt. The four initial tests passed and the boards
matched. The Rust draft began while Koob waited for a build slot. The
first version of each file was saved about 27 and 28 seconds after starting,
respectively. The Rust draft could reuse the reasoning from Koob.

A fifth test used a vertical tab between `R9` and `U3`. Koob accepted
the winning round. Rust returned `None` at 22:46:44 because its
`split_ascii_whitespace` omits vertical tabs. A predicate shared by
trimming and splitting fixed it. All five passed at 22:46:48 in Koob
and 22:47:47 in Rust. The extra test and fix brought the files to
96 lines of Koob and 160 of Rust.

- In Koob a day took a validity check, a leading digit check to exclude signs
  and a second parse. A single fallible integer conversion would help.
  The power and direction require separate checks. `words.slice(1)` makes
  a list just to skip the day. Returning a new row for each y and joining
  them was convenient, though each square also grows a string.
- In Rust a byte slice pattern handles both length and power. In exchange
  the point needs `Copy` and `PartialEq`, and reading a board row in the
  test needs `lines().nth(4).unwrap()`. Both standard libraries covered
  the game rules and drawing. No extra packages.

See the [comparison](../../../docs/research/write-in-koob.md) for counts
and how they were collected.
