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

## Run without a window

Build once with `cargo build --release --manifest-path bench/gpu/Cargo.toml`.
In the following commands, set `bin=bench/gpu/target/release/gpu-matches` or use
`bin="$CARGO_TARGET_DIR/release/gpu-matches"` if you set a target directory.
Install a Vulkan 1.1 driver and loader, `glslc` and `spirv-val`.

```sh
# Mesa software Vulkan, including arithmetic and refusal cases
VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json python3 bench/gpu/check.py "$bin"

# On Linux with an idle AMD card, after checking its use
"$bin" --gpu card0
"$bin" --gpu card0 --rules bench/gpu/rules.koob
```

The first hardware command compares the public example to release Rust and live and built Koob.
The second accepts a different file or folder. Edit a rule and rerun that command without
rebuilding Rust. It checks every result against live Koob. A positive margin counts as
a win for the streak player. Make sure the source stays unchanged while measuring.

Hardware selection matches the DRM device by
[PCI address](https://docs.vulkan.org/refpages/latest/refpages/source/VkPhysicalDevicePCIBusInfoPropertiesEXT.html).
Identical cards can appear in a different Vulkan order. There is no automatic fallback.
The Linux guard checks AMD's busy and VRAM counters before each dispatch. It requires
zero reported activity, under 512 MiB in use and at least 128 MiB free. This is an
admission check, not a reservation. The shader is vendor-independent. The hardware
guard currently requires those Linux counters.

The test submits 157 groups of 64 and ignores 48 excess invocations. The output fits
in 160,000 bytes. A [compute-to-host barrier and fence](https://docs.vulkan.org/guide/latest/synchronization_examples.html#_cpu_read_back_of_data_written_by_a_compute_shader)
make the writes available before the host reads coherent mapped memory. A device without
compatible memory, a compute queue or 64-bit shader integers cannot run this test.

All 10,000 margins matched on Mesa software Vulkan and on one AMD Radeon AI PRO
R9700 (RADV GFX1201). The hardware driver printed a warning that this implementation
was for testing and did not claim conformance. The software run also checked signed
remainder, shifts, short-circuiting, overflow, division by zero in remainder and
bad indices. A busy sample after setup stopped the first hardware attempt. The runner
now waits up to four 100 ms intervals for a fresh zero before refusing.
