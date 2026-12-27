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
