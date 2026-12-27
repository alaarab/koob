# From saving a turn rule to seeing its result

**On a 200,000-line project, the median wait for a passing edit fell from
203 to 49 ms in Koob watch and from 356 to 155 ms in Koob test.** The
corresponding incremental Rust dev and release tests took 1,062 and 1,117 ms.
These are synthetic projects with one affected test. A short feedback
loop does not establish a runtime advantage.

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
Koob before is `bad95a8` and after is `10c59f9`. Rust appears once under
`base` in the CSV. The check run at 200,000 lines used fewer instructions
than the tests yet took longer. The commands ran in separate batches and
the machine was busy. These samples can't isolate the scheduling cost.

Subsecond was unmeasured. Neither `dx` nor cached Subsecond sources were
available locally. The Rust comparisons start Cargo on each save.

| Source lines | Cargo check | Rust dev | Rust release | Koob test before | Koob watch before | Koob test after | Koob watch after |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 1,000 | 72.62 / 153.3 | 97.44 / 382.8 | 118.78 / 339.3 | 2.83 / 18.1 | 2.82 / 6.2 | 2.43 / 16.1 | 1.73 / 4.2 |
| 20,000 | 112.48 / 737.8 | 203.37 / 982.1 | 223.37 / 940.8 | 28.14 / 243.1 | 17.07 / 89.1 | 16.11 / 190.9 | 3.92 / 36.7 |
| 200,000 | 1,681.47 / 6,303.1 | 1,062.11 / 6,686.4 | 1,117.15 / 6,642.6 | 355.97 / 4,882.5 | 203.01 / 3,381.4 | 154.64 / 1,849.4 | 48.56 / 348.2 |

### Each edit in milliseconds

Each cell lists **Koob watch / Koob test / Rust dev test / Rust release test**
in that order. The two Koob commands use the changed compiler. For check-only
results, instruction counts and the earlier Koob compiler, see the [CSV](edit-to-answer.csv).

| Edit | 1,000 lines | 20,000 lines | 200,000 lines |
|---|---:|---:|---:|
| 1. power | 1.8 / 2.7 / 89.6 / 132.4 | 3.7 / 15.8 / 172.9 / 215.9 | 47.3 / 156.0 / 1062.1 / 980.6 |
| 2. double hit | 1.7 / 2.8 / 83.2 / 169.0 | 3.8 / 19.0 / 172.6 / 314.3 | 48.6 / 151.8 / 949.2 / 1084.3 |
| 3. state field | 1.7 / 2.9 / 90.8 / 143.1 | 4.0 / 15.6 / 186.8 / 328.2 | 47.2 / 160.2 / 1083.7 / 1117.2 |
| 4. message | 1.8 / 2.6 / 79.2 / 114.3 | 3.7 / 16.9 / 179.7 / 287.2 | 46.8 / 154.4 / 2526.8 / 1133.2 |
| 5. unit kind | 1.7 / 2.4 / 82.7 / 138.8 | 3.9 / 16.7 / 218.3 / 244.3 | 46.9 / 146.8 / 1577.4 / 1543.3 |
| 6. rename across files | 1.7 / 2.3 / 97.6 / 115.2 | 3.9 / 18.5 / 219.6 / 281.3 | 45.5 / 146.9 / 1172.2 / 1342.4 |
| 7. reject old round | 1.8 / 2.4 / 97.4 / 118.8 | 4.3 / 17.1 / 211.2 / 227.4 | 47.7 / 155.2 / 932.9 / 1210.4 |
| 8. seat check | 1.7 / 2.6 / 88.8 / 129.9 | 3.9 / 16.0 / 206.9 / 234.4 | 67.7 / 167.0 / 1808.7 / 1089.7 |
| 9. cap reward | 1.6 / 2.8 / 115.3 / 142.4 | 3.7 / 16.1 / 206.0 / 223.4 | 71.2 / 162.2 / 906.0 / 2107.8 |
| 10. tap boundary | 1.6 / 2.8 / 96.6 / 108.8 | 3.6 / 15.9 / 184.1 / 196.9 | 70.3 / 152.7 / 952.6 / 2903.3 |
| 11. drag threshold | 1.7 / 2.4 / 144.8 / 106.8 | 3.8 / 15.2 / 237.6 / 176.0 | 48.6 / 154.6 / 984.4 / 1029.7 |
| 12. repeat bonus | 1.9 / 2.4 / 165.4 / 116.7 | 4.6 / 17.4 / 203.4 / 174.7 | 64.6 / 152.5 / 1041.7 / 996.1 |
| 13. reset cooldown | 1.9 / 2.3 / 185.5 / 136.8 | 4.2 / 14.4 / 190.9 / 167.3 | 47.2 / 162.1 / 1548.5 / 1120.7 |
| 14. restore score | 1.9 / 2.3 / 183.8 / 108.8 | 5.0 / 16.8 / 199.2 / 173.1 | 72.1 / 155.8 / 2085.8 / 961.5 |
| 15. include last tick | 1.8 / 2.2 / 201.4 / 98.9 | 5.1 / 14.8 / 241.4 / 159.7 | 71.3 / 153.9 / 969.7 / 938.3 |
| 16. wrong type | 1.4 / 2.0 / 69.8 / 58.1 | 3.0 / 15.4 / 197.8 / 103.3 | 61.6 / 152.0 / 789.6 / 735.0 |
| 17. missing fields | 1.3 / 1.9 / 73.5 / 53.7 | 2.9 / 16.3 / 184.0 / 105.4 | 40.5 / 145.8 / 855.4 / 669.4 |
| 18. missing argument | 1.5 / 1.8 / 77.7 / 47.0 | 2.8 / 15.5 / 166.8 / 103.0 | 56.7 / 139.0 / 776.1 / 847.8 |
| 19. bad index | 2.0 / 2.3 / 154.4 / 106.2 | 4.0 / 17.2 / 245.2 / 159.3 | 71.3 / 158.8 / 995.3 / 2672.8 |
| 20. wrong expectation | 1.7 / 2.2 / 130.9 / 126.1 | 4.4 / 16.8 / 238.2 / 156.5 | 66.2 / 154.6 / 2970.6 / 2462.4 |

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

## One type check for ordinary tests

Even after collecting dependencies in one pass, the command checked the
whole program again just to discover whether there were any rules for bots.
A one-test regression counted two checks. The runner now looks for saved
replays and rules in the parsed files after the initial successful check.
With neither, one check suffices for a fresh or cached test. A saved replay
still runs after the last rule is removed. This took median watch work on
the 200,000-line project from 582 to 348 million instructions.

At that size the one-shot command still reads and parses the entire source
tree. Watch keeps the syntax trees, but type checking and dependency
collection still cover the whole program on every edit. Splitting a Rust
project into crates could change how much of it Cargo needs to revisit.

## Does the faster edit buy faster turns?

No general conclusion follows from the edit times. As a separate control,
[turns.py](../../bench/turns.py) uses exactly the rule from edit 15. It varies
eight inputs over 20 million turns, feeding the running total back into the
next turn. Python independently calculates the answer using the fact that
the initial hit always reaches the cap. Live Koob, built Koob and both
release Rust programs returned **1,095,095,430** every time.

```sh
python3 -B bench/turns.py target/release/koob --count
python3 -B bench/turns.py target/release/koob
```

One warm-up, then five runs in alternating order with a separate zero-turn
process each time. The numbers subtract the median zero-turn measurement
from the median full one, to reduce the contribution of process startup,
input and JIT compilation. The three time columns are independent batches.
All four programs used the same four-CPU affinity mask and a single sequential
accumulation. Both native builds targeted x86-64-v2. The second Rust build
also checks integer overflow, as Koob does.

| Program | Millions of instructions | Per turn | ms, batch 1 | ms, batch 2 | ms, batch 3 |
|---|---:|---:|---:|---:|---:|
| Rust release | 1,060 | 53.0 | 92.09 | 88.65 | 84.96 |
| Rust release with overflow checks | 1,040 | 52.0 | 94.44 | 88.08 | 86.83 |
| Koob built | 1,040 | 52.0 | 105.91 | 89.93 | 93.07 |
| Koob live | 1,428 | 71.4 | 99.94 | 70.23 | 62.27 |

**Live used 35% more instructions than Rust release.** Its time ranged from
9% slower to 27% faster. Built used 2% fewer instructions but took 1–15%
longer in these batches. Instruction counts alone cannot explain that
elapsed-time gap. Instructions can have different costs, and low-priority
processes on a busy machine can spend time off the CPU. No claim of a
consistent wall-time win.

One source of extra work is generating the inputs. The live compiler has a
[special case for power-of-two remainders](../../src/jit.rs) and otherwise
asks Cranelift for signed remainder. Add `--powers` to both commands to
change just the periods 3, 5, 70 and 61 to 4, 8, 128 and 64. All four then
gave **1,040,000,267**. Work fell to 950 million instructions live, 740
million built and 720 million in Rust release. The live gap narrowed from
368 to 230 million instructions, so the arithmetic matters. The branch
frequencies also change. This does not isolate a single instruction or
explain the remaining difference. Enabling overflow checks alone in Rust
did not reproduce the live gap.

## Verification

The three new diagnostic examples cover multiple fields, concrete generic
types and the display limit. The cache test changes field order and a generic
body, checking direct and indirect users against a fresh run while an unrelated
test stays cached. The check counter covers fresh and cached tests. The 17
library tests passed, along with the diagnostic corpus, randomized cache and
watch edits, imports, failure messages, call traces, editor, language,
generics, function arguments, bots, watched replays, replay impact and
late-order checks. This was a targeted headless run on Linux. The full
cross-platform suite was not run.
