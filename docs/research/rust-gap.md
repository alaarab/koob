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
report integer overflow. The inputs stay in range.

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
