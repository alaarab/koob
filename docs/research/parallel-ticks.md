# Independent ticks

A list of seeds is a useful unit of work. The program can finish a match for
each seed, keep the scores in order and start another round from those scores.
There is no pool, lock or thread count in the program.

```ts
function tournament(seeds: int[]): int[] {
  let results: int[] = []
  for (const seed of seeds) results.push((seed * 31 + fight(seed)) & 0x7fffffff)
  return results
}
```

## What changed

* A list traversal advances its hidden index at the end of the body and on
  `continue`. The compiler already understood this form for indexed loops.
  It can reserve the output once, then assign a distinct slot to each match.
  A nonempty prefix stays in front. A conditional push still runs in order.
* When both arms write a unit, the optimizer can detach a list from a saved
  copy once, on entry to a nonempty loop. The two branches may change
  different fields. The loop still has to pass the independence check.
* The existing runtime samples the first rounds, then hands out contiguous
  pieces to a persistent pool if the remaining work warrants it. Each piece
  has its own registers. If several pieces fail, the earliest wins. Checked
  integer sums can replay serially, so a loop with stores and an unproven
  sum stays serial. A floating-point sum stays in source order.

This applies to native `run` and standalone `build`. Rust-hosted script
entry points and web builds use a different path. Calls that allocate lists,
change reference counts, draw randomness from shared state or do I/O still
prevent sharing. Work inside one match can depend on its earlier ticks.
Different matches must be independent.

## Reproduce on Linux

Use an unused build directory in `CARGO_TARGET_DIR`. The Rust target below
matches the x86-64 instruction set used for standalone builds on this machine.

```sh
D=$CARGO_TARGET_DIR
cargo build --release --locked -j4
"$D/release/koob" build bench/ticks/main.koob -o "$D/ticks"
RUSTFLAGS=-Ctarget-cpu=x86-64-v2 cargo build --release --locked -j4 \
  --manifest-path bench/ticks/Cargo.toml --target-dir "$D/rs"
python3 bench/ticks/measure.py "$D" 1 4 8 16 32
```

The driver runs live and built Koob, release Rust with Rayon, and ordinary
release Rust at one thread. It sets both worker limits and CPU affinity,
using physical cores before siblings. It checks hashes of the complete
ordered output, including every field and all bits of each positive finite
number. There are no zeros of either sign in the floating-point inputs or
results. A hash comparison can miss a collision.

Each program warms up once, times the steps inside the process, then hashes.
The driver rotates the order of implementations. It reports median time per
step and the minimum and maximum. On Linux it uses the hardware instructions
counter in user mode, inherited by all threads. Subtracting a run with half
the steps removes most startup, compilation, initialization and hashing work.
The difference still includes scheduling and spinning. The one-thread
count best isolates generated code. Multiple threads can retire more
instructions while taking less time.
