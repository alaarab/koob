# Live speed after an edit

Run `cargo build --release --locked` and `bash bench/live.sh` from the root.
Add names such as `shop path` to select pairs. Set `SKIP_HOT=1` to time the
same compiler without background compilation. On a tree that also has
the paired seats example, the runner includes `lobby`. Set `PARTS_ROOT` to
a tree containing `bench/parts` and `examples/parts` to use it separately.

The host writes a real source file, loads it, binds a function with
`Script::quick`, and checks the old answer. The first save adds one to the
result. Wall time starts before writing the file and stops after reload,
binding and checking the changed answer. The old binding must still give
the old answer. The second edit inserts an unrelated rule **before** the
measured one. This changes the line numbers. The reuse column times the
first batch after checking that edit.

From the first save to five seconds the driver calls the same binding
continuously, checking each result. At each checkpoint it times five
batches of 48 seeds, then does the same for release Rust, and reports
the median time per seed for each. Comparison is outside the timed batch.
Linux uses foreground thread CPU time. This excludes compiler work and
scheduler delays. Save time includes contention. Rust uses the x86-64-v2
target on x86-64 as in [the original pairs](rust-gap.md). The host calls
have a step budget. The original table uses short command runs that
usually finish before a background build can pay off.

## What runs

The existing Cranelift code answers the first call. On Linux, a frequently
called function containing a loop can also run code from the build compiler.
The eighth call signals an otherwise sleeping worker through an event
counter. The worker sends the optimized body to Clang at `-O3`.
It uses an anonymous file in memory and resolves calls to the same
runtime. A successful load publishes one entry address. An invocation in
progress finishes normally. The following call can use the new entry,
including a `Quick` bound before compilation. If Clang, anonymous executable
files or the dynamic loader are unavailable, the original code keeps running.
Use `CLANG` to select a trusted compiler or `SKIP_HOT=1` to disable this work.

Only trusted live scripts and unprofiled `run` use this path. Restricted scripts,
tests run by the command, and profiles keep their original compilation path.
The command keeps calls needing inlined trace frames and parallel loop bodies
in the JIT. The host can compile a loop with up to eight small helper
functions at most two calls deep. Recursion and calls into Rust stay on
the regular path. A single long call does not switch halfway through.

A version holds the code, including its literals and list descriptions, for
as long as any value or bound function needs it. The reuse key includes the
generated code of the entire group, its layouts and embedded locations.
A new version supplies its own heap and line table. A matching ready entry
needs only a new call wrapper. Weak cache entries do not keep old versions
alive. There is no persistent machine-code cache.

## Measurements

Measured on a shared Linux x86-64 host at `1c404d7`. The table shows
medians across three runs of each mode. Divide live CPU time by release
Rust CPU time in the same run, then take the median of those ratios.
Each cell gives **background compilation off / on**.
Smaller is better. A ratio of 1 means equal time.

| Workload | Save to answer, ms | 0.1 s | 1 s | 5 s |
| --- | ---: | ---: | ---: | ---: |
| projectiles | 11.55 / 13.57 | 1.98 / 1.12 | 1.84 / 1.03 | 1.87 / 1.07 |
| shop | 9.19 / 9.36 | 1.94 / 1.01 | 1.87 / 1.07 | 1.87 / 1.20 |
| particles | 8.91 / 10.01 | 2.22 / 1.30 | 2.14 / 1.15 | 2.24 / 1.13 |
| fight | 8.58 / 8.25 | 1.73 / 1.20 | 1.65 / 1.03 | 1.38 / 1.04 |
| path | 9.40 / 18.60 | 1.90 / 0.99 | 1.86 / 0.92 | 2.08 / 0.94 |
| lobby | 8.71 / 18.56 | 5.38 / 6.67 | 6.73 / 2.37 | 5.59 / 2.45 |

Across the first five, the geometric mean at five seconds went from
1.86× Rust to 1.07×. Including lobby it went from 2.24× to 1.23×.
Preparing C adds work to the reload. A separate worker compiles it.
Across the 18 timed saves the median rose from 9.18 to 11.79 ms.
Lobby still took *more* time at 100 ms with the worker enabled. Its
optimized code was useful by one second. The runs had no exclusive CPU
reservation, and individual batches can vary substantially.

| Workload | Live µs at 5 s | Rust µs at 5 s | Unrelated edit ms | Reuse µs | Compiler CPU ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| projectiles | 153.51 | 144.11 | 7.59 | 213.06 | 66.43 |
| shop | 92.56 | 83.29 | 10.78 | 118.05 | 65.13 |
| particles | 95.78 | 84.58 | 7.49 | 102.12 | 62.31 |
| fight | 914.61 | 882.87 | 28.07 | 964.45 | 61.61 |
| path | 129.73 | 145.45 | 8.70 | 145.68 | 52.97 |
| lobby | 1.28 | 0.52 | 15.61 | 1.14 | 139.41 |

These are independent medians with the worker enabled, except the last
column. That column comes from a separate run per workload with a
`CLANG` wrapper measuring child user and system CPU using `getrusage`.
It includes linking. Lobby triggered two compilations. Short sessions
can end before the time saved by faster calls repays the CPU spent
compiling them.

### How long until a change is visible?

On Linux, `SAVES=100 bash bench/live.sh` changes the result on each
save. It checks the first answer from each version and moves to the next
edit without warming that version. The process CPU column includes all
JIT threads during the slowest save. The other times are wall milliseconds.

| Workload | Median | p95 | Slowest | CPU at slowest | At least 100 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| projectiles | 11.79 | 24.85 | 52.67 | 21.01 | 0 |
| shop | 16.70 | 38.68 | 68.28 | 22.35 | 0 |
| particles | 12.45 | 24.58 | 70.19 | 16.72 | 0 |
| fight | 19.43 | 87.92 | 306.30 | 21.87 | 5 |
| path | 12.59 | 22.80 | 98.32 | 15.36 | 0 |
| lobby | 12.23 | 23.75 | 32.98 | 21.66 | 0 |

595 of 600 saves met the target. Scheduling and waits count against this
budget. The slowest save spent much more time waiting than executing.
Earlier development runs also saw a 187 ms lobby save and a 146 ms
unrelated edit. The runner now flags a missed checkpoint and reports
when its batch could actually start.

## Short lobby runs

The example at `game-parts` commit `720d59f` seats eight people and
runs 32 rounds. Every round also delivers a stale command. The four tests
include 192 combinations of sender, seat, action and ballot.

Use `python3 bench/parts.py lobby --seeds 4096 --trials 4` with that
fixture and point `--compiler` at the release binary for each revision.
Each row shows median retired user instructions per seed. All 4,097
results including warmup agreed with Rust on every trial.

| Change | Rust | Built | Live |
| --- | ---: | ---: | ---: |
| Before the lobby changes (`f01851e`) | 8,469 | 15,266 | 55,952 |
| Inline small handlers that pass many fields (`86daab5`) | 8,469 | 12,232 | 25,632 |
| Check single ownership in the JIT loop (`4d9d030`) | 8,469 | 12,232 | 24,318 |

Passing a whole record in both directions made a short handler expensive.
The standalone inliner includes that cost. The JIT also skips a
runtime call when a loop updates a list with just one holder. A shared
list still goes through the usual copy. Together these cut live instructions
by 57% and built instructions by 20%. This command still needs 2.87× Rust's
instructions live. It finishes too early to benefit from the second compiler.

## Checks

- The Rust tests check that an existing binding uses promoted code without
  changing its results, step counts or failure locations. An unrelated
  edit reuses the same code address. A changed handler gets new code,
  while old bindings and previously returned values keep working.
- A separate host held Clang behind a file signal while checking lobby
  seeds 0 through 4,096 and both signed 64-bit extremes. All 4,099 calls
  matched Rust before releasing the compiler and again after loading
  the library. This checks forward progress during compilation. It does
  not bound the worst scheduling delay of a single call.
- The built and live host checks both matched all 59 expected lines,
  including step limits. The inlining allowance for standalone code
  initially dropped one step from a host call. Keeping the original
  limit in embedded code fixed it. All 3,000 changes in the host copy
  test matched across 23 live reloads.
- With a missing `CLANG` executable the lobby runner completed on the
  original JIT path. The promotion tests themselves require working
  Clang and an executable anonymous file on Linux.
