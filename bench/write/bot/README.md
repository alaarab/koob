# Plan tower upgrades

Run `koob run bench/write/bot < bench/write/bot/input.txt` from the repository root.
Each nonblank line is a single [two-tower schedule](../fight/). Print `invalid`
for any other input. Otherwise choose upgrades before each wave to maximize
remaining gate health. If every plan loses, last as many waves as possible.
Break ties alphabetically, L before R. Print the chosen moves through victory
or defeat, then a space and the result in the same format as the game. To
replay, give the game the schedule and just the first word of this output.

Search both upgrades at each wave, keeping the state after each shared prefix.
Stop a branch on defeat or after the last wave.

## Development log

Rust went first. Both languages matched the fixtures and passed all four
tests on the first attempt, including the shared targeting test. No compiler
errors or incorrect runs. Times include the build queue, from starting each
implementation to the same milestones as in the [game log](../fight/).
Line counts cover the planner and its tests. The game log counts the imported
rules once.

| Order | First correct (s) | Green (s) | Queue within elapsed (s) | Lines |
|---|---:|---:|---:|---:|
| Rust | 49.5 | 49.6 | 35 | 62 |
| Koob | 33.3 | 33.6 | 20 | 48 |

### Koob

1. Comparing scores took a hand-written tie check. Rust can compare the
   pair `(health, wave)` directly.
2. No mutable string builder. A list with `push` and `pop` lets the search
   reuse a path and `join` only for a new record.
3. The empty plan marks “no result yet”. Declaring and matching a custom
   option type here would add more code. A built-in option would help.

### Rust

1. Byte indexing the schedule makes the move a `u8`. Pushing it onto
   the plan requires a cast to `char`. Koob uses strings throughout.
2. Saving a record needs an explicit clone because the path is reused.
   Rust had all the library calls needed.

## Check every schedule

Run `python3 bench/write/bot/verify.py target/release/koob` with the compiler
built. The script calculates each enemy's position from its arrival time
and speed. It plays each complete plan from scratch and ranks all results.
It checks Koob live, Koob built and release Rust on all 510 schedules, all
174,250 schedule and plan combinations including partial plans, and a few
whitespace and Unicode cases.
