# Collision, movement and changing lists against release Rust

Measured compiler `3c10454` against `4bda8dd` on Linux x86-64. A ratio below
1 favors Koob. Built and live run the same source with ordinary checked
integer arithmetic. The Rust comparison uses idiomatic release arithmetic.

**Contacts are at Rust's level.** Counting every pair of discs took 5.6%
fewer instructions built and 9.0% fewer live. The 48-seed suite checksum
was 79006 in all three programs. In the timing run the built time was close
to Rust's, and live was about 10% faster.

**What changed for a game loop**

- Local lists can carry bounds on an integer field when all the writes
  support them. This removes overflow checks from bounded squared distances.
  A pure scan can count matches from zero and check the final addition at the
  source location of the original increment. Live code handles four records
  per branch in short scans, then runs the remaining iterations normally.
- Moving 4,096 units for 96 ticks now takes 2.97 million live instructions
  per seed, down from 6.99 million. Built Koob and Rust are within 1% of
  each other. Live code keeps adjacent velocity fields together for the
  position update. The independent trail loops process two 64-bit or four
  32-bit numbers per vector. A running sum or a dependency on the previous
  element still needs ordered execution.
- Terrain checks a window of indices once per row. Short rows keep the
  original checks and error order. Live code uses two columns per vector
  only when input and output are separate, and folds the offsets into loads.
  The built version beat Rust on both measures. The live loop still needs
  more instructions for the nine loads, threshold, loop control and tails.
- For maps, telling Clang that integer keys are unpredictable kept it from
  inserting branches at each binary search step. Both modes beat Rust on
  measured CPU time even though live ran 6% more instructions.
- For projectiles, the list can stay unique across updates and removals.
  A checked pop from a list of plain items becomes a length store. Live
  short-circuit conditions jump directly to the selected branch when safe.
  For shop, one signed division now handles both error cases of a checked
  remainder. Rust still leads live on both. Koob retains checked arithmetic,
  and shop also does dynamic divisions and checked swaps in its inner loop.

## Warm work per seed

The [gap harness](https://github.com/alaarab/koob/blob/c145c354746a332a5f9b2b16a533718bd941024c/bench/gap.py)
and original 15 pairs came from `c145c35`. The measurements used its pipe protocol and
hardware counter with this compiler, without integrating the other branches.
The snapshot and hashing results here therefore include work already
addressed separately. These timings cannot be added to speedups on other
branches.

Each row gives medians from six rotating batches of 48 seeds, pinned to one
logical CPU with `MAX_CORES=1`. The Rust executable used `rustc -O`,
`-Cpanic=abort` and `-Ctarget-cpu=x86-64-v2`. Koob used the release compiler
for both `build` and `run`. All 49 answers per trial, including warm-up
seed 10000, matched Rust. The counter excludes warm-up, compilation and
printing the results. MI means millions of retired user instructions.
B and L are the built and live ratios against Rust. Time is process CPU
time. The machine was shared, so frequency and contention varied. Treat
close times as ties. These timings are less stable than the counts.

The last two columns are a separate regression check using one batch of
the same eight seeds on both compiler revisions, with each mode compared
to itself. Negative means fewer instructions than the base. All 38 rows
across both tables matched their original answers. The largest increase
was 1.49% on built suite fight. The 3% comparison applies to instruction
counts. The timing runs do not establish a 3% bound on wall time.

| Workload | Rust MI | B/R MI | L/R MI | Rust µs | B/R time | L/R time | B vs base | L vs base |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| balls | 1.090 | 1.008 | 1.491 | 90.9 | 0.92 | 1.29 | -0.03% | -18.51% |
| broadphase | 2.487 | 0.759 | 1.242 | 547.8 | 0.91 | 1.20 | -7.56% | -11.45% |
| fight | 11.999 | 1.082 | 1.863 | 579.2 | 1.03 | 1.79 | 0.00% | 0.00% |
| inventory | 1.179 | 1.209 | 1.631 | 163.1 | 1.07 | 1.26 | 0.00% | 0.00% |
| maps | 1.244 | 0.918 | 1.060 | 186.1 | 0.67 | 0.76 | -4.29% | -1.83% |
| particles | 1.683 | 1.248 | 2.051 | 101.6 | 1.06 | 1.95 | -0.12% | -0.18% |
| path | 0.996 | 1.203 | 2.838 | 154.4 | 0.86 | 1.76 | 0.00% | -0.57% |
| projectiles | 2.434 | 1.160 | 1.320 | 151.4 | 0.81 | 1.14 | -16.57% | -44.93% |
| ranking | 1.036 | 0.728 | 0.978 | 85.7 | 0.57 | 0.75 | -2.12% | -0.80% |
| search | 9.055 | 1.196 | 1.331 | 925.8 | 1.04 | 1.21 | 0.00% | 0.00% |
| server | 0.962 | 1.115 | 1.663 | 69.0 | 1.27 | 1.44 | 0.00% | -11.10% |
| shop | 1.056 | 1.101 | 1.371 | 105.4 | 1.02 | 1.69 | -9.77% | -23.27% |
| snapshots | 1.026 | 4.035 | 3.942 | 150.6 | 1.39 | 1.26 | -1.57% | -1.65% |
| terrain | 2.060 | 0.907 | 1.258 | 133.4 | 0.85 | 1.15 | -74.88% | -75.56% |
| text | 2.764 | 0.952 | 1.256 | 209.1 | 0.91 | 1.18 | +0.01% | 0.00% |
| contacts | 20.180 | 0.944 | 0.910 | 1052.2 | 0.96 | 0.90 | -49.72% | -48.38% |
| scale | 2.259 | 1.024 | 0.833 | 100.9 | 1.01 | 0.84 | -0.01% | -76.69% |
| scale32 | 1.180 | 1.046 | 0.895 | 52.5 | 1.03 | 0.80 | -52.73% | -89.06% |
| motion | 3.160 | 1.010 | 0.939 | 155.2 | 0.88 | 0.88 | 0.00% | -57.56% |

For the original pairs use `python3 bench/gap.py --time --seeds 48 --trials 6`
with the harness available alongside the compiler under test. This branch
adds [motion](../../bench/gap/motion.koob) and [scale](../../bench/gap/scale.koob)
in the same pair format. The driver itself belongs to the revision linked
above. For scale32 use the scale pair with `const FLOAT_BITS = 32` at the top
and `f32` for the Rust calculations. For contacts use the existing
[Koob](../../bench/suite/lang/game.koob) and [Rust](../../bench/suite/game.rs)
`contacts(seed)` as the pair's `run(seed)`. The gap workloads and suite
workloads with similar names can have different inputs and iteration counts.

## The full single-core suite

One run per revision for each [suite](../../bench/suite.py) case, selecting
one case per process. A temporary benchmark entry point signaled readiness
before dispatch and completion after printing the result. The same pinned
user counter measured the interval between the two pipe signals. This
includes dispatch, the clock reads and result formatting, and excludes
compilation. Rust used Cargo release with the same CPU and panic settings.
The numerical results matched, including the floating-point cases.

| Case | Result | Rust MI | B/R MI | L/R MI | B vs base | L vs base |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| contacts | 79006 | 968.29 | 0.944 | 0.910 | -49.72% | -48.38% |
| fight | 87988608 | 651.72 | 0.895 | 1.247 | +1.49% | -1.00% |
| enemies | 372074 | 1005.90 | 1.836 | 1.932 | 0.00% | 0.00% |
| rollback | 17405 | 552.57 | 1.384 | 1.428 | 0.00% | 0.00% |
| gravity | 1935.0508271219305 | 591.00 | 1.049 | 1.345 | -1.59% | -8.72% |
| matrix | 17200 | 1032.00 | 0.936 | 1.620 | 0.00% | 0.00% |
| primes | 348513 | 100.88 | 1.069 | 2.219 | 0.00% | +0.01% |
| sparks | 6652300.000001541 | 641.66 | 0.938 | 0.751 | 0.00% | -0.05% |
| fractal | 29624109 | 435.87 | 1.099 | 1.451 | 0.00% | -19.18% |
| maze | 4689355 | 609.82 | 1.098 | 2.377 | +0.96% | -17.48% |
| life | 70960 | 2049.12 | 0.649 | 1.294 | 0.00% | -17.20% |
| words | 6005000 | 280.17 | 0.981 | 1.333 | +0.44% | -1.70% |
| sort | 1075742237 | 241.15 | 0.246 | 0.398 | 0.00% | -0.02% |
| shapes | 25890519698.751816 | 342.81 | 0.972 | 1.323 | 0.00% | 0.00% |
| fib | 39088169 | 1240.76 | 0.624 | 1.397 | 0.00% | 0.00% |
| collatz | 559 | 3888.09 | 0.852 | 1.112 | 0.00% | 0.00% |
| path | 323971430 | 472.59 | 1.052 | 1.767 | 0.00% | -16.60% |
| rules | 127209145 | 218.56 | 1.359 | 2.128 | 0.00% | -2.68% |
| replay | 3228522344 | 1125.62 | 1.208 | 1.272 | +0.15% | -2.21% |

## Cost of seeing the first result

The optimizer initially added 3.24% to the uncached function tests. Reusing
unchanged loop analysis and avoiding temporary copies of nested instructions
brought that down to 2.48%. Loading the whole suite with no case selected
costs 0.49% more. Running one actual simulation including compilation used
fewer instructions in each of the cases below.

These are whole-process retired user instructions in millions, with counting
enabled on exec and inherited by compiler threads. The suite ran with
`koob run bench/suite/lang none`, and the unchanged function tests with
`koob test tests/functions.koob --no-cache`. Each other row ran the live
driver with the warm-up seed only. Medians of five launches, three for suite
and trail. This measures compiler and execution work. It does not measure
human development time or Rust edit latency.

| First result | Base MI | Current MI | Change |
| --- | ---: | ---: | ---: |
| Load suite, no case | 224.58 | 225.68 | +0.49% |
| Uncached function tests | 66.05 | 67.68 | +2.48% |
| Contacts | 56.98 | 43.33 | -23.96% |
| Terrain | 28.52 | 23.83 | -16.45% |
| Shop | 17.12 | 16.38 | -4.33% |
| Projectiles | 20.69 | 17.55 | -15.16% |
| Motion | 22.04 | 19.30 | -12.40% |
| Trail, 64 bit | 22.08 | 17.03 | -22.84% |

## Checks and limits

- All 58 tests from `cargo test --release --locked --tests` and every top-level `tests/*.koob`
  file with caching disabled passed. Random programs were checked against
  Python after the changes, with and without optimization and a subset built.
- The focused generators in `tests/fuzz_contacts.py`, `tests/fuzz_neighbors.py`
  and `tests/fuzz_numbers.py` check overflow locations, shared and in-place
  buffers, scalar tails, field dependencies and both floating-point precisions.
  The copies, evaluation-order, maps, callbacks and multicore generators
  also ran. These were targeted runs. The full `tests/run.py` matrix and
  other platforms were not exercised.
- The movement measurement covers adjacent pairs of 64-bit fields with
  independent updates. Many mixed loops still run scalar code. Particles,
  path finding, the larger enemy simulation and rollback remain substantial
  gaps. Per-seed checksums are useful comparisons, but the randomized tests
  also check full output and error locations.
