# Which matches change when a rule changes?

A faster boost costs more energy. Does it win more races? Run these from the repository root.

```sh
koob test examples/balance
koob run examples/balance race
koob run examples/balance race 28 2
koob run examples/balance volley
koob run examples/balance volley full
```

In [the race](race.koob), the new boost wins 20 races the old one lost, but loses 44 it won.
The win rate falls by 2.4 percentage points. **64 of 1,000 winners change.** Seed 28 against
opponent 2 goes from 9 steps ahead to 13 behind. The third command replays that pair.
Each entry is the boost distance and the lead after one turn, separated by a slash.
The rival wins ties.

In [the volley](volley.koob), one hit goes from 4 damage to 5. The fight, tooltip and
analysis all call `damage`. Only their knowledge about exposure differs.

| Caller | Exposure | Old | New |
| --- | --- | ---: | ---: |
| Fight | `Dodged(n)` from this turn | 4 per hit | 5 per hit |
| Tooltip | `AllHits` | up to 24 | up to 30 |
| Analysis | `AssumeHits(3)` | 12 | 15 |

Change the number of shots in `volley` to change the cap everywhere. The analysis names
its own assumption. The replay shows damage and the health lead, including overkill.
Both examples use the same turn function for scoring and recording.

## Ask a question in Koob

[The library](balance.koob) uses ordinary imports and functions. [The driver](main.koob)
passes a list of seeds, four opponent IDs, a batch size in whole seeds and one scoring
function.

```js
const grid = paired(seeds, [0, 1, 2, 3])
const result = measure("wins", grid, 25, volley)
console.log(summary(result))
```

Import `paired`, `measure` and `summary` from `./balance`, and `play as volley` from
`./volley`. To use your own rules, supply a function with this signature.

```js
function play(seed: int, opponent: int, revised: boolean): int
```

A positive margin wins. Each seed plays every opponent with `revised` false and then true.
Supply nonempty lists and a positive batch size. Repeated entries give a case more weight.
Keep the opponent policy, starting data and random draw order fixed. Capture a read-only
table in a lambda if needed. Reset the generator inside each call. The library cannot
enforce determinism for callbacks that read a clock, draw fresh randomness or change
captured state.

Koob can split the independent scoring loop across CPU cores. Count results in input
order so scheduling cannot break ties. Of the flips seen so far, keep up to three
with the largest absolute change in margin, breaking ties by seed list order and then
opponent list order. Each recording identifies a seed, opponent and both margins.
The default command reruns these pairs to print the two turn logs. Keep the code and
data revision with a report to reproduce it. The keys alone cannot preserve old rules.

## What can we conclude?

The first line counts wins on the pairs actually played. `change` is the difference
between those two win rates, in percentage points (pp). [The bounds](stats.koob)
answer two questions.

- **Could the remaining matches reverse the result?** With a net gain of `d` wins,
  `r` pairs left and `N` planned, the final change is between `(d-r)/N` and
  `(d+r)/N`. Stop at the first checkpoint where even a tie is impossible.
  In the volley, 203 extra wins after 900 pairs guarantee a gain of 10.3 to 30.3 pp.
  Use `full` for one batch and all 1,000 pairs. It finds 228 extra wins, exactly
  22.8 pp on this grid, and prints the three replay keys without the turn logs.
- **Would it hold on fresh seeds?** The 95% interval applies if seeds were sampled
  independently from one distribution with the opponents, rules and checkpoints fixed
  beforehand. Average the paired differences across opponents for each seed. That
  gives one observation in [−1, 1] per seed. With `n` completed seeds and `L` planned
  checks, the Hoeffding radius is `sqrt(2 log(40 L) / n)`. A union bound covers both
  tails at all checks, including an early stop. The examples use consecutive seeds.
  Treat this interval as illustrative here. The grid bounds still hold for any order.

[Tests](questions.koob) exhaust all 256 old/new winner patterns on four pairs. A separate
[coverage check](stats.koob) enumerates eight fair independent flips with a true change
of zero. Exactly 254 of 256 intervals contain zero.

## Time the same work in Rust and Koob

```sh
cargo build --release -j 4
target/release/koob build examples/balance -o target/balance
rustc -O -Ccodegen-units=1 bench/balance.rs -o target/reference
MAX_CORES=32 python3 bench/balance.py target/release/koob target/balance target/reference 12
```

Set `MAX_CORES` to the number available, up to 64. The [benchmark](../../bench/balance.py)
first compares [all margins and replay endings](../../bench/balance.koob) with
[Rust](../../bench/balance.rs) for seeds 1 through 500, including 250 seeds outside
the example grid. Then each timed process plays 250 seeds × 4 opponents × 2 rules.
It must produce the same complete report, including the ordered replay keys.
No early stopping. The timer includes startup, worker creation and reading the report.
Live Koob also checks and compiles the program on each invocation.

Median wall milliseconds over 12 runs in rotating order, Linux x86-64 under load,
release Koob, Clang 23.1.5 and Rust 1.100.0.

| 1,000 pairs | CPU limit | Koob run | Koob built | Rust optimized |
| --- | ---: | ---: | ---: | ---: |
| Volley | 1 | 8.780 | 0.651 | 0.747 |
| Volley | 32 | 9.227 | 1.299 | 1.133 |
| Race | 1 | 8.019 | 0.980 | 1.054 |
| Race | 32 | 9.127 | 1.381 | 1.091 |

The slowest of these 144 runs took 14.869 ms. A separate trace showed 31 workers
created alongside the main thread in each built example. One core was faster for
these short jobs. Process startup and scheduling matter at this scale.

**From source to the first checked report**, live Koob took 18.9 ms for volley and
22.0 ms for race. Building and running took 543 / 419 ms for Koob, 141 / 108 ms for
plain `rustc` and 498 / 444 ms for `rustc -O`, respectively. These are separate
medians from four rotating runs restricted to four CPUs with `MAX_CORES=1`. Start
the clock before each compile command above (or `koob run`), run the resulting
program with `volley full` or `race full` (just `volley` or `race` for Rust), then
check its output against the reference. Both compilers were already installed.
These small examples measure the wait for an answer. Larger simulations can spend
most of their time inside the rules.
