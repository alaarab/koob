# One rule inside a Rust program

Try the [running Rust host](../../bench/inside/examples/play.rs) from the repository root.

```sh
cargo run --release --manifest-path bench/inside/Cargo.toml --example play --features live
```

It starts with 6,400 sources (200 KiB) and prints `Damage 64000.00`.
Change `SCALE` to `2.0` in [damage.koob](../../bench/inside/rules/damage.koob)
and press Enter. The same process should print `Damage 128000.00` and how
long the edit took. A parse error or a failed first tick keeps the last
good rule. Restore the original multiplier before benchmarking. Type
`q` to quit. Omit `--features live` for a single tick with only built rules.

To repeat the measured comparisons, run
`cargo run --release --manifest-path bench/inside/Cargo.toml --features live`.
That command edits a temporary module automatically. The separate Cargo
package keeps the compiler out of the normal runtime dependencies.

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

For a Rust simulation that already has a flat numeric list, copy it into
shared storage once and keep it there. The example uses 32-byte records.

```rust
let mut sources = script.list(&initial)?;
let damage = script.quick::<(&koob::Value, f64, f64), f64>("damage")?;
sources.as_mut_slice()?[0].power += 1.0;
let hit = damage.call((sources.value(), 1.0, 2.0))?;
let current = sources.as_slice();
```

`Script::list` checks for a single list type with the Rust item's name
and matching layout. It needs no special rule for importing the list.
Alternatively use `value.into_list::<Source>()?` on a rule's result.
A read through `List::as_slice` needs no lock or type check. A write
checks the reference count under the heap lock and detaches a shared list.
Take one mutable slice per batch of changes.

To index in Koob, bind the next call with `quick::<(&Value, i64), f64>("power")` and call it with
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

The typed interface avoids repeating the layout check on each read. At
both sizes a fresh `as_slice` plus an index measured 28 instructions
versus 22 for Rust's own slice, both about 1.1 ns. Taking a fresh mutable
slice for each single update cost 139 instructions and 11.6–11.8 ns
versus 20 and 1.1 ns for Rust. The lock and uniqueness check explain
why batching writes matters. The host checked the entire updated state
and the rule result again after 700,000 updates per size and mode.

The example now calls the candidate rule *inside* `reload_with`, after
adopting and checking the numeric list. A failing first tick rejects
that version too. Median edit to answer was 7.86 ms at 2 KiB and
9.46 ms at 200 KiB (72.6 and 89.2 million instructions). At 6,400
sources the built rule used 77,451 instructions and 7.20 µs against
92,820 and 14.21 µs for Rust. Live used 128,658 and 13.93 µs against
92,820 and 14.00 µs for Rust in that run. There is no general speed
guarantee for another rule, machine or compiler.

## What the host writes

The example's [model](../../bench/inside/src/model.rs) is the Rust type
definition shared by the build script and host. Wrap plain named records in
`koob::fields!` and fieldless enums in `koob::cases!`. These generate
the conversions and name checks. [build.rs](../../bench/inside/build.rs)
generates the Koob declarations as well, including nested records and enums.

```rust
let mut types = koob::Declarations::default();
types.add::<Source>()?;
let rules = types.source() + include_str!("rules/damage.koob");
```

The generated file goes in Cargo's OUT_DIR. No second field list to update.
Conflicting definitions of the same name fail. Both float widths become
`number` and the rule module controls precision. Arrays, tuples and raw
case numbers lack names for generation. They still work for the existing
positional interface. This approach needs the Rust definitions in a module
the build script can compile. It does not inspect arbitrary external types.

The host still names the functions and binds their signatures once with
`quick`. It chooses the reload boundary, decides whether to preserve
a snapshot and registers any engine callbacks with `Engine::give`.
The [rule](../../bench/inside/rules/damage.koob) needs no callbacks.
If the engine has a different internal layout, start by adapting only the
small subset of state that the rule needs.

## Failure and deployment

An invalid edit leaves the previous script in service. Bind and adopt
inside `reload_with` so a changed signature can also reject the candidate.
Previously bound handles keep their original version. A bounds error,
division by zero or step exhaustion returns an error through the hosted
call boundary. Rust-held roots stay live during cleanup, while moved
arguments are consumed. Effects already performed by engine callbacks
are not rolled back. Rust callback panics can be caught only in unwinding
builds. Process aborts and native faults are outside this guarantee.
Set `Script::limit` before binding. A step budget does not cap memory.

Use [the host manifest](../../bench/inside/Cargo.toml) with default
features disabled on the runtime. Enable only `build` on the build
dependency. Cargo runs the compiler on the development machine and links
the resulting C for the destination. Load with
`Script::built(koob::built!("rules"), Engine::default())?`. Reloading a
built script reports no change. Enable `live` locally for desktop editing.

The [platform test](../../tests/built/src/lib.rs) checks the borrowed
interface, a failed call followed by a successful one, and the full
expected transcript. The native build without the live compiler and
the wasm32-unknown-unknown build under wasm-bindgen and Node matched
all 59 lines. Node exercises the JavaScript guard, without a browser
window. Standalone Wasm without JavaScript aborts on a trap. See the
[platform workflow](../../.github/workflows/platforms.yml) for the Android
NDK and Apple SDK target settings.

Cargo's normal dependency trees for aarch64-linux-android and
aarch64-apple-ios contained only the host and Koob. The Wasm tree
additionally had js-sys and wasm-bindgen. The Android cross-build
stopped before compiling because no NDK was installed. No Apple SDK
was available. Phone execution remains unverified here.

## Many small calls

```rust
let tick = script.batch::<i64, i64>("tick")?;
tick.call(&inputs, &mut outputs)?;
```

A batch makes the same calls in order under one heap lock and one
failure guard. Both slices must have the same length. Each row gets a
fresh step budget. On failure the error includes the zero-based item
index and the rule error. Earlier results are complete, the failing
row may have been partially written and later outputs are untouched.
The operation holds the lock for the whole batch. Bound the batch size
when other threads need the same script.

The batch accepts only contiguous 64-bit integer and double slots in
the exact order used by the code. Name checks still apply. A batch
that needs rounding, reordering, padding or ownership changes is
rejected at binding. Use `quick` for those signatures.

For 1,024 independent increments with both input loads and output
stores included, the three loops produced identical arrays. Median
per item in a release build, seven groups of 2,000 batches each:

| Loop | Instructions | ns |
|---|---:|---:|
| Rust | 2.3 | 0.1 |
| Built quick | 396 | 30.1 |
| Built batch | 25.3 | 2.1 |
| Live quick | 412 | 30.4 |
| Live batch | 41.3 | 3.2 |

The built batch removes 94% of the quick loop's instructions, live
90%. Rust still uses about 11× fewer instructions than built and 18×
fewer than live for this tiny rule. Rust can inline the increment and
vectorize across items. The batch still dispatches each row through a
function pointer, records its index, restores its budget and checks
overflow. A single isolated call has no batching gain.
