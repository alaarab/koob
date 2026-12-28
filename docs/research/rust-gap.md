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
the normal native JIT. Rust uses ordinary release arithmetic. Koob must still
report integer overflow. The inputs stay in range. For a separate control
run, `--checked-rust` enables Rust overflow checks as well, leaving both
Koob programs unchanged.

Each fresh process warms up on seed 10000, then waits on a pipe. The parent
attaches a pinned hardware instruction counter to the single benchmark thread,
releases it and reads the counter when the program signals completion. This
includes constructing the input, doing the work and retaining one answer per
seed, plus one pair of pipe signals per batch. Compilation, warm-up, printing
the answers and process teardown fall outside the interval. The runner checks
every returned integer, including warm-up, against Rust before printing a row.
It rotates the order of the three programs between trials.

- **Rust MI** is millions of retired user instructions per seed, median of
  three batches of 32 seeds. **B/R** and **L/R** divide built and live counts
  by Rust's. Below one means fewer instructions. With `--time`, the last three
  columns give process CPU microseconds and their own ratios. Time spent
  waiting for another job to leave the CPU is excluded. Instruction counts
  alone cannot predict elapsed time.
- **Peak KiB** is the maximum process high-water RSS through completion
  (`VmHWM`), including startup, runtime, allocator and the live compiler.
  It is a coarse process measurement, especially for small workloads.
- **Bytes** are the sizes of the stripped Rust and built executables and the
  live source including the driver. Live also requires the shared compiler
  executable whose on-disk size appears above the table.

## Results at `cd12db2`

The clearest win was ranking. Built Koob used 26% fewer instructions and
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

## Five more pairs, on 0.1.6

These cover work that the first pairs leave out. A crowd leaves a maze through
one gate, one walker to a cell. Fast shots stop at the first moving disc on
their way. Heroes gain and lose boosts, which recalculates a small table each
time. A checksum goes over every byte of a state. A state is packed into bytes
with variable-length numbers, read back and compared.

`python3 bench/gap.py --time --seeds 48 --trials 6 crowd discs boosts checksum packing`,
one core of a Ryzen 9 9950X with other work on the machine. Two runs agreed
within 4%, except for the time of packing, given as a range.

| Workload | Rust MI | Built / Rust MI | Live / Rust MI | Rust µs | Built / Rust time | Live / Rust time |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| crowd | 2.84 | 2.00 | 4.42 | 409 | 1.25 | 1.82 |
| discs | 20.21 | 1.17 | 1.42 | 1711 | 0.92 | 0.98 |
| boosts | 2.06 | 2.78 | 4.09 | 235 | 1.50 | 2.03 |
| checksum | 0.53 | 2.67 | 5.48 | 78 | 1.98 | 2.78 |
| packing | 2.39 | 1.43 | 1.79 | 160 to 240 | 0.82 to 0.93 | 1.09 to 1.24 |

Koob loses `checksum` because a product past 64 bits stops the program, so the
hash multiplies in parts. With a multiplication that wraps, built Koob takes as
many cycles as Rust. It loses `boosts` because each small table is a list on the
heap, where Rust keeps an array of eight on the stack. Rust with heap tables
takes 14% more cycles than built Koob.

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
