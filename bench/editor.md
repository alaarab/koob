# Time from typing to an answer

Run these from the repository root on a release build.

```sh
cargo build --locked --release
python3 bench/editor.py target/release/koob 20
python3 bench/editor.py target/release/koob 20 --shared
```

The client talks to `koob editor` through pipes. Times include JSON and the round trip.
An edit replaces an entire 1,000-line document. Its time includes the 5 ms typing delay
and ends at the diagnostic, including an empty list when the error clears. Quick Fix
measures the following request for the proposed edit. The client checks the answers.
Times exclude drawing the editor UI.

Each generated project has one test, one record type and functions in files of 1,000
lines each. The edited function calls another file in the two larger projects. Each
round misspells that call, changes an argument to make the test fail, then restores
the passing program. The failing inputs vary so a saved success cannot answer them.
With `--shared`, every other file also calls the same unchanged function in the edited
file. Both shapes use a single namespace.

## Measurements

Linux release build at `bc43860` on a shared machine. All times are milliseconds.
Each cell below gives the 95th percentile over 20 rounds after the initial check.

| Operation | 1,000 lines | 20,000 | 200,000 | 1,000 shared | 20,000 shared | 200,000 shared |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Definition | 0.22 | 0.19 | 0.20 | 0.12 | 0.18 | 0.15 |
| Hover | 0.08 | 0.12 | 0.12 | 0.06 | 0.15 | 0.08 |
| References | 0.06 | 0.08 | 0.18 | 0.05 | 0.10 | 0.12 |
| Rename | 0.06 | 0.07 | 0.15 | 0.05 | 0.06 | 0.08 |
| Test inlay | 0.10 | 0.04 | 0.07 | 0.04 | 0.04 | 0.09 |
| Typo to diagnostic | 8.62 | 9.42 | 26.38 | 8.73 | 13.88 | 19.78 |
| Quick Fix | 0.23 | 0.26 | 0.47 | 0.12 | 0.74 | 0.15 |
| Edit to failed test | 9.14 | 9.57 | 18.02 | 8.75 | 14.34 | 15.56 |
| Restore to cleared diagnostic | 10.07 | 9.37 | 15.68 | 9.32 | 13.10 | 15.73 |

The first two requests have **one sample each**, measured from opening the document
after the language server handshake. The second time includes the first jump.

| From open | 1,000 lines | 20,000 | 200,000 | 1,000 shared | 20,000 shared | 200,000 shared |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| First definition | 3.5 | 4.2 | 9.9 | 10.5 | 11.6 | 25.3 |
| Full check and test result | 3.6 | 35.5 | 246.4 | 11.5 | 58.0 | 288.8 |

The 1,000-line cases have only one file. Their timings show how much two runs of
the same work can vary. The initial full check can exceed 50 ms. An immediate
jump to a simple definition can get ahead of that check by looking for the name
with the lexer, parsing the candidate files and leaving the full check pending.

After the first check the editor keeps every file with tests, constants or types,
and follows dependencies of the edit. An unchanged function that mentions no other
project declaration can keep its callers out of the check. At 200,000 lines, with the
shared function, the slowest of the three edit p95s was 142.02 ms before this change.
Changing the shared function itself can still require checking all its callers.
New declarations, imports, pages and generic functions can also require a full check.
An individual test can run for up to 500 ms before the editor stops it.

## The first game

The default benchmark also runs `koob new` in 20 empty directories with redirected
input and output. This includes process startup, writing the game, running both
tests, playing two moves and exiting. Each iteration then opens the generated
program in a fresh editor, changes the move counter and undoes the edit.

| Operation | Median | p95 |
| --- | ---: | ---: |
| Create, test and run | 10.63 | 28.20 |
| Open to two test results | 3.55 | 14.18 |
| Edit to failed test | 7.86 | 14.82 |
| Restore to cleared diagnostic | 6.06 | 8.31 |
