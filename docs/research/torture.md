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
