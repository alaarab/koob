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

## Borrowing a resident state

Pass a list from Rust once through a quick function that returns it as a
`Value`, or start with the state a rule already returned. Bind the next
call with `quick::<(&Value, i64), f64>("power")` and call it with
`(&state, index)`. This borrows the Rust root and gives the rule a counted
reference. The list has no per-item transfer. The original survives an error.
A rule writing through `ref` gets a private copy and returns the changed
value. Move a unique `Value` instead for in-place changes when the old
version isn't needed.

Use `state.slice::<Source>("")?` to read the same list from Rust and
`state.slice_mut::<Source>("")?` to change it. A path such as
`"teams.0.sources"` works too. A mutable borrow makes each shared list
on the path unique first. The slice cannot outlive the value. No heap
lock is held while Rust uses it. The runtime does not relocate live items,
and numeric payloads contain no references for error recovery to trace.
Only matching numeric layouts work, including field order, precision,
stride and alignment. Use `read` and `write` for conversions, enums,
booleans, strings or changing length. Ordinary Rust slices still copy
on entry because they have no Koob list header or ownership counts.

The same host, including the checked call and its error boundary, measured
the following medians after adding borrowing. Units are instructions / ns.

| Operation | 2 KiB built | 200 KiB built | 2 KiB live | 200 KiB live |
|---|---:|---:|---:|---:|
| Borrow and index in Koob | 613 / 30 | 613 / 31 | 633 / 29 | 633 / 28 |
| Resolve and check a Rust slice | 9,576 / 576 | 9,576 / 527 | 9,719 / 523 | 9,719 / 540 |
| Index that slice in Rust | 22 / 1.2 | 22 / 1.2 | 22 / 1.1 | 22 / 1.2 |
| Damage with borrow | 1,418 / 120 | 77,451 / 7,205 | 1,937 / 179 | 128,658 / 14,122 |
| Rust damage | 947 / 143 | 92,820 / 14,119 | 947 / 142 | 92,820 / 14,231 |

The 200 KiB built input went from 10,323 to 613 instructions. Looking up a
slice each time still pays for comparing field names and layouts. Reusing
the resulting slice matches ordinary Rust indexing. Borrowing instead of
cloning removed 606 instructions per damage call in both modes. At 64
sources live still took 26% longer than Rust. Batch work into one call
when possible. The benchmark tests recovery from an out-of-range index
while Rust holds a slice and verifies the next result.
