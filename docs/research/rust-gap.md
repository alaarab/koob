# Game workloads against release Rust

Run `python3 bench/gap.py` at the repository root. A shorter run such as
`python3 bench/gap.py fight ranking --seeds 8 --trials 1` checks particular
pairs. This needs Linux with permission to count user instructions through
`perf_event_open`, Python 3.11+, Rust, Clang, a C compiler and `strip`. No
graphics, network service or game assets are involved.

Each [pair](../../bench/gap/) implements the same simulation and returns one
integer summarizing the outcome. The runner builds the release compiler, calls
`koob build` and `koob run`, and compiles the Rust side with `rustc -O` and
panic abort. Both ahead-of-time builds target x86-64-v2 on x86-64. Live uses
the native JIT. On Linux the background compiler can replace hot loops
during a batch. Rust uses ordinary release arithmetic. Koob must still
report integer overflow on ordinary operations. The checksum explicitly
wraps multiplication in both languages. For a separate control
run, `--checked-rust` enables Rust overflow checks as well, leaving both
Koob programs unchanged.

Each fresh process warms up on seed 10000, then waits on a pipe. The parent
attaches a pinned hardware instruction counter to the single benchmark thread,
releases it and reads the counter when the program signals completion. This
includes constructing the input, doing the work and retaining one answer per
seed, plus one pair of pipe signals per batch. Initial compilation, warm-up, printing
the answers and process teardown fall outside the interval. The runner checks
every returned integer, including warm-up, against Rust before printing a row.
By default it rotates the order of the three programs between trials.
With `--time` it runs Rust, built, Rust, live, then reverses that order
on alternate trials. Each Koob run has its own adjacent Rust run.

- **Rust MI** is millions of retired user instructions per seed, median of
  three batches of 32 seeds by default. **B/R** and **L/R** divide built and live counts
  by Rust's. Below one means fewer instructions. With `--time`, the last four
  columns give median Rust process CPU microseconds per seed, the median
  of each set of paired time ratios and a noise estimate. Noise is the
  median absolute percentage change between the two Rust runs in a trial.
  The clock excludes time spent waiting for the CPU. Instruction counts
  alone cannot predict elapsed time.
- **Peak KiB** is the maximum process high-water RSS through completion
  (`VmHWM`), including startup, runtime, allocator and the live compiler.
  It is a coarse process measurement, especially for small workloads.
- **Bytes** are the sizes of the stripped Rust and built executables and the
  live source including the driver. Live also requires the shared compiler
  executable whose on-disk size appears above the table.

## Results at `05612d1`

The five new workloads come first. For those five, the original Rust at
`48c288b`, release Rust here and both Koob modes agreed on all 10,000
answers per workload. That check used `009e01a` plus the original Rust
sources. The only code change since then restores that original Rust
disc scan. Comparing integer summaries can miss differences that cancel
out. Packing also compares every decoded state with its input.

We ran `python3 bench/gap.py --seeds 48 --trials 3` for instruction counts
and `python3 bench/gap.py --seeds 48 --trials 12 --time` for paired times.
Both runs used logical CPU 12 on a shared Ryzen 9 9950X under Linux with
Rust 1.100.0, Clang 23.1.5 and GCC 16.2.1. Each row covers seeds 1 through
48 after the warm-up. Treat gaps near the Rust noise estimate as ties.
It measures typical variation. The instruction counter follows the
benchmark thread. The CPU clock includes other threads in the same
process. Longer runs can spend more of the batch in background-compiled
code. For example, live checksum used 1.04 million instructions per seed
here and 0.52 million in the separate 9,999-seed batch at `009e01a`.
We did not track code switches or isolate their effect.

| Workload | Rust MI | Built / Rust MI | Live / Rust MI | Rust µs | Built / Rust time | Live / Rust time | Rust noise |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| crowd | 2.83 | 1.16 | 2.25 | 487.77 | 1.07 | 1.43 | 3.5% |
| discs | 20.21 | 1.18 | 1.38 | 2166.58 | 0.95 | 1.11 | 3.5% |
| boosts | 2.06 | 2.27 | 3.27 | 313.02 | 1.53 | 2.09 | 6.8% |
| checksum | 0.47 | 1.01 | 2.19 | 86.06 | 1.01 | 1.10 | 1.2% |
| packing | 2.36 | 1.44 | 1.78 | 227.80 | 0.99 | 1.19 | 2.0% |
| balls | 1.09 | 1.01 | 1.48 | 103.28 | 0.98 | 1.26 | 3.3% |
| broadphase | 2.49 | 0.77 | 1.31 | 581.04 | 0.93 | 1.25 | 2.6% |
| fight | 12.00 | 1.15 | 1.64 | 662.08 | 1.13 | 1.77 | 3.3% |
| inventory | 1.18 | 1.21 | 1.74 | 154.38 | 1.05 | 1.22 | 1.8% |
| maps | 1.24 | 0.94 | 1.06 | 206.42 | 0.65 | 0.75 | 1.2% |
| motion | 3.16 | 1.01 | 0.93 | 174.64 | 1.00 | 0.93 | 1.2% |
| particles | 1.68 | 1.19 | 1.95 | 111.74 | 1.13 | 1.81 | 4.3% |
| path | 1.00 | 1.24 | 2.68 | 164.72 | 0.79 | 1.62 | 1.5% |
| projectiles | 2.43 | 1.16 | 1.56 | 159.88 | 0.87 | 1.36 | 2.2% |
| ranking | 1.04 | 0.73 | 0.98 | 93.49 | 0.59 | 0.76 | 2.7% |
| scale | 2.26 | 0.90 | 0.82 | 130.64 | 0.77 | 0.80 | 9.4% |
| search | 9.06 | 1.20 | 1.32 | 1004.70 | 1.12 | 1.27 | 2.8% |
| server | 0.96 | 1.06 | 1.76 | 65.76 | 0.92 | 1.24 | 2.5% |
| shop | 1.06 | 1.10 | 1.42 | 114.96 | 1.13 | 1.67 | 2.0% |
| snapshots | 1.03 | 1.03 | 1.12 | 172.09 | 0.99 | 1.05 | 0.6% |
| terrain | 2.06 | 0.99 | 1.52 | 150.07 | 0.83 | 1.30 | 2.1% |
| text | 2.76 | 0.90 | 1.25 | 133.50 | 0.90 | 1.10 | 1.6% |

All five new workloads retired more instructions than Rust in both modes.
Built checksum and packing tied Rust on CPU time within the observed
noise. Built discs took 5% less time with 3.5% noise, a narrow lead.
Built crowd took 7% more time and boosts took 53% more. Live took longer
on all five. Across all 22 pairs, ranking and scale used fewer instructions
and less CPU time than Rust in both modes.

### What the five pairs do

- **Crowd** sends up to 300 walkers through a maze to one gate. Both
  searches visit the four neighbors in the same order so ties break the
  same way. Koob shares one table of offsets across both loops. Rust uses
  fixed grids and reserves queue space for at most one entry per cell.
- **Discs** checks up to eight steps per shot against 64 moving discs.
  The first disc wins an exact tie. The original Rust iterator collects
  into one vector of known length. A trial with a fixed array and
  `is_none_or` raised Rust's count from 20.16 to 22.73 million per seed
  across seeds 1 through 9999 at `009e01a`, so we kept the original.
- **Boosts** recalculates eight traits when a boost starts or expires.
  Each hero owns a base table. Both functions copy it, apply flat amounts
  before percentages and return all eight values. Koob uses a local
  percentage table and returns the adjusted copy. The copy leaves the
  function, so it still needs heap storage. Rust uses arrays for the
  heroes and their traits and a vector for each variable list of boosts.
  In a separate experiment (`6e14b4f`), keeping just the base hit points
  and folding the traits directly into the result lowered Koob's counts
  from 4.67 to 3.83 million built and from 6.73 to 5.80 million live,
  but dropped the per-hero table and the returned list.
- **Checksum** hashes 400 pieces over eight ticks. Each of the 102,400
  bytes feeds the next FNV-1a step, low byte first. Koob's `*%` and
  Rust's `wrapping_mul` now do the same 64-bit multiply directly.
  Rust keeps the fixed set of pieces in an array.
- **Packing** writes 500 pieces and their tags six times. Both readers
  consume seven bits per byte until the high bit clears. Koob reads each
  byte once into a local. Rust clears and reuses a byte vector. Koob
  builds a fresh list of integers for each pass. The timings include
  decoding, equality checks and a sum over the bytes.

## Results at `cd12db2`

In this earlier run the clearest win was ranking. Built Koob used 26% fewer instructions and
45% less CPU time than release Rust. The clearest loss was terrain. It took
3.61× as many instructions built and 5.15× live, and 2.02× and 2.74× the
CPU time. Only ranking beat Rust on both measures in both modes in this run.

These are medians from `python3 bench/gap.py --time --seeds 48 --trials 6`
on Linux x86-64, pinned to one logical CPU, with Rust 1.100.0, Clang 23.1.5
and GCC 16.2.1 for the live runtime. The timing run held an exclusive capture
lock. Other work on the machine can still affect CPU frequency and cache
contention. Treat small time differences as ties. Memory and size triples
are in **Rust / built / live** order. Add 13,479,264 bytes once for the live
compiler. All 49 results per workload agreed in every trial.

| Workload | Rust MI | Built / Rust MI | Live / Rust MI | Rust µs | Built / Rust time | Live / Rust time | Peak KiB | Bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| balls | 1.09 | 1.01 | 1.83 | 61.39 | 1.01 | 1.43 | 2320 / 2400 / 10704 | 353992 / 35632 / 1286 |
| broadphase | 2.49 | 0.82 | 1.39 | 480.20 | 0.95 | 1.18 | 2480 / 2684 / 11008 | 354360 / 27328 / 1240 |
| fight | 12.00 | 1.08 | 1.86 | 492.61 | 1.01 | 1.56 | 2332 / 2404 / 10888 | 353880 / 35632 / 1595 |
| inventory | 1.18 | 1.21 | 1.63 | 139.42 | 1.06 | 1.41 | 2332 / 2404 / 10956 | 355432 / 35632 / 1417 |
| maps | 1.24 | 0.96 | 1.08 | 164.96 | 1.35 | 0.70 | 2364 / 2432 / 10760 | 361632 / 27336 / 1025 |
| particles | 1.68 | 1.25 | 2.05 | 80.30 | 0.99 | 1.76 | 2352 / 2480 / 10848 | 354424 / 35632 / 1206 |
| path | 1.00 | 1.20 | 2.78 | 135.38 | 0.83 | 1.49 | 2448 / 2764 / 11296 | 354464 / 23232 / 1432 |
| projectiles | 2.43 | 1.39 | 2.39 | 96.01 | 1.10 | 2.46 | 2356 / 2488 / 10840 | 353752 / 27336 / 1302 |
| ranking | 1.04 | 0.74 | 0.99 | 77.18 | 0.55 | 0.72 | 2448 / 2716 / 10888 | 359456 / 35640 / 800 |
| search | 9.06 | 1.20 | 1.33 | 874.80 | 1.09 | 1.32 | 2316 / 2388 / 10664 | 354200 / 27328 / 1385 |
| server | 0.96 | 1.12 | 1.84 | 92.84 | 0.93 | 1.44 | 2348 / 2392 / 10656 | 353864 / 23232 / 1387 |
| shop | 1.06 | 1.22 | 1.77 | 73.61 | 0.90 | 2.11 | 2320 / 2388 / 10828 | 355040 / 35528 / 1352 |
| snapshots | 1.03 | 1.11 | 1.24 | 144.89 | 1.01 | 1.03 | 2372 / 2472 / 10724 | 354408 / 39736 / 1021 |
| terrain | 2.06 | 3.61 | 5.15 | 115.76 | 2.02 | 2.74 | 2444 / 3152 / 11652 | 356632 / 35632 / 1393 |
| text | 2.76 | 0.95 | 1.26 | 136.23 | 0.97 | 1.16 | 2372 / 2500 / 10808 | 354432 / 23472 / 867 |

The 500-unit fight searches the other team for a nearest target for six
rounds. Broad phase inserts 4,096 boxes into a uniform grid. Path reconstructs
a shortest route on a 128 × 128 grid. The server applies 200 inputs and packs
nearby updates for 200 recipients, with no socket I/O. Balls use gravity,
bounces and friction. Projectiles remove dead shots by swapping in the tail.
Particles preserve order when culling. Terrain applies six majority passes.

Shop uses partial Fisher–Yates draws and removes purchases. Search is a
seven-ply draft with alpha–beta pruning. Ranking is stable on ties. Inventory
checks recipes against stock. Maps counts drops and records unique rare items
in key order, using a Koob record as a set and Rust ordered trees. Text builds
2,048 log entries and checks every byte. Snapshots retains eight frames and
hashes every tick. These checks compare the returned summaries. They cannot rule
out differences that cancel before the result.

### What explains the differences

- Ranking sends integer keys to the stable radix path in `rt_sort_by`. Rust
  uses its standard stable `sort_by_key`. The key range and input size matter.
- Map lookup is a useful warning about counts. Built Koob retired fewer
  instructions but took 35% more CPU time. The runtime searches sorted arrays,
  caches likely positions and moves suffixes on insert. Rust uses ordered
  trees. The measurements do not isolate stalls or branch prediction.
- The fight's extra 86% live instructions cost more in absolute terms than
  any other live excess here, about 10.3 million per six rounds. The distance
  calculation in generated code checks both subtractions, both squares and
  the sum. Server visibility uses the same checked distance pattern.
- Turning on Rust overflow checks raised terrain from 2.06 to 6.85 million
  instructions per seed. With `--checked-rust --seeds 48`, the built and live
  ratios were 1.09 and 1.55. For projectiles the Rust count rose from 2.43 to
  3.03 million and for search from 9.06 to 10.88 million. This control includes
  changes to vectorization and other optimizations caused by the checks.

## Which work to tackle first

These are the five largest **starting** gaps, taking the larger instruction
ratio of the two modes for each workload. The order below estimates likely
savings for the work involved. The ratios are measured. The effort estimates
are judgments. The baseline is `bad95a8` with the runner from `6f119d5`.

1. **Snapshots, 4.10× built and 4.01× live.** The generated code retains
   the list for history and calls `rt_unique` once before updating the 256
   units. It then calls `rt_hash_list` every tick. For 64 ticks and the
   final history check, that is 49,920 integer fields. In `walk_lists` each
   field went through the general stack traversal, slot lookup and type
   dispatch. The direct scan brought the ratios to 1.11 and 1.24. CPU time
   moved much less, from 1.04 and 1.06 to 1.01 and 1.03 times Rust. Each
   mix still depends on the previous result. The instruction reduction
   does not establish a comparable time saving.
2. **Projectiles, 1.39× and 2.40×.** The surviving-shot branch still calls
   `rt_unique` before storing five fields, even on a tick with no sharing.
   In the starting version, expiry loads the last shot, calls `rt_unique`, `rt_last` and `rt_remove`,
   then fills the hole. Rust writes through a mutable reference and uses
   `swap_remove`. A trial that checked the holder count inline saved 5% on
   projectiles and 3% on terrain but added about 2% to shop. Extra register
   moves and spills remained in the loop. The trial also raised instructions
   to start and compile the projectile program by about 1.3%, so it was dropped.
   The four checked position, velocity and lifetime updates remain necessary
   without a range proof.
3. **Terrain, 3.61× and 5.15×.** The generated inner loop contains nine
   input bounds checks, eight checked additions, a uniqueness check and one
   output bounds check per cell. There are 95,256 cells across six passes.
   The release Rust inner loop uses packed `paddq` and `pcmpgtq` instructions.
   A larger compiler change would have to prove the list lengths across buffer
   swaps and the 0-or-1 range of each input, or preserve the exact failing
   expression on a slower path. Removing overflow diagnostics would change
   the language.
4. **Path, 1.20× and 2.85×.** The live loop reads each of four direction
   offsets from a list, checks the addition and the predecessor index, then
   calls `rt_push` and `rt_last` on discovery. Rust has a fixed array of
   offsets. The build compiler can see the bodies of the runtime functions.
   In live code the last index is just a length load and a subtraction.
   Disassembly showed two indirect calls separated by a spill of the list
   pointer. Reading its new length directly after the push reduced the live
   instruction ratio from 2.85 to 2.78.
5. **Particles, 1.25× and 2.05×.** After the movement pass, the generated
   filter calls `rt_reuse`, reads five fields, checks lifetime, writes five
   fields per survivor and finishes with `rt_cut`. Reuse already avoids a
   fresh allocation for an unshared buffer. Rust's `retain` can leave the
   leading survivors in place. Skipping those stores would require keeping
   both the shared-source and in-place cases correct.

### Isolating the hash

Fill a list with integers 0 through 4095. For 64 rounds set its first element
to the round plus the seed, then XOR the list hash into the result. The Rust
control folds the same mixer over the length and all the integers, as in
[snapshots.rs](../../bench/gap/snapshots.rs). With eight seeds the baseline
retired 3.81 million instructions per seed in Rust, 20.46 million built and
19.70 million live. A straight scan brought built to 3.82 million, but live
still took 6.07 million. `objdump -d --disassemble=walk_lists target/release/koob`
showed a call to `rt_hash_int` on every word, reloading the mixing constants.
Inlining the mixer inside the scan brought live to 4.23 million.

The scan checks field kinds, offsets and stride once per nonempty list.
A byte plus padding can occupy eight bytes too. Empty lists can have no
descriptor. Ordering, the seed, the per-list step charge and the treatment
of nested lists stay unchanged. The [runtime test](../../tests/runtime.c)
checks a shared row, an empty child, an exact step budget, one step short
and a reordered byte field.
