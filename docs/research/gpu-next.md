# When would a card pay for longer matches?

**The hardware crossover is still open.** No physical GPU ran these contests.
The [earlier hardware result](gpu-matches.md) concerned 64 turns and one roll
per turn. Here each tick visits 20 to 200 units, each with a cooldown.
Rust had the lowest median time in each case. For 10,000 matches of
2,000 ticks and 20 units, a card has to return all scores in less than
**41.86 ms** to beat the median first Rust run. At 100,000 matches with
the same rules it has **519.94 ms**. Both numbers come from CPU measurements.

## What was measured

On 27 December 2026 I ran release builds at low priority with 32 Rayon
workers on a shared processor. The [Koob rules](../../bench/gpu/contest.koob) use four
bit sets and the [Rust reference](../../bench/gpu/src/contest.rs) a boolean
per unit. Each unit rolls once per tick even when resting. A hit
scores one and costs a tick. The side behind at the start of a tick has a
72/256 hit chance against 64/256. These are synthetic contests, with no
movement or search. A more complex world could change memory pressure
and the number of matches that can run concurrently.

Times are in milliseconds, **first / immediate repeat**. Each column uses
the median of [three completed runs](../../bench/gpu/contest.csv). For the first four rows, each process
ran all four cases in order. For each of the last two rows, three processes
ran one case with `--first-only`. Run 2 of each of these cases also ran software
Vulkan after the CPU comparison. All cases start at seed one.
The CPU comparisons span revisions `6074b57` through `f2e7542` with the
same contest rules. Empty CSV cells mark first-only runs.
The runner compares every margin, even if the sums agree.

| Matches | Ticks | Units | Rust | Koob built | Koob live | Margin sum |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 10,000 | 2,000 | 20 | 41.86 / 45.00 | 111 / 118 | 223 / 166 | −328 |
| 10,000 | 20,000 | 20 | 524 / 558 | 1,301 / 1,167 | 2,246 / 1,882 | −748 |
| 10,000 | 2,000 | 200 | 447 / 484 | 1,381 / 1,490 | 1,966 / 1,860 | 68 |
| 100,000 | 2,000 | 20 | 520 / 545 | 1,405 / 1,281 | 1,749 / 1,627 | −622 |
| 1,000,000 | 2,000 | 20 | 4,990 | 13,703 | 18,284 | 3,705 |
| 10,000 | 20,000 | 200 | 5,350 | 13,871 | 16,940 | 770 |

The measurement starts with an existing pool and allocated CPU output
arrays. First Koob times include loading one script per parallel chunk.
Rust and built Koob already include the rules in their binaries, so edits
need a rebuild outside these timings. Live Koob loads an edited rule
without a rebuild. Repeats reuse the scripts. On this
sample, built repeats took 2.1–3.1 times and live repeats 3.0–3.8 times the
Rust medians. This gap includes the different state representations.
It doesn't isolate a language or compiler cost.

Allow for noise. For 100,000 matches the Rust repeats were 479, 545 and
1,252 ms. The live repeats took 1,488, 1,627 and 4,520 ms. At a million
matches, first live answers ranged from 12.38 to 23.09 s. One million-match
two-pass attempt ran out of its 65 seconds on the last live pass. Its first
times of 6,428 / 13,960 / 15,404 ms (Rust / built / live) are outside the
table. The maximum combination of one million matches, 20,000 ticks and
200 units would visit four trillion units. It was not run.

## How to recognize a crossover

Let C be CPU milliseconds for a case, S the time to check source, compile
and set up the device, and B the time for **all** submissions, waits and readbacks for
the same seeds. A fresh run wins when `S + B < C`. With a retained pipeline
compare B to the CPU repeat time. Time both directly because changing
the number of slices changes the waits. Even with no launch costs, the
first four rows require about 9.56, 7.63, 8.95 and 7.69 billion unit
visits per second respectively to match first Rust.

For scale only, suppose setup cost 421 ms. At 10,000 matches of 2,000
ticks and 20 units that would exceed all three CPU times before any work
ran. At 100,000 it would leave about 99 ms for four billion unit visits,
including waits and transfer. At a million it would leave 4.57 seconds.
**421 ms was a whole first answer on different rules.** The actual setup
cost for these contests and their throughput on the card are both unknown.
There is no measured win in this range to report.

Even for the original tiny rules, the 126 µs warm result and 204 µs
parallel Rust median save just 78 µs per 10,000 matches. Charging the
original first answer once and assuming identical warm times afterwards
gives `421.24 + (n - 1) × 0.126 < n × 0.204` in milliseconds.
The first integer solution is 5,399 batches, ignoring additional idle
waits and assuming an already-running CPU pool. This arithmetic cannot
predict the larger workload. Register pressure, branch divergence,
serial work per seed and the number of submissions all change.

## Reproduce the comparison

Build the [benchmark](gpu-matches.md#run-without-a-window) and set `bin`
as described there. These commands are CPU-only. The results above use
a bonus of eight on the trailing team’s hit threshold.

```sh
export RAYON_NUM_THREADS=32
"$bin" --contest 10000 2000 20 8 --contest 10000 20000 20 8 \
  --contest 10000 2000 200 8 --contest 100000 2000 20 8
"$bin" --first-only --contest 1000000 2000 20 8
"$bin" --first-only --contest 10000 20000 200 8
```

To test the shader on a CPU, select Mesa's software ICD and pass `--gpu cpu`.
With an available dedicated device, pass its explicit DRM name instead.
For a cold comparison run each shape in its own process. For a sweep, put
several cases on one command line and use the retained timings including
waits. Run at least three processes, rotate the order, and bracket changes
of winner by varying one dimension at a time. Check the individual samples
for overlap before claiming an advantage. Keep the
[driver information and warnings](gpu-matches.md#how-much-to-trust-the-warning).

[Preparing shaders](gpu-matches.md#shorter-startup) moves compilation to
the build for known rules. [Editing a table](gpu-matches.md#editing-score-tables)
can avoid pipeline creation altogether. [Fixed thousandths](gpu-matches.md#which-decimals-can-decide-a-match)
keep the decision boundary exact.

## What software Vulkan established

Mesa llvmpipe 26.3.1 produced the same margins as the Rust reference for
all six workloads. The four smaller cases used four llvmpipe workers.
The two larger checks used a limit of sixteen. The million-match comparison
verified 100 slices of 10,000 seeds. For 20,000 ticks and 200 units a
65-second run timed out during software Vulkan. Two separate 5,000-match
runs with offsets 0 and 5,000 verified the whole range. Their margin sums
of 14 and 756 agree with the full CPU run's 770.

**Submission size can change the answer about speed.** The default
400-million-visit limit leaves just 100 seeds in the longest case, two
groups of 64 with one partially occupied. On llvmpipe, with prepared
shaders and seeds 1 through 5,000, 50 such submissions took 25.20 s
through readback. One submission of 5,000 seeds took 3.42 s. A single
submission of all 10,000 seeds took 10.16 s from source on llvmpipe
against 4.45 s in Rust, 13.15 s built and 16.94 s live in that run.
These are single observations on a busy processor. They demonstrate sensitivity
to launch shape. They cannot tell us the size of that effect on a card.

```sh
cargo build --release --manifest-path bench/gpu/Cargo.toml --features prepare
export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json
export LP_NUM_THREADS=16 RAYON_NUM_THREADS=32
"$bin" --gpu cpu --first-only --contest 5000 20000 200 8
"$bin" --gpu cpu --first-only --offset 5000 --contest 5000 20000 200 8
"$bin" --gpu cpu --first-only --slice 5000 --contest 5000 20000 200 8
"$bin" --gpu cpu --first-only --slice 10000 --contest 10000 20000 200 8
```

An explicit `--slice` replaces the default work budget. Large submissions
can run for seconds without an opportunity to check the device again.
Use the default on a shared system. A dedicated device is needed to
measure how much wider launches help without interfering with other work.
