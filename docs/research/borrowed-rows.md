# Reading a Rust slice during a rule call

A Rust simulation can move a targeting decision into one editable file.
Rust lends the rule its own records and one window of neighbour indices
per decision. It gets an integer back for each window. Editing the rule
doesn't require changing the Rust loop.

## Try a wave

From the repository root, with the usual Cargo target directory, run

```sh
cargo build --release --manifest-path bench/inside/Cargo.toml --features live --example targets
runner=bench/inside/target/release/examples/targets
"$runner" --seed 7 --ticks 100 --record wave.txt
"$runner" --replay wave.txt --watch
```

Edit [pick.koob](../../bench/inside/rules/pick.koob) and save. Try reversing
the team check. The runner prints the first different tick, unit, expected
target and actual target, all numbered from zero. Fix the rule and save
again, even after a compile error. Ctrl-C stops the watcher. Each edit
starts from the original seed. The watcher checks the file every 10 ms.

* `--watch --seed 7` gets its expected answers from the Rust rule in memory.
* `--check` runs once. A mismatch or a compile error returns a failure status.
* `--rule=path/to/file.koob` loads another file with the same signature.
* `--built --replay wave.txt` checks the rule linked at build time. Rebuild
  after a change. Omit the `live` feature for a host without the compiler.
* With no arguments the example measures both transfer paths and Rust.

[The runner](../../bench/inside/src/replay.rs) uses only the Rust standard
library. Supply a constructor from a seed, a reference tick, a rule loader
and a candidate tick. Both ticks return an array of integer decisions.
A recording contains the seed and one row of expected decisions per tick.
The host must reproduce inputs and movement from the seed. A host with
external inputs can replay those in its own tick function. Recording
creates a new file and refuses to overwrite an existing one.

## Bind a rule

Use the [host manifest](../../bench/inside/Cargo.toml) as a template. The
derive lives in the checkout. Add `rows = { package = "koob-derive", path = "../../derive" }`
to both Cargo dependency sections, adjusting the path to the checkout.
Share one Rust module between the host and its build script.

```rust
#[derive(rows::Row)]
pub struct Unit {
    pub id: i64,
    pub team: i64,
    pub x: f64,
    pub y: f64,
    pub health: f64,
    #[row(skip)]
    pub velocity: f64,
}
```

Both compilers add the type declaration to the end of the single rule
file, preserving its line numbers. `Declarations::row::<Unit>()` also
makes that declaration available to other tools. The [build script](../../bench/inside/build.rs)
calls `koob::build::rows_for::<Unit, 12>("pick", "rules/pick.koob")?`.
The rule has the signature

```ts
function pick(units: Unit[], near: int[], i: int): int
```

Bind once outside the tick loop. Use a fresh handle when a live edit passes.

```rust
let pick = koob::RowRule::<Unit>::load_for::<12>("rules/pick.koob", "pick")?;
// For a built host use this binding in its place.
// let pick = koob::built_rows!("pick", Unit)?;
pick.call(&units, &neighbours, &mut targets)?;
```

`neighbours` is a slice of `[i64; 12]`. The rule for window `i` sees all
units, that window, and `i`. The number of outputs must match the number
of windows. `pick.one(&units, &indices, i)` takes any length. The width in
`rows_for` and `load_for` is a compilation hint. Other widths use a checked
loop. Use `build::rows::<Unit>` and `RowRule::<Unit>::load` without a hint.

## What keeps the borrow local

* The derive gets field types from the Rust compiler and offsets from
  `offset_of!`. Ordinary aligned structs can have padding and skipped fields
  of any type. Exposed fields must be `i64`, `bool`, `f32` or `f64`. With
  `FLOAT_BITS = 32` expose only `f32` for decimals. The built binding checks
  names, scalar kinds, stride and every offset at compile time. A different
  target layout fails compilation.
* Use a trusted, self-contained, effect-free rule. It can read lengths,
  index either slice and iterate. It can pass scalar values or the contents
  of an individual record to helpers. Passing on a slice, keeping it in
  another value, using `ref`, mutating a slice or recursively entering the
  rule fails compilation. Use `Script::quick` for ordinary owned lists.
* The compiler checks the uses of addresses before optimization and again
  before emission. Even a list access previously considered in range becomes
  a checked borrowed access. A negative index or an index at the length
  fails before computing an address. The native call guard holds the two
  slice addresses on its stack. The rule handle holds neither.
* `pick.limit` counts steps separately per window. The fast loop runs only
  with sufficient budget. With a smaller budget, step checks stay in order
  with index errors. Failure identifies the first failed window. Only the
  earlier answers are complete. Discard the batch on failure and retry
  with fresh inputs. A step limit does not cap memory.

## Whole tick measurements

[The host](../../bench/inside/examples/targets.rs) moves 200 units, sorts
the lane, chooses 12 neighbours each, selects targets and applies damage.
The packed path fills 12 records per unit and makes 200 quick calls. The
borrowed path reads the host's records in place in one batch. Each path
checks every target against Rust over 1,000 ticks before timing.

Linux x86-64 release at `a186612`, one logical CPU, shared machine. Five
process runs, each taking medians of seven 1,000-tick samples in rotating
order. Each column below is a separate median across runs. The ratio pairs
each elapsed time with Rust in the same process. Linux counters measure
retired user instructions and thread CPU time. The benchmark prints elapsed
time even when the other counters are unavailable.

| Path | Elapsed ns/tick | CPU ns/tick | Instructions/tick | Paired elapsed / Rust |
|---|---:|---:|---:|---:|
| Rust | 8,819 | 8,798 | 106,412 | 1.000 |
| Live packed | 19,608 | 19,577 | 309,965 | 2.318 |
| Built packed | 19,452 | 19,409 | 291,070 | 2.206 |
| Live borrowed | 8,077 | 8,061 | 109,938 | 0.935 |
| Built borrowed | 7,912 | 7,901 | 107,607 | 0.922 |

Borrowed elapsed ratios ranged from 0.907 to 0.966 live and 0.897 to
1.034 built. Both used slightly more instructions than Rust. The width
hint lets a small loop run straight through. The live entry also avoids
a second call frame. The compiler delays individual field loads until
the branch that needs them. The team check can skip positions and health.

For a warm edit check at `509e050`, touching the rule and checking 100
ticks in the watcher took a median 3.81 ms from file timestamp to answer
over five saves. Polling adds up to one interval before scheduling delays.
The same host took 1.884 s through Cargo after touching the built rule and
1.742 s after touching the Rust example, medians of three. These were
timestamp changes with identical contents. Both Cargo runs rebuilt parts
of the same example and checked the built result against Rust. Live editing
avoids the link step. The built path can ship without the compiler.

## Investigating a slower built call

Elapsed time can reverse the order. In one of the five runs, built took
9,304 ns per tick against 8,685 ns live. Thread CPU time in that same
run was 8,420 ns built and 8,672 ns live. Time off CPU more than accounted
for the elapsed difference. The clocks and instructions are independent
medians, so timing noise matters.

The older [slice transfer benchmark](inside-rust.md) always ran built
first. To check that effect, try

```sh
cargo run --release --manifest-path bench/inside/Cargo.toml --features live -- --live-first
cargo run --release --manifest-path bench/inside/Cargo.toml --features live -- --transfer
```

For a 200 KiB copy and one read, built first took 1,799 ns against
1,555 ns live. Reversing the order gave 2,101 ns live against 1,550 ns
built. The paired transfer control uses one Rust allocation, warms both
heaps and alternates order. At the original offset those medians were
1,926–1,934 ns built and 1,944–1,951 ns live. With 12 input rows the
control retired 755 instructions built and 775 live. The old paths both
allocate and copy before entering the rule. A comparison that changes
input storage, measurement order or scheduling can hide the difference
in the rule itself. These results cover this example only.

## Verification

`python3 tests/run.py 6 "borrowed rows"` runs Rust compile failures, live
rule rejections, bounds, recovery, concurrent calls, recording and replay.
For the native sanitizer check on Linux, from the repository root, run

```sh
CHECKED=1 CC="$PWD/tests/built/asan.sh" RUSTC_BOOTSTRAP=1 \
RUSTFLAGS="-Zsanitizer=address -Cdebuginfo=1" CARGO_PROFILE_RELEASE_OPT_LEVEL=1 \
cargo test --release --manifest-path bench/inside/Cargo.toml --features live \
  --example targets --target "$(rustc -vV | sed -n 's/^host: //p')" --target-dir target/asan \
  --config 'profile.release.package.cranelift-codegen.opt-level=0' \
  --config 'profile.release.package.cranelift-codegen.codegen-units=256'
```

AddressSanitizer instruments Rust, the C runtime and the generated C.
Cranelift's emitted machine code runs the same bounds tests in that
process but has no sanitizer instrumentation of its own.
On Linux, a separate test places each end of both slices against an
inaccessible page. Each backend must report an ordinary index error for
a read one item before or after a slice.
