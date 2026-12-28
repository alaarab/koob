# Independent ticks

A list of seeds is a useful unit of work. The program can finish a match for
each seed, keep the scores in order and start another round from those scores.
There is no pool, lock or thread count in the program. The full examples
are in [Koob](../../bench/ticks/main.koob) and [Rust](../../bench/ticks/ticks.rs).

```ts
function tournament(seeds: int[]): int[] {
  let results: int[] = []
  for (const seed of seeds) results.push((seed * 31 + fight(seed)) & 0x7fffffff)
  return results
}
```

## Which loops benefited

Batching whole matches gave the strongest scaling. At 32 threads both
Koob modes finished 32,768 fights in a median 563 microseconds, against
531 for Rayon. For the memory-intensive number loop, eight threads were
fastest. The built unit update used as few instructions as Rayon but ran
fastest on one thread in this series.

No annotation is required. For comparison runs, `MAX_CORES=1` keeps work
on one thread and still allows vector instructions. The default uses the
online CPU count up to the runtime's existing limit of 64 threads. For
example, to check the same ordered result with two limits, run

```sh
MAX_CORES=1 koob run bench/ticks/main.koob matches 32768 32
MAX_CORES=8 koob run bench/ticks/main.koob matches 32768 32
```

The first value is the result hash. The second is the elapsed time in
milliseconds and can vary.

## What changed

* A list traversal advances its hidden index at the end of the body and on
  `continue`. The compiler already understood this form for indexed loops.
  It can reserve the output once, then assign a distinct slot to each match.
  A nonempty prefix stays in front. A conditional push still runs in order.
* When both arms write a unit, the optimizer can detach a list from a saved
  copy once, on entry to a nonempty loop. The two branches may change
  different fields. The loop still has to pass the independence check.
* A snapshot can share storage until the first write. For example,
  `a[i] = old[i - 1] + old[i]` can read a saved frame if the two list
  addresses differ after detaching. The compiler checks up to eight such
  pairs once. A read of the previous item in the same changing list keeps
  the original order.
* A unit can move and change a counter in the same loop. The compiler proves
  at most one increment per counter per round, then checks that even the
  largest possible result fits before the first write. Each worker starts
  at zero. A failure must never cause a second update of a unit.
* Short independent loops with only stores call the worker directly.
  This saves generating a second copy of the loop and lets small batches use
  the same vector instructions. An empty range leaves the index alone.
* A straight run of additions, subtractions, multiplications and divisions
  on consecutive numbers uses two doubles or four singles per instruction.
  For `FLOAT_BITS = 32` the inputs must be rounded and each operation must
  have its own rounding step. The compiler preserves operation order and
  keeps multiplication and addition separate.
  Small bodies process four vectors per trip. Each worker handles its own
  scalar tail, even if its first item is unaligned. If another input such
  as a velocity list might be shorter, a failed range check sends the whole
  loop to the original code for the exact error and line.
* Live workers also combine two adjacent double fields, such as X and Y in
  a unit that moves or respawns. Both assignments must use matching
  operations, common scalar inputs and local temporaries. The second may
  not read what the first writes. Clang already paired these in the built
  movement loop. The profiler assigns packed arithmetic to the source
  expression, using the first field for a paired operation.
* The existing runtime samples the first rounds, then hands out contiguous
  pieces to a persistent pool if the remaining work warrants it. Each piece
  has its own registers. If several pieces fail, the earliest wins. Checked
  integer sums can replay serially, so a loop with stores and an unbounded
  sum stays serial. A floating-point sum stays in source order.

This applies to native `run` and standalone `build`. Rust-hosted script
entry points and web builds use a different path. Calls that allocate lists,
change reference counts, draw randomness from shared state or do I/O still
prevent sharing. Work inside one match can depend on its earlier ticks.
Different matches must be independent.

The pool samples successively larger pieces until it has measured about
four microseconds or run out of work. It considers sharing if
the remaining work appears to cost at least 40 microseconds and aims for
pieces of at least 10 microseconds. An awake worker now announces itself
and rechecks the job number before it can read a caller's arguments. This
avoids queuing every arrival on one lock. The caller closes the job and
waits for all registered readers before reusing its stack. Piece claims,
arrivals and the job number occupy separate cache lines on the test CPU.

A trial with 32 threads on the movement loop went from 5.89 to 5.33 million
instructions live and 4.12 to 3.80 million built after that pool change.
The respective medians also went from 294 to 538 and 313 to 550 microseconds.
These were three-sample trials before pairing the fields. They give no
evidence for a latency win from the pool change by itself.

## Reading the measurements

The results are from `34b8fba` on 27 December 2026.
These are small simulation kernels on shared x86-64 Linux with 16 physical
cores and 32 hardware threads. The timing runs held the machine's shared
measurement lock. Other work was active, so the ranges matter. The thread
counts are limits, including the calling thread. The runtime may keep a
short job local. The 32-thread runs use both hardware threads on each core.

* **Units** move 262,144 records with two positions, two velocities and a
  lifetime, or respawn on expiry. One pass per step, 160 timed steps.
* **Matches** play 32,768 independent fights to completion. Each uses local
  seeded integer state and alternating turns until one participant falls.
  Both versions allocate the next score list in seed order for each of 32
  steps. This tests whole simulations with scalar state. Matches allocating
  their own lists still need work.
* **Scale** applies `x * 0.999 + 0.25` to 1,048,576 doubles for 256 steps.
  Each pass reads and writes 8 MiB. This can be limited by moving data even
  when the instruction count falls.

The Rust program uses release mode and Rayon 1.12.0, with `par_iter_mut`
on units and numbers and an indexed parallel `map` and `collect` on seeds.
It also has a separate ordinary iterator path. There is one untimed warmup
step in every program. The timer excludes initialization and hashing.

The main runs check an ordered hash of all fields after both half and full
runs. A single combined hash can miss a collision. The separate `verify`
run compares each integer and each floating-point field independently to
serial Rust. For these positive finite numbers, Koob's one-value hash is
a one-to-one encoding of the 64 bits. Its operations are addition, shifts
combined with XOR, and multiplication by odd constants. Rust starts with
`to_bits()` and applies the same encoding. Neither test exercises NaN
payloads or the two signs of zero.

Each cell below gives **millions of retired instructions per step** followed
by **median microseconds [minimum–maximum]** over five samples. The driver
rotates the implementations. It counts user instructions across threads
and rejects multiplexed runs. Subtracting a run with half the steps from
the full run removes most startup, compilation, initialization and hashing
work. This difference still includes spinning and scheduling. One thread
best isolates code generation. At high worker counts the difference between
two noisy totals can be especially unstable.

### Units

Serial Rust measured 3.40 / 200 [150–338].

| Threads | Live Koob | Built Koob | Rust with Rayon |
|---:|---:|---:|---:|
| 1 | 3.67 / 369 [338–563] | 3.01 / 175 [150–206] | 3.01 / 181 [138–213] |
| 4 | 3.70 / 431 [344–613] | 3.00 / 250 [206–456] | 3.01 / 213 [188–325] |
| 8 | 3.74 / 325 [188–488] | 3.02 / 213 [175–275] | 3.04 / 269 [225–2344] |
| 16 | 3.86 / 663 [313–775] | 3.05 / 363 [200–2350] | 3.04 / 175 [138–1119] |
| 32 | 4.04 / 831 [606–2100] | 3.30 / 719 [400–1331] | 3.27 / 575 [444–3594] |

### Matches

Serial Rust measured 29.09 / 2219 [1938–4719].

| Threads | Live Koob | Built Koob | Rust with Rayon |
|---:|---:|---:|---:|
| 1 | 43.08 / 3250 [2719–26563] | 25.68 / 1938 [1813–3313] | 29.17 / 2063 [1750–2469] |
| 4 | 43.16 / 3000 [2563–3656] | 25.72 / 1781 [1375–11063] | 29.16 / 2531 [1844–6719] |
| 8 | 43.29 / 2594 [2125–4531] | 25.83 / 2219 [1938–9031] | 29.27 / 5063 [1719–7813] |
| 16 | 43.45 / 1188 [469–3375] | 26.05 / 938 [469–2156] | 30.09 / 781 [500–1375] |
| 32 | 43.80 / 563 [469–813] | 26.39 / 563 [438–719] | 37.97 / 531 [469–688] |

### Scale

Serial Rust measured 2.88 / 164 [117–164].

| Threads | Live Koob | Built Koob | Rust with Rayon |
|---:|---:|---:|---:|
| 1 | 2.23 / 113 [90–125] | 2.49 / 121 [113–129] | 2.88 / 137 [86–141] |
| 4 | 2.26 / 156 [66–184] | 2.51 / 90 [51–152] | 2.89 / 90 [63–133] |
| 8 | 2.28 / 47 [35–51] | 2.52 / 39 [35–43] | 3.18 / 47 [43–51] |
| 16 | 2.41 / 164 [117–219] | 2.63 / 191 [117–340] | 4.68 / 199 [160–234] |
| 32 | 2.61 / 414 [203–715] | 2.79 / 492 [383–543] | 8.36 / 805 [695–1055] |

## What the numbers show

Three one-thread samples at `41c3b27` with the same benchmark source gave
9.41 and 5.22 million instructions for units, 43.26 and 25.83 for matches,
10.49 and 2.88 for scale (live and built respectively). The largest
one-thread change was live scale, down 79%. Matches benefit principally
from running independent simulations together. The work inside each
fight changed little.

* **Units** took 22% more instructions live than Rayon on one thread.
  Cranelift previously emitted separate scalar X and Y updates. Pairing
  them reduced live work from 4.97 to 3.67 million. The remaining live
  difference is about 2.5 instructions per record. Clang already paired the
  fields but advanced the record pointer and tested the loop once per unit.
  Release Rayon processed two records per back edge. Asking Clang to unroll
  small worker loops over records twice brought the native count down from
  3.40 million to within 0.1% of Rayon. Built Koob had its lowest median on
  one thread. At 16, it took 363 microseconds against Rayon's 175 despite
  nearly equal counts. Live Koob improved from 369 microseconds at one
  thread to 325 at eight.
* **Matches** took 48% more instructions live than Rayon and 12% fewer
  built on one thread. The live path keeps checked arithmetic and branches
  in the repeated turn logic. Clang simplifies more of that loop. The
  measurements do not isolate the cost of each check. At 32 threads
  both Koob medians were 6% slower than Rayon. Relative to each program's
  one-thread median the speedups were 5.8× live, 3.4× built and 3.9× with
  Rayon.
* **Scale** took 23% fewer instructions live and 14% fewer built than
  Rayon on one thread. Four vectors per trip amortize loop control.
  Eight threads gave the lowest median for all three. Going from one to
  eight gave 2.4× live, 3.1× built and 2.9× with Rayon. At four threads
  the live median was 74% slower than Rayon's. At 32 threads all three
  were slower than at one.

The fastest worker limit varied with workload and load on the machine.
In an earlier five-sample run at `5f9d115`, before the native record
unroll hint, the 32-thread median for built matches was 375 microseconds.
Another earlier series gave 1,813. Worker wakeups, waiting for the last
piece, other work and memory traffic are plausible contributors. These
timings cannot distinguish them. For a real frame budget, measure the
actual batch on an idle target machine.

## Time to the first result

The feedback run uses the complete three-case source, four CPUs, 8,193
doubles, one warmup and one timed pass. It measures process startup,
compilation or rebuilding, execution and visible checked output. The Rust
dependencies were already built. The same input produced
`6202320527502838021` each time. Five trials per entry.

| Path | Millions of instructions | Median ms [range] |
|---|---:|---:|
| Base Koob live | 37.05 | 6.8 [6.3–35.0] |
| Base Koob build and run | 2,261 | 364 [295–374] |
| Koob live | 37.48 | 16.2 [13.9–18.0] |
| Koob build and run | 2,451 | 1,001 [531–1,234] |
| Release Rust rebuild and run | 4,066 | 1,238 [862–1,553] |

There is a cost to generating more code. Before reusing the worker for
short loops, the live path took 46.59 million instructions. Reuse brought
it within 1.2% of the base compiler. Native build and run still took 8.4%
more instructions than the base, including the extra unrolling.
The short path has its own tradeoff.
For a four-number list, calling the worker directly increased live work
from 89 to 92 instructions per pass. For four units the same change
enabled paired fields and reduced the count from 126 to 98.

Live feedback is much faster than rebuilding the Rust application here.
The timing difference between compiler revisions includes a large change
in load. Rebuilding the same Rust program alongside the base compiler took
382 ms [348–405] and 4,065 million instructions. The table shows its time
alongside the final compiler. The work was almost unchanged as its median
time more than tripled. These measurements cover one program and cannot
establish how long a person spends designing, testing or debugging a whole
feature.

## What was checked

* At every worker limit from 1 through 32, live Koob, built Koob and Rayon
  matched serial Rust field by field for 16,385 units, 16,385 matches and
  65,539 doubles, each after a warmup and seven more passes.
* The compiler tests compare packed operations with the optimizer disabled
  for both precisions, odd starts, every tail size, saved copies and input
  lists of different lengths. They also cover an actual dependence between
  neighboring items, a count close to overflow, a fault after a store, and
  the order of scores including a preexisting prefix.
* A separate regression test checks every element in two lists of 131,077
  numbers at each precision. Reciprocals distinguish positive and negative
  zero. The expression `(1 + d) * (1 - d) - 1` must yield positive zero
  after rounding the product, with `d` equal to 2⁻²⁷ for doubles or 2⁻¹³
  for singles. Fusing the arithmetic would leave a negative value. Live
  and built runs agreed at one and four threads.
* At `34b8fba`, 51 Rust tests and 11 language test files passed. Random
  checks with seed 271241 covered 20 multicore programs, 45 copy programs
  (12 with memory checks), 121 arithmetic programs, 381 loop boundaries,
  222 evaluation-order programs and 189 optimizer comparisons.
* ThreadSanitizer ran the C runtime test with 2,000 alternating jobs checking
  single visits and sums. Native disassembly showed packed double and
  single operations. Live checks used the emitted IR, instruction counts
  and agreement with scalar results.
* The tests cover these paths on Linux. No conclusions here about other
  operating systems, web builds, graphics, hosted scripts or full games.

## Reproduce on Linux

Use a dedicated build directory in `CARGO_TARGET_DIR`. This needs permission
to count user instructions with `perf_event_open`. The driver sets CPU
affinity, using one logical CPU per physical core before adding siblings.
The Rust target below matches the x86-64 instruction set used for standalone
builds in these runs. Run one case at a time with exclusive access to the
measurement slot.

```sh
D=$CARGO_TARGET_DIR
cargo build --release --locked -j4
"$D/release/koob" build bench/ticks/main.koob -o "$D/ticks"
RUSTFLAGS=-Ctarget-cpu=x86-64-v2 cargo build --release --locked -j4 \
  --manifest-path bench/ticks/Cargo.toml --target-dir "$D/rs"
python3 bench/ticks/measure.py "$D" verify
for case in units matches scale; do
  CASE="$case" SAMPLES=5 python3 bench/ticks/measure.py "$D" 1 4 8 16 32
done
RUSTFLAGS=-Ctarget-cpu=x86-64-v2 SAMPLES=5 python3 bench/ticks/measure.py "$D" feedback
```

The feedback command updates the modification time of `bench/ticks/ticks.rs`
to force a release rebuild of just the application each time. For the
baseline, build the compiler at `41c3b27` and run it on the same benchmark
source from `1ed8b58` or later.
