# From saving a turn rule to seeing its result

A turn starts at ten points. In [twenty consecutive edits](../../bench/edits.py) we
change the hit strength, grow the state, add an event and a unit, rename a
function in three files, then exercise round, seat, input and scoring boundaries.
Finally we introduce five mistakes. The question is how soon someone at a
terminal can tell what happened.

## What counts as an answer

One test checks the individual hit and the total against hand-calculated values.
The first fifteen edits must each execute it and pass. In order, the last five
must report a bad return type, missing state fields, a missing argument, an
out-of-bounds access at index 3 and a score of 41 instead of 42. Each of these
saves also repairs the previous fault. The runner checks the exit status where
available, file, diagnostic or test totals, and both scores on failure. A cached
pass or a successful build alone cannot satisfy an execution check.

There is a separate static question. Can the compiler catch the mistake?
`cargo check --tests` catches the first three. On the other seventeen edits
it gives no behavioral verdict. In particular it succeeds for **both** the crash
and the failed expectation.

## Reproduce

Build the command with `cargo build --release --locked`. Run one sequence per
invocation, with Python 3 on Linux, Clang and LLD on the path. For example

```sh
python3 -B bench/answer.py target/release/koob 20000 watch
python3 -B bench/answer.py target/release/koob 20000 release --count
```

- Choose 1000, 20000 or 200000 source lines at the initial save, including the
  test and module declarations. The edits add a handful of lines. Both projects
  have the same number of ten-line functions updating a two-field record, up
  to 100 per file. These model unrelated code that must still type-check.
  The test reaches only the small turn simulation. This favors compilers
  that can leave unrelated functions out of code generation.
- `watch` keeps Koob running. `test` starts a new Koob command.
  `check`, `dev` and `release` use Cargo with incremental compilation, four
  jobs, no debug info or Rust compiler wrapper, offline and with Clang driving
  LLD. The two test profiles run `cargo test --lib`, with `--release` for the
  optimized one. No dependency downloads. Each sequence gets a fresh project,
  a warm-up build and one baseline verdict before the first measured save.
- The clock starts before writing prepared bytes and renaming each changed
  file into place. It stops after the external runner validates the terminal
  output, including process exit for one-shot commands and file detection for
  watch. It excludes generating source strings, waiting for a build slot,
  keystrokes, rendering and human review.
- `--count` runs the same sequence separately on x86-64 Linux. It counts
  retired user instructions with an inherited hardware counter opened before
  startup. Differences include the Python driver, worker threads, compiler,
  linker and test processes. Kernel work and sleeping are excluded. The runner
  rejects multiplexed counters. Counts measure work across cores, not latency.

This is a small headless code-edit benchmark. A data-only change that an
existing engine can reload without compilation has a different cost. These
runs say nothing about sustained simulation speed, rendering or packaging.

## A state change that took two tries

In edit 17, Rust named both missing fields. Koob reported only `mana`.
Fixing that field alone would require another check to find `frozen`.
The new diagnostic shows the types as well, in declaration order.

```text
play.koob:2: `State` also needs `mana: int`, `frozen: boolean`
```

The checker has already ruled out unknown and duplicate fields, so counting
the fields is enough to recognize a complete literal. It only looks up missing
ones for an error, shows up to six and counts the rest. It substitutes actual
types for generic parameters. A spread can still provide the other fields.

## Measurements

Each cell gives **milliseconds / millions of user instructions**. These are
separate medians across the fifteen passing edits at each size. Each edit
has one timing and one count per command. See [all twenty edits](edit-to-answer.csv)
for the paired samples, including all five faults. On a shared Linux machine
with a Ryzen 9 9950X, Rust 1.100.0 and LLD 23.1.5. Low priority, serialized
timing runs. Other work continued. Small differences can easily reverse.
The base compiler is `bad95a8`.

| Source lines | Cargo check | Rust dev | Rust release | Koob test before | Koob watch before |
|---:|---:|---:|---:|---:|---:|
| 1,000 | 72.62 / 153.3 | 97.44 / 382.8 | 118.78 / 339.3 | 2.83 / 18.1 | 2.82 / 6.2 |
| 20,000 | 112.48 / 737.8 | 203.37 / 982.1 | 223.37 / 940.8 | 28.14 / 243.1 | 17.07 / 89.1 |
| 200,000 | 1,681.47 / 6,303.1 | 1,062.11 / 6,686.4 | 1,117.15 / 6,642.6 | 355.97 / 4,882.5 | 203.01 / 3,381.4 |

## One scan for inferred dependencies

At 200,000 lines, collecting dependencies took 96–124 ms in two fresh test
runs before the changes. The checker already knows which function or test
uses each inferred type or specialized call. The old collector searched every
use for each definition. The new one appends each use directly, preserving
order and repetitions so the same dependencies go into each cache key.

A smaller reproduction uses `type Point = { x: int }`, a single test checking
`f0() == 1` and 12,000 functions of this form, numbered from zero.

```js
function f0(): int { const p = { x: 1 }; return p.x }
```

With `koob test --no-cache` the whole command went from 1,496 to 484 million
instructions. Adding `: Point` after `p` to avoid inference gave 509 million
both times. With inferred types, the hash phase fell from 38.7 to 4.4 ms.
That comparison includes the field-check change above. At 200,000 lines in
the turn example, median watch work fell from 3,381 to 582 million instructions
and elapsed time from 203 to 118 ms at this step.
