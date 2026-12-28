# What a copy costs

For a read-only prediction, use `let next = all`. Koob counts one more owner and waits for
a write. On the starting revision, `all.slice(0)` copies every unit and counts every inventory,
even if nothing changes. Both expressions have the same value semantics.

## Measurement

Run `cargo build --release`, then `python3 bench/memory.py` on Linux x86-64 with access to
hardware performance counters. The driver builds the same workloads with Koob and
`rustc --edition=2021 -O -Ctarget-cpu=x86-64-v2`. It checks the output of every live and
built run against Rust, including the zero-tick runs. The table gives the median of three
differences in **millions of retired user instructions** on one core, subtracting the cost
of running the same program with zero ticks. This removes setup and most live compilation
cost. Short differences are noisy. These counts do not measure stalls or elapsed time.

### Starting point at bad95a8

8,192 units, Rust 1.100.0. Each row reports the extra work after setup.

| Work | Ticks | Checksum | Rust | Built | Live |
| --- | ---: | ---: | ---: | ---: | ---: |
| Predict with a full slice | 2,048 | 16565248 | 5.63 | 226.95 | 411.79 |
| Predict with assignment | 2,048 | 16565248 | 5.63 | 4.18 | 6.17 |
| Queue visible points | 256 | 31252788748 | 36.83 | 53.13 | 81.11 |
| Look up consecutive IDs | 2M | 254999872 | 426.80 | 358.29 | 380.69 |
| Look up IDs 97 apart | 2M | 254999872 | 426.80 | 350.43 | 374.35 |
| Read HP from 32-byte units | 2M | 254999872 | 28.00 | 42.00 | 57.99 |
| Read HP from an 8-byte column | 2M | 254999872 | 26.00 | 40.00 | 55.96 |

- Prediction forks on one tick in 64. Rust uses nested `Rc<Vec<_>>` and `make_mut` in
  both rows. Eager slicing copies 16,777,216 units (512 MiB of payload) and visits their
  inventories on retain and release. Assignment copies 262,144 units (8 MiB) on the
  actual forks. The difference accounts for 98% of built and 98.5% of live instructions
  in the slice row, including allocation, copying and reference counts together.
- Visibility builds a fresh queue each tick and consumes every point in order. A conditional
  push misses the compiler's reservation for a fixed number of pushes. Koob spends 44% more
  instructions built and 120% more live than Rust's ordinary Vec. The live backend calls
  the runtime for each push and its last index.
- Both maps preserve sorted key order, with a BTreeMap in Rust and sorted key and value
  arrays in Koob. Relative to indexing HP directly, the ID calculation, search and key
  checks together account for about 89% of built and 85% of live instructions on consecutive
  IDs. A dense array is a useful control when the domain permits one.
- Both HP scans follow the same permutation and include checked arithmetic in Koob.
  A separate column saves only about 5% built and 3% live by instruction count. Even the
  column takes 54% more instructions built and 115% more live than Rust. Cache effects
  require a separate measurement. The comparison excludes creating the column and keeping
  it current, work an automatic layout change would have to address.

## Share a complete slice

The lowering pass recognizes `xs.slice()`, `xs.slice(0)`, and `xs.slice(0, xs.length)`
when the explicit length comes from the same local or fixed field. Only the literal zero
and that side-effect-free length can be omitted. Other bounds still run in order. The
compiler uses the existing assignment path, including its retain or move, so uniqueness
analysis sees the sharing before deciding whether an update needs a copy. The first
change to either side still makes every shared list along that path independent.

With `SKIP_WHOLE_SLICE=1 python3 bench/memory.py --case slice`, prediction took 226.95M
instructions built and 411.78M live. With the switch unset it took 4.17M built and
6.16M live. Rust took 5.63M. Built used 26% fewer instructions and live used 9% more.
The remaining work includes the 32 actual forks and their nested reference counts.
No new syntax or annotation is needed.

## Consecutive integer IDs

Map insertion maintains one strictly increasing key per value. Replacement leaves keys
alone and deletion preserves their order. For more keys than the 4,096 cached guesses,
the runtime checks whether last minus first equals count minus one. Each adjacent pair
differs by at least one, so equality proves every gap is one. The span is unsigned to
cover both signed extremes. After the end checks the index is in range and the signed
difference fits. A hole sends the lookup through the ordinary search. Empty maps and
packed enum keys keep their own paths. No extra index is allocated or invalidated.

Here `--rust-arrays` also checks Rust's `binary_search` on separate sorted keys and
values. Each row is two million lookups, in millions of instructions. All three programs
returned the same scores. Off and on refer to the consecutive-ID check.

| IDs | Rust arrays | Built off | Built on | Live off | Live on |
| --- | ---: | ---: | ---: | ---: | ---: |
| 8 consecutive | 97.46 | 166.01 | 168.01 | 203.98 | 208.00 |
| 32 consecutive | 133.46 | 94.01 | 100.01 | 172.08 | 180.01 |
| 1,024 consecutive | 223.46 | 94.13 | 100.13 | 172.10 | 180.11 |
| 8,192 consecutive | 277.46 | 358.52 | 92.01 | 380.79 | 148.02 |
| 8,192 sparse | 277.46 | 351.78 | 360.45 | 374.19 | 382.58 |

At 8,192 consecutive IDs the check saves 74% built and 61% live. The compact HP
column is still cheaper when IDs are known to be dense. The extra guard costs up to
6.4% on the smaller cases above. With gaps, Koob still pays for both a cache probe
and a binary search on misses. That costs 30% more instructions built and 38% more
live than Rust arrays, even though both beat the ordered tree by this measure. Probing
density on every small map instead cost 17% extra built at 32 sparse keys. Checking
after a cache miss and populating the cache took 135M built and 210M live on the
large consecutive case. The size guard gave the better balance here.

A separate five-pair wall-clock run (`--time --scale 2 --runs 5`) under a shared
measurement lock gave 153 to 7 ms built and 51 to 12 ms live for consecutive keys.
Sparse keys went from 150 to 181 ms built and 55 to 70 ms live. The machine was
busy and even unchanged Rust tree runs moved from 131 to 149 ms on sparse keys.
Treat the timings as directional, particularly for sparse keys.

To compare without the guard, define `SKIP_DENSE_KEYS` for both copies of the C runtime.
On Linux with clang the following builds the live compiler and selects the wrapper for
the built comparison. Run a normal release build again afterwards.

```sh
CFLAGS=-DSKIP_DENSE_KEYS cargo build --release
printf '%s\n' '#!/bin/sh' 'exec clang -DSKIP_DENSE_KEYS "$@"' > target/clang-sparse
chmod +x target/clang-sparse
CLANG="$PWD/target/clang-sparse" python3 bench/memory.py --case dense --case sparse --rust-arrays
```

## Push into spare room in a live loop

A conditional push cannot use the existing reservation for a loop that pushes once
per round. The live compiler now emits the same two tests as `rt_push`. A count of one
proves sole ownership, and length below capacity proves space for one initialized item.
In that case it increments the length in place. Otherwise the original call handles
growth, shared lists and the empty literal. `last` is length minus one, including
the empty case where removal must still fail. Profiling retains the calls so samples
keep their attribution. Built code already inlines these operations through C.

These comparisons use the final queue program, including the new direct control.
Use `--case visible --case direct --setup --runs 5`, once with `SKIP_INLINE_PUSH=1`
and once without it. Compare on and off within this pair, since adding a function
also changed code generation in the baseline.

| 8,192 candidates per tick | Rust | Built | Live off | Live on |
| --- | ---: | ---: | ---: | ---: |
| Queue, 256 ticks, M instructions | 35.44 | 53.13 | 91.69 | 71.98 |
| Score immediately, 256 ticks, M instructions | 15.73 | 37.85 | 39.31 | 39.26 |
| Zero ticks including startup, M instructions | 0.37 | 0.27 | 35.70 | 36.06 |

Both algorithms returned 31252788748. Materializing and consuming the queue adds
29% of the built total and 57% of the original live total, including the second pass
and differences in loop optimization. After inlining it accounts for 45% live.
The queue still costs 50% more instructions built and 103% more live than Rust.
Koob checks integer arithmetic and ownership, and live code still needs a branch
and the fallback call to grow. When the consumer can run immediately, skipping
the queue in the program is a larger win.

With the measurement lock, `--time --scale 16 --case visible --runs 7 --setup` gave
79.3 to 49.9 ms live for 4,096 ticks. Built took 27.8 ms and Rust 21.2 ms in the
second run. Live startup went from 5.65 to 5.91 ms. Extra compilation work matters
for short edit cycles. Inlining every push initially increased a complete run of
512 straight-line pushes from 93.9M to 173.0M instructions. Limiting it to loops
kept the runtime saving and brought `--straight` to 93.81M off and 93.83M on.

At 131,072 units, eight million HP reads with the lock took 11.1 ms built and
12.8 ms live for whole units, and 12.5 and 15.1 ms for the column. Rust took
12.1 and 11.7 ms respectively. This run gave no consistent reason to split the
fields of a list automatically, even before counting the cost of maintaining
the column. Load on this machine limits the precision of the timings.

## Runtime operations

`python3 bench/memory.py --events` builds with clang source coverage, reads function
entries using `llvm-profdata` and `llvm-cov`, and subtracts the zero-tick counts. The
instrumented executable is checked against release Rust separately and never timed.
These are logical calls in the built program. An allocation may reuse a free block.
The nested columns count individual reference visits inside lists.

| Default workload | Allocations | List copies or growth | Slice calls | Nested retains | Nested releases |
| --- | ---: | ---: | ---: | ---: | ---: |
| Prediction with `SKIP_WHOLE_SLICE=1` | 2,080 | 32 | 2,048 | 16,777,216 | 16,777,216 |
| Prediction, slice or assignment | 64 | 64 | 0 | 262,144 | 262,144 |
| Visible queue | 2,816 | 2,816 | 0 | 0 | 0 |
| Direct, both lookups and both HP scans | 0 | 0 | 0 | 0 | 0 |

On the 32 changing ticks, prediction now copies the outer list and one inventory.
The previous eager slice allocated the outer list on all 2,048 ticks. Sharing adds
2,048 single retains while avoiding over 16 million nested retains. The queue
makes 1,408,404 pushes and requests a block 11 times per tick, including the
first allocation. Its remaining growth copies are an opportunity for workloads
that repeatedly rebuild queues of similar size. Each map case does two million
searches and allocates nothing during lookup.

## Check against other workloads

One run of all 14 workloads in `bench/suite` with one core gave the same numerical
results in release Rust, built Koob and live Koob. Counting the complete processes
including startup gave 13.24 billion instructions for Rust, 13.12 billion built
and 19.92 billion live. Turning off just the inline push raised live to 20.02 billion.
That is a 0.46% saving across this mix. Live still used 50% more instructions than Rust.
The aggregate cannot attribute that gap to particular functions. These totals weight
the longest computations most heavily and do not establish parity on individual programs.
