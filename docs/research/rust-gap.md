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
  waiting for another job to leave the CPU is excluded. Instruction counts alone cannot predict elapsed time.
- **Peak KiB** is the maximum process high-water RSS through completion
  (`VmHWM`), including startup, runtime, allocator and the live compiler.
  It is a coarse process measurement, especially for small workloads.
- **Bytes** are the sizes of the stripped Rust and built executables and the
  live source including the driver. Live also requires the shared compiler
  executable whose on-disk size appears above the table.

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
   dispatch. This was the largest built gap and a small runtime change could
   help both modes. See the isolated test below.
2. **Projectiles, 1.39× and 2.40×.** The surviving-shot branch still calls
   `rt_unique` before storing five fields, even on a tick with no sharing.
   Expiry loads the last shot, calls `rt_unique`, `rt_last` and `rt_remove`,
   then fills the hole. Rust writes through a mutable reference and uses
   `swap_remove`. Checking the holder count in live code also helps terrain.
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
   A cheap first step is to inline that operation.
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
