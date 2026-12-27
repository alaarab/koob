# One rule inside a Rust program

Run `cargo run --release --manifest-path bench/inside/Cargo.toml --features live`.
Omit `--features live` for a host with only the built rules. The package is
separate so its normal dependency on the runtime can omit the compiler.

## Starting point (41c3b27)

The Rust engine keeps positions, power and radius in four doubles per source.
It asks how much damage reaches a point, using inverse distance with a radius
to keep the denominator positive. Both implementations sum in input order.
The host checks exact equality at 32 positions for each size and checks the
entire returned list. The scalar control increments an integer. The transfer
control reads one indexed power, so copying is visible without a long loop.

Linux x86-64 release, one CPU, under the capture lock. Median of seven
batches. Each cell gives retired user instructions per operation and elapsed
nanoseconds. The Linux counter follows the compilation thread too. Times on
a shared machine varied substantially between runs. Treat these as samples.

| Operation | Rust | Built | Live |
|---|---:|---:|---:|
| Increment (quick) | 7 / 0.3 | 390 / 32.8 | 406 / 24.1 |
| Increment (dynamic) | same | 1,286 / 77.5 | 1,302 / 70.1 |
| Pass slice and index 2 KiB | 23 / 1.2 | 821 / 51.7 | 841 / 48.8 |
| Pass slice and index 200 KiB | 23 / 1.2 | 10,323 / 1,911 | 10,346 / 1,402 |
| Read 2 KiB into a Vec | — | 10,347 / 681 | 10,375 / 788 |
| Read 200 KiB into a Vec | — | 19,867 / 2,502 | 19,895 / 2,250 |
| Damage, 64 sources | 948 / 145 | 2,024 / 151 | 2,543 / 247 |
| Damage, 6,400 sources | 92,821 / 14,460 | 78,057 / 7,303 | 129,264 / 14,619 |

Rust can inline the increment. A quick call still locks the heap, sets up
error recovery and passes slots through the runtime. A dynamic call looks
up the function and checks types again. Passing a Rust slice allocates and
copies a list. Reading with `Value::read` resolves the path and item layout
and allocates a new vector. The damage rows instead clone a resident
`Value` per call. The clone shares storage until a change. At 64 sources
the boundary matters. At 6,400 the built loop used 16% fewer instructions
than Rust and live used 39% more. Equal instruction counts need not imply
equal time, especially with square roots and division.

The host rejects an incomplete edit, verifies the old result, then alternates
the multiplier between one and two. From starting the file write through
`reload_with`, rebinding, adopting the state and checking the first answer,
the median was 9.88 ms (73.1 million instructions) at 2 KiB and 12.17 ms
(89.7 million) at 200 KiB. This includes neither editor polling nor drawing.
A handle from the old version cannot take the new version's state.
