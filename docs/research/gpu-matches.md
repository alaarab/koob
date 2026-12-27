# Running 10,000 matches from one set of rules

See [longer contests and the time needed to beat Rust](gpu-next.md) for
the follow-up. The hardware timings below cover the original 64-turn rules.

**Yes, for a small pure integer step.** One Radeon AI PRO R9700 ran 10,000
matches from the same Koob file as the CPU. Every signed margin agreed bit for
bit with live Koob, built Koob and release Rust. For this question I would
**use live Koob while editing**. It took about 9 ms to load the source and
produce all the answers on one CPU thread. Preparing and running the shader
took about 421 ms. A prepared GPU pipeline won the repeated batches here.

Does a steady three points per turn beat a streak bonus? [The rules](../../bench/gpu/rules.koob)
choose from four scores (0, 0, 4 and 7) for the other player, plus one from the
third consecutive scoring turn onwards. A match lasts 64 turns. Its signed result
is the streak player's lead. Every match has a separate xorshift32 state, seeded
from 1 through 10,000. The steady player won 6,214 times, the streak player 3,642 times,
and 144 matches tied. Those counts describe this seed range only.

Run `cargo run --release --manifest-path bench/gpu/Cargo.toml` from the repository root.
This checks each signed 64-bit margin against an independent Rust implementation,
first serially and then with the Rayon pool. Each parallel chunk has its own
script so the script heap lock cannot serialize calls across chunks.
The Rust loop uses a four-element array. Koob uses a list literal once per match.

## What took the time

On 27 December 2026, with benchmark revision `9653134`, a Ryzen 9 9950X
(16 cores, 32 hardware threads) and one R9700, I ran the release binary three
times with `RAYON_NUM_THREADS=32` and `--gpu card0 --count --time`. The runs
held the shared measurement lock and ran at low priority on a busy machine.
Every timed batch was checked afterwards. Each column below is a separate
process. Warm times are medians of 51 batches in microseconds.

| 10,000 matches, µs | Run 1 | Run 2 | Run 3 |
| --- | ---: | ---: | ---: |
| Rust, one thread | 738.3 | 781.8 | 919.8 |
| Koob built, one thread | 3065.9 | 3222.8 | 3984.0 |
| Koob live, one thread | 3316.5 | 3294.5 | 3985.3 |
| Rust, 32 workers | 194.1 | 204.0 | 4922.4 |
| Koob built, 32 workers | 500.5 | 397.0 | 10772.1 |
| Koob live, 32 workers | 455.7 | 482.5 | 963.6 |
| Vulkan, submit through readback | 126.0 | 130.2 | 122.9 |

Across the three medians the GPU took 126 µs against 204 µs for parallel Rust
(1.62× throughput), 501 µs for built Koob and 483 µs live. The processor results
varied sharply in run 3 despite similar instruction counts. The lock serialized
measurements but did not reserve the cores. This does not establish an advantage
over an idle CPU. An earlier capture before adding first-batch and worker counts
gave 119 µs for Vulkan and 167 µs for parallel Rust.

| First batch, ms | Run 1 | Run 2 | Run 3 |
| --- | ---: | ---: | ---: |
| Rust, already compiled | 0.76 | 0.87 | 4.93 |
| Koob built, load and run | 3.44 | 3.64 | 6.06 |
| Koob live, source to result | 8.32 | 8.76 | 30.43 |
| Vulkan, source to result | 411.22 | 421.24 | 428.46 |

First CPU results use one script and one thread. First Vulkan results include
Koob checking, GLSL compilation, SPIR-V validation, driver and pipeline setup,
any wait for the card to settle after setup, dispatch, synchronization and readback.
Driver caches may already be warm. No first result includes Cargo compilation,
process startup or checking against the reference. Rust and built Koob need a
rebuild to change these rules. Live Koob and the GPU can take an edited file.
The GPU setup cost dominates a single question. For many questions per edit,
the useful next experiment is a reusable pipeline with different seeds and
balance parameters supplied as data. These repeats use the same seeds.

Warm CPU runs reuse the worker pool and scripts. Warm Vulkan runs reuse the pipeline,
buffer and recorded commands. They include submission, waiting for the fence,
checking error records and copying margins. They exclude checking whether the
card is free. No match state is uploaded because the invocation index supplies
the seed. A workload with large input states would need a separate measurement.

| Retired user instructions per 10,000 matches, millions | Serial | Sum over 32 chunks |
| --- | ---: | ---: |
| Rust | 16.20 | 16.22 |
| Koob built | 25.49 | 25.55 |
| Koob live | 30.17 | 30.23 |

Linux `perf_event_open` counted a separate warm batch. The parallel count sums
counters opened inside each chunk and excludes scheduling between chunks.
These are CPU instructions. There is no hardware GPU instruction count here.
Static SPIR-V size cannot answer that question.

Serial built and live Koob retired 57% and 86% more instructions than Rust and
took 4.12× and 4.24× as long by the middle warm times. At 32 workers the time
ratios were 2.45× and 2.37×. The generated C inlined the step but still called
`rt_list` for the four scores on every match and kept overflow checks inside
the loop. Both Koob paths also pay for 10,000 [quick calls](../../src/script/flat.rs)
with a heap lock and a [runtime failure handler](../../src/runtime.c). Rust
can inline its direct call and use a fixed array. The counters include all these
differences and cannot assign the gap to any one of them.

## From the checked program to SPIR-V

The optional `compute` feature uses the normal parser, module resolution and type checker.
In the original mode, only functions reachable from `runMatch(seed: int): int` need to fit. The game can call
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
Pass the random state as a value. **Decimals are refused**, including ordinary `/` and implicit
conversions. Rounding and denormal handling can differ between devices. Use
[fixed thousandths](#which-decimals-can-decide-a-match) for a decision that must agree across processors.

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
zero reported activity, under 512 MiB in use and at least 128 MiB free. These readings cannot reserve the device. The shader is vendor-independent. The hardware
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

## Which decimals can decide a match?

[Fixed](../../bench/gpu/thousandths.koob) is an ordinary Koob type with one signed
64-bit field. A raw 100 represents exactly 0.100. Add raw values, and multiply
with `Math.trunc(a.raw * b.raw / 1000)`. For example, −3 raw times 1,125 raw
gives −3 raw, rounding toward zero even for negative results. All operands,
products **before rescaling** and sums must fit a signed 64-bit integer.
If they do, the result bits are specified by integer arithmetic on both paths
with `shaderInt64`. An overflowing intermediate fails even when the final value
would fit. This costs a checked multiply and integer division per product.
It gives the same rounding decision on every tick. It cannot recover precision
lost by first converting an input to floating point.

Import the functions as in [the example](../../bench/gpu/fixed.koob).
The constructor takes **raw thousandths**. For 9.000 / 8.000 use
`divideFixed(fixed(9000), fixed(8000))`, which returns 1,125 raw.
Division scales the numerator by 1,000 before dividing and rounds toward
zero. The scaled numerator must fit and the divisor must be nonzero.
This is a library type, with no changes to ordinary Koob arithmetic.

The compute backend recognizes only the checker's integer form of
`Math.trunc(a / b)`. It guards zero and the minimum integer divided by −1
before signed division. Ordinary `/` and `number` remain outside the subset.

[Vulkan's precision rules](https://docs.vulkan.org/spec/latest/appendices/spirvenv.html#spirvenv-op-prec)
give a possible narrower contract for binary32. Start with identical finite
bits, keep intermediates finite and issue scalar adds, subtracts and multiplies
in the same order, rounding once per operation. Require round-to-nearest-even,
preservation of subnormals and signed zeros on both sides. Check
[32-bit float controls](https://docs.vulkan.org/refpages/latest/refpages/source/VkPhysicalDeviceFloatControlsProperties.html)
and emit the corresponding execution modes, `NoContraction` on each operation
and no relaxed precision or fast math. Under those conditions correctly rounded
operations and ordered comparisons can agree. The expression
`(16777216 + 1) - 16777216` gives zero at that precision, but regrouping can
give one. This would need a separate CPU binary32 path.

There is no general bit promise for Koob's binary64 `number` from those
single-precision rules. Even for binary32, division allows 2.5 units in the
last place for divisor magnitudes from 2⁻¹²⁶ to 2¹²⁶. Transcendentals have
their own tolerances. Do not depend on NaN payloads. A tolerance on the
final score cannot undo a different branch taken earlier.

## How much to trust the warning

In [Mesa 26.3.1's RADV device setup](https://gitlab.freedesktop.org/mesa/mesa/-/blob/mesa-26.3.1/src/amd/vulkan/radv_physical_device.c#L2600-2601)
the warning is issued for GFX12 and later during enumeration, before running
any shader. It can even come from a different enumerated device. It says
that implementation makes no conformance claim. It does not diagnose a
numerical fault. The original hardware run didn't record a driver build.
The R9700 appears in [Khronos submission 970](https://www.khronos.org/conformance/adopters/conformant-products/vulkan)
for AMD on Ubuntu. That does not establish coverage for this RADV stack.

Keep stderr with the selected device, API and driver versions. The runner
prints the driver's own [CTS version](https://docs.vulkan.org/refpages/latest/refpages/source/VkPhysicalDeviceDriverProperties.html)
when the extension is available. That field alone cannot establish certification.
SPIR-V validation checks the module. It cannot check driver code generation.
The original 10,000 comparisons are evidence for those inputs and that build.
For consequential results, repeat on a matching conformant stack, compare
every seed against an independent reference after driver or rule changes,
and discard a batch on any error or disagreement.

The runner now fills all records with an invalid error code **before every
submission**, inside the timer, so a missing write cannot pass by reusing
a previous answer. The earlier timings only included this fill at setup.

## Longer contests

[Contest rules](../../bench/gpu/contest.koob) model two teams trying to
score on a shared objective. Each unit rolls on each tick. A hit forces
one tick of rest. The trailing team gets an adjustable bonus on its hit
threshold. Four words hold the individual cooldowns. This exercises
persistent per-unit state and dependent decisions without positions,
pathfinding, pairwise interactions or uploads of initial worlds.

`--emit-contest` emits the separate four-int entry point. The five 32-bit
push constants are the seed offset, number of matches, ticks, units and
bonus. Only the original tick and unit parameter slots can bound the two
loops. The compiler rejects changes to them or their counters. The shader
rejects more than 20,000 ticks or 200 units before entering either loop.
The original one-argument shader still has its single 4,096-iteration limit.

With the release binary above, run a CPU comparison or a series on software
Vulkan. Each group of four arguments gives matches, ticks, units and bonus.
The last example also checks a second slice with a different seed offset.

```sh
RAYON_NUM_THREADS=32 "$bin" --contest 10000 2000 20 8
VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json "$bin" --gpu cpu \
  --contest 10000 2000 20 8 --contest 10003 20 200 0
```

A series keeps one pipeline and one 160,000-byte buffer while changing
parameters and recording commands. By default each submission processes at most
10,000 seeds and 400 million unit visits, then waits for its fence. A fresh
idle check precedes each submission. To study the cost of small submissions,
`--slice N` overrides the work budget with a limit of N seeds (1 to 10,000).
A wider slice can keep a device busy for much longer between idle checks.
Start on the software driver. The runner reports the number of submissions.

By default each case starts at seed one and
runs twice. Put `--offset N` before the first `--contest` to start at seed
N + 1 in each case. For example, two 5,000-match processes with offsets
0 and 5,000 cover seeds 1 through 10,000. This repeats setup, so do not
add those timings to approximate a single process. Use `--first-only` for expensive cases to run once
on each path and still compare every seed. The first Vulkan time includes setup, the rest reuse it.
Use the elapsed times **including waits** when deciding where to run.
The dispatch sum includes recording, output invalidation, submission,
synchronization and readback. Reference comparisons are outside both.
The Rust reference uses an array of booleans and unsigned 32-bit random state.
Each CPU case starts with an existing Rayon pool, loads independent scripts
in parallel, then reuses them on its second run.

## Shorter startup

```sh
cargo build --release --manifest-path bench/gpu/Cargo.toml --features prepare
```

With `prepare`, Cargo runs the same `glslc` and `spirv-val` commands on
the bundled shaders and embeds the results. This adds work to a build
and requires both tools there. At runtime Koob still loads, checks and
emits the current source. Only an exact match on the **whole generated
GLSL** can use embedded SPIR-V. This also covers changes to imports and
the line numbers used for errors. A miss or a normal build compiles and
validates while initializing the device. No writable shader cache is trusted.
The runner reports which path it took, the two potentially overlapping
durations and the cost of pipeline and buffer creation.

Three consecutive release processes per mode, prepared first, on Mesa
26.3.1 **software Vulkan** with four llvmpipe and four Rayon workers.
These are the original tiny rules with per-submit output clearing.
Times include setup through first readback, exclude the build and CPU
verification and come from a shared machine.

| ms | Run 1 | Run 2 | Run 3 | Median |
| --- | ---: | ---: | ---: | ---: |
| Embedded, source to readback | 103.40 | 45.81 | 31.23 | 45.81 |
| Compile at runtime, source to readback | 159.48 | 126.48 | 126.22 | 126.48 |
| Of which compile and validate | 153.92 | 123.18 | 120.75 | 123.18 |
| Live Koob serial, same three runtime-compile runs | 30.75 | 14.15 | 11.84 | 14.15 |

This moves compilation off the first-answer path for unchanged rules.
It does not measure a new R9700 first result. In particular **do not
subtract 80.67 ms from 421 ms**. The old run included an unmetered
hardware idle wait and used a different driver. For a single small edit,
live Koob still looks preferable. To vary a balance value, send several
`--contest` cases together so later ones need no new pipeline.

### Editing score tables

Use `"$bin" --gpu cpu --edits first.koob second.koob third.koob` with the
software driver selected. Give it consecutive versions of one-argument
rules. Koob reads and checks each file. It moves up to sixteen integer
literal list entries into 128 bytes of push constants. More entries and
nonliteral expressions stay in the shader. An identical generated shader
reuses the device and pipeline. A different one triggers fresh setup.
Ordinary `--rules` still specializes all constants. The tradeoff is a
possible loss of constant folding in exchange for quicker balance changes.

In two runs of [the edit check](../../bench/gpu/check.py) on llvmpipe,
the rule `[0, 4][seed & 1] - 3` took 147.32 and 131.54 ms on a new
pipeline. Changing 4 to 2 took 1.18 and 4.01 ms through readback and
changed 5,000 wins to zero. Changing the subtracted 3 to 1 required a
new pipeline and took 122.16 and 139.25 ms. These are individual samples
for a two-item table, including rechecking source and excluding the
subsequent live comparison of all 10,000 margins. With the prepared
original 64-turn rules, two identical inputs took 38.97 then 1.56 ms
in one process. Only the first experiment changes the answer.
