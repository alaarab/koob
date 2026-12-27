# Checking the branches together

On 27 December 2026 the trial started with version-0.1.5 at 41c3b27. The other
tips were fast-0.1.6 at 3fa0cb0, profile-loops at 8eca104, late-orders at
c2f9390, wider-structs at 3a8c052, state-0.1.6 at cee9168 and right-results at
2f8f5d0. The trial tree stays local.

## Where the changes meet

I checked all 21 pairs with `git merge-tree --write-tree`. Six pairs had
text conflicts. The base already contained the changes from profile-loops
and wider-structs, so it repeated their conflicts.

| Pair | Files | What to keep |
| --- | --- | --- |
| State with profile or base | CHANGELOG.md | Both entries under Unreleased |
| Results with profile or base | src/ir.rs, src/jit.rs, tests/runtime.c | Keep the instruction origins and the current line alongside the host table. Pass the call site to Given. Run the profile hooks around Lower::with_host. Keep the Linux affinity check and the memory fixtures in main(argc, argv). |
| Results with wider or base | src/script/flat.rs, tests/errors.txt | Use the variable width conversion buffer for raw enum checks too. Keep both groups of errors, separated by `---`. |
| Results with fast | tests/lists.koob, tests/numbers.koob | Close each test separately. Git places the last closing brace outside the conflict. |

A clean pair here means Git could combine the text. It says nothing about
whether the resulting program works. The all-branch build exposed a second
dependency in `Version::check_cases`. Keeping the wide conversion helper
and the enum error message still leaves a reference to the removed constant
`MOST` at the allocation site.

## A valid write that panicked

Keeping `MOST = 64` to get the trial building makes a valid Rust call
panic. A list item with 64 integers followed by a two-case enum needs
65 slots. Writing case 1 through `Value::write` panicked before the first
item was checked, with “range end index 65 out of range for slice of
length 64”. The test is `raw_case_after_sixty_four_fields` in
`tests/fields.rs`.

In the local trial I removed `MOST` and wrapped the validation loop and
its final `Ok(())` in `with_slots::<64, _>(kinds.len(), |slots| { … })`.
That keeps the small buffer on the stack and allocates once per wide
column. All 32 release tests in fields, border, reload and save passed,
including rejection of invalid case numbers. The change belongs where
the two branches meet. The regression test also works with the original
wide-row API.

## Reproducing one program

Run `python3 tests/fuzz_torture.py target/release/koob 271241 1` with Node
installed. Each seed stands alone. The last argument counts consecutive
seeds. A failing check prints its seed and source.

The first 63 programs (271241 through 271303) and the two from the test
runner (411772 and 411773) agreed. Each updates lists inside maps inside a
list, changes one field of a deeply wrapped wide record while keeping the
old record, and builds a recursive tree through map entries. Python
computes the expected text. The unoptimized and optimized live program
and the executable must print it. The WebAssembly check compares the
initial state's hash in Node with the native hash. That last comparison
is subject to hash collisions.

The separate Chromium checks used a headless browser with GPU rendering
disabled. All four passed, including reload, seeking to an earlier state
and replaying the same input without a browser.

## Recursive range queries

The programs in [bench/torture](../../bench/torture) sum the positions
inside a moving interval in a sorted list of 4,095 positions. Both visit
the midpoint and descend only into halves that can contain another hit.
Rust takes borrowed subslices. Koob passes the list and two bounds to
avoid copying. Both use signed 64-bit positions and totals. Rust was
compiled with `rustc -C opt-level=3`. Koob used a release compiler on the
first trial above, with the wide write correction and `MAX_CORES=1`.

Each run checked the complete answer against Python using two binary
searches and a prefix sum. The sums were 1,201,620,579 for 10,000 queries
and 121,905,159,936 for 1,010,000. The table subtracts the smaller run's
median from the larger one's to separate repeated work from startup.
Linux counted retired user instructions from exec, including child
threads, in three runs per size. Seven separate runs per size measured
elapsed time under the capture lock. The order rotated.

| Per million extra queries | Instructions | Relative to Rust | Elapsed |
| --- | ---: | ---: | ---: |
| Rust | 973,928,892 | 1.00× | 94.5 ms |
| Koob built | 1,371,791,164 | 1.41× | 94.1 ms |
| Koob live | 1,812,020,921 | 1.86× | 119.2 ms |

The long runs varied from 80 to 196 ms in Rust, 86 to 150 ms built and
98 to 233 ms live. The elapsed samples overlap too much to claim a win.
The instruction gap repeated. The built Koob function has two recursive
call sites, a bounds check and overflow branches on midpoint and sum
arithmetic. Release Rust turns the right descent into a loop and indexes
the midpoint without a bounds branch. The checks protect programs that
use other inputs. A useful optimization would have to prove the bounds
or preserve the failure. I did not isolate the extra live instructions.
This measures one kind of query and excludes time to edit or compile.

## Large texts and numeric boundaries

Seeds 271304 through 271343 added UTF-8 slices and searches in long
repetitions, signed division near both integer limits, clamping large
floats and reading subnormals. The next 80 seeds, 271344 through 271423,
also ran an update that checks the complete expected text inside
WebAssembly. All passed. The generator now checks the full text before
comparing hashes, so two different strings with the same hash would fail
the check too.

## Checking the later tips together

The second pass kept the base at 41c3b27 and checked fast 4bda8dd,
profile 3d4d952, late 171009e, wider 3a8c052, state cc76845 and results
93e16a3. Ten of the 21 pairs had text conflicts. This table includes
the overlaps from the first pass that were still present.

| Pair | Conflicting files |
| --- | --- |
| Base and profile | src/cgen.rs |
| Base and state | CHANGELOG.md |
| Base and results | CHANGELOG.md, src/ir.rs, src/jit.rs, src/script/flat.rs, tests/errors.txt, tests/runtime.c |
| Fast and results | src/script.rs, tests/lists.koob, tests/numbers.koob |
| Profile and wider | src/cgen.rs |
| Profile and state | CHANGELOG.md |
| Profile and results | src/ir.rs, src/jit.rs, tests/runtime.c |
| Late and results | CHANGELOG.md |
| Wider and results | src/script/flat.rs, tests/errors.txt |
| State and results | tests/run.py |

The C generator needs both the packed loop and constant choice fields,
with source locations in the loop patterns. The Rust argument conversion
needs the borrowed values from the call changes and the allocation check
after making a text. The test runner needs both save and no_memory.

Two failures on an early join pointed to the same fault. In seed 412028,
program 8 spent most of its time in a sort inside the loop on lines 8–14,
but the profile charged some writes to unrelated lines. The fixed test
`sort_writes_belong_to_the_call_line` caught it too. Commit db088e4
attributes the generated statements to the comparison. The seed passed
again. This was a source attribution error. I did not establish that it
required a particular pair of branches.

## An impossible case from a callback

A Rust function returning `UncheckedCase(200)` could send a two-case
enum down the last arm of this match.

```ts
enum Side { Left, Right }
declare function side(n: int): Side { return Side.Left }
function choose(n: int): int uses Engine {
  return match (side(n)) { Left => 11, Right => 22 }
}
```

Before the fix the live call returned 22. A built function returning
the result directly passed 200 back to Rust. Binding had checked the
shape of the Rust return value, but the actual case number only exists
once the callback has run. The fix checks raw numbers there, before the
caller can read them. The error points to the call on line 4.

A record containing either a two-case or a three-case payload checks the
same slot against different limits. A case without a payload ignores it.
Reloading the code can also change the limit. Each function handle keeps
the type information for its own version. A callback returning named
cases needs no extra walk. This uses the return types already in the
built program and adds no fields to its file format.

All seven tips were in 79544c2. With the callback check in 21a5a52 the
Linux run of `python3 tests/run.py 6` passed all 139 checks, including
reload, threads, replay and profiles. The built Rust checks also passed in
Node and headless Chromium. Seeds 340000–340055 passed the differential
test. With `PLAYWRIGHT` set to the package folder, the generator now also
opens the emitted HTML in Chromium, advances one frame and compares the
printed text and hash with the live result. Seeds 350500–350523 passed
that check with GPU rendering disabled.

## Cost of checking a callback

The safety check exposed a small but repeated cost. To measure it, start
with `x = 17` and take one step per turn. The Rust function returns
`Side::Left` if `x & 65536 == 0`, otherwise `Side::Right`. Each result
determines the next input, so the turns have to run in order.

```ts
enum Side { Left, Right }
declare function turn(x: int): Side { return (x & 65536) == 0 ? Side.Left : Side.Right }
function walk(n: int): int uses Engine {
  let x = 17
  for (let i = 0; i < n; i++) {
    const step = match (turn(x)) { Left => 3, Right => 97 }
    x = (x * 48271 + step) % 2147483647
  }
  return x
}
```

Rust registered either `turn` returning the named enum or
`|x: i64| UncheckedCase(turn(x) as u8)`. Koob ran one
`quick::<i64, i64>("walk")` call for the entire loop. The Rust comparison
called the same `turn` directly in a `for` loop over signed 64-bit values.
All five modes used a release build. Every result matched Python,
1,204,341,820 after 10,000 turns and 999,306,282 after 1,010,000.

| Mode | Original check, instructions per turn | Single-slot check, instructions per turn | Relative to Rust | Elapsed per extra million turns |
| --- | ---: | ---: | ---: | ---: |
| Rust | 15.0 | 15.0 | 1.00× | 3.22 ms |
| Built, named | 118.0 | 117.0 | 7.80× | 7.56 ms |
| Built, raw | 178.0 | 127.0 | 8.47× | 7.50 ms |
| Live, named | 129.4 | 128.5 | 8.57× | 14.87 ms |
| Live, raw | 189.4 | 138.5 | 9.23× | 14.49 ms |

The measurements used the same local join with the loop pattern
correction. Each column subtracts the short run's median from the long
run's. Counts use five runs per size and elapsed times use ten per size,
in rotating order under the capture lock. The times are for the final
check. The spreads overlap for named and raw returns.

The original check walked the enum description on every call. In one
slot the only question is whether the number is below the case count.
Binding the count once saved about 51 instructions per raw turn. An
intermediate implementation added three instructions to the common
named path. An explicit byte tag let the compiler branch directly on
whether the callback needs a check. Returns with multiple slots still
check the active case recursively.

The tiny Rust rule can inline into the Rust loop. Koob still crosses
the callback boundary every turn, passing slots to a dynamic Rust
function and checking for failure on return. That makes a large
difference for a rule this small. Keeping a whole loop on one side
would reduce calls, but moving the rule to Rust would also take it out
of live editing. These measurements cover execution only.

## Further integration checks

* Combining the conditional counter scan in 1f7cab8 with loop locations
  from 28107b8 failed to compile in `src/cores.rs`. Matching
  `Inst::Loop(x, _)` lets the scan visit the body while leaving the
  source location alone. After this change 183 generated worker programs
  agreed with serial execution and 130 generated profiles passed.
* The typed missing-field message met a fixture expecting only the field
  name. Requiring the complete message including `y: int` passed all
  218 diagnostic programs.
* The browser job selected tests containing `page` or `changing a game`.
  Neither included the nested-value check. Including `web pages` in its
  name took the page filter from seven to eight passing checks. The
  output now says when Chromium actually ran.
* AddressSanitizer found no error in 6,000 changes, with the same results
  after 44 live reloads. The local ThreadSanitizer aborted in its own
  `siglongjmp` handler with both the CI seed and seed 352000. The same
  internal check failed with Clang 23.1.5 and glibc 2.44 in a C-only
  program calling `sigsetjmp` and `siglongjmp` on one thread at depth
  zero. That run cannot establish whether there is a data race.
