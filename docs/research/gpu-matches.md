# Running 10,000 matches from one set of rules

Does a steady three points per turn beat a streak bonus? [The rules](../../bench/gpu/rules.koob)
give the other player 0, 0, 4 or 7 points with equal probability, plus one from the
third consecutive scoring turn onwards. A match lasts 64 turns. Its signed result
is the streak player's lead. Every match has a separate xorshift32 state, seeded
from 1 through 10,000. This is a reproducible workload, not a statistical test of the generator.

Run `cargo run --release --manifest-path bench/gpu/Cargo.toml` from the repository root.
This checks each signed 64-bit margin against an independent Rust implementation,
first serially and then with the Rayon pool. Each parallel chunk has its own
script so the script heap lock cannot serialize calls across chunks.
The Rust loop uses a four-element array. Koob uses a list literal once per match.

Pass `-- --count` for retired user instructions on Linux. One warmed serial batch
on a Ryzen 9 9950X used 16.20 million in Rust, 25.21 million built (+56%) and
29.89 million live (+84%). This includes the call into Koob for each match,
its checks and its list management. Rust can inline the entire loop. These counts
do not isolate the costs. All 10,000 margins agreed in both configurations (1
and 32 workers). Pass `-- --time` for the median of 51 warm batches. Script setup,
pool startup and comparison are outside the timer. Each result is checked.

## From the checked program to SPIR-V

The optional `compute` feature uses the normal parser, module resolution and type checker.
Only functions reachable from `runMatch(seed: int): int` need to fit. The game can call
the same `step` as the match loop. Unrelated UI and console code can stay in the project.
The benchmark crate alone needs Rayon. The compiler itself gains no dependencies.

```sh
cargo run --release --manifest-path bench/gpu/Cargo.toml -- --emit > rules.comp
glslc --target-env=vulkan1.1 rules.comp -o rules.spv
spirv-val --target-env vulkan1.1 rules.spv
cargo test --lib --no-default-features --features compute compute::tests
```

Give `--emit` a Koob path to try other rules. This is a deliberately narrow compiler
experiment. Use plain pure functions, ints, booleans, flat structs of ints, local
`const` list literals of 1–64 ints, indexing, assignments, branches and explicit returns.
One loop is allowed in the entry point, of the form `for (let i = 0; i < 64; i++)`
with a literal bound up to 4096. It cannot change the counter in its body.
Calls are limited to 16 deep. No host calls, effects, recursion or `ref`.
Pass the random state as a value. **Decimals are refused**, including `/` and implicit
conversions. Rounding and denormal handling can differ between devices. Use scaled
integers for a decision that must agree across processors.

The [Vulkan compute guide](https://docs.vulkan.org/guide/latest/compute_shaders.html)
describes dispatch and workgroups. There is one invocation per seed. Each writes a
16-byte record containing its signed 64-bit result, a failure code and a source line.
The final group checks the bound. The shader needs
[shaderInt64](https://docs.vulkan.org/spec/latest/chapters/features.html#features-shaderInt64).
Addition, subtraction and multiplication report overflow. Shifts mask the count to
six bits. Remainder uses unsigned magnitudes and restores the dividend sign because
[negative signed modulo can produce poison](https://docs.vulkan.org/spec/latest/appendices/spirvenv.html).
A bad index reports failure and never accesses memory outside the list.
