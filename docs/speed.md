# Speed

`bench/claims.py` writes the tables between marks from [the results](../bench/languages/results.md), and a test fails if one differs. How they were measured stands in
[`bench/languages`](../bench/languages/README.md).

## After an edit

From saving one line to the answer of the tests, in the same generated project of 39,000 to 42,000 lines with 2,100 tests. The tests are tiny, so this is about
compiling. `koob watch` keeps running. The others start anew each time, and so can Koob:

<!-- numbers edits -->
| | Koob `watch`, keeps running | Koob, started anew | Rust in 12 packages | Rust in one package | Blood |
|---|---|---|---|---|---|
| One test reaches the edit | **10 ms** | 36 ms | 178 ms | 694 ms | 221 ms |
| Many tests reach it | **61 ms** | 87 ms | 345 ms | 704 ms | 710 ms |
<!-- /numbers -->

<!-- numbers edits-command -->Intel Core i7-12700K, 2027-01-02, 8 cores for each language, Koob 0.1.11 at a6355c4, Rust 1.100.0, Blood 0.0.30, medians of 5 runs, `bench/languages/run.py edits`<!-- /numbers -->.

Testing again without any change takes <!-- numbers edits-unchanged -->30 ms, in Rust 59 and in Blood 5<!-- /numbers --> ms.

## Optimized builds

Of the same project. **Rust in 12 packages is faster than Koob in every one of these.** Rust can also be told to keep
what didn't change, with `CARGO_INCREMENTAL=1`, which isn't measured here. `python3 bench/rebuild.py target/release/koob` does that with another project.

<!-- numbers builds -->
| milliseconds | Koob | Rust | Rust, 12 packages | Blood | Koob / fastest Rust |
|---|---|---|---|---|---|
| everything | 1,367 | 1,474 | 1,019 | 1,636 | 1.34 |
| one number changed | 624 | 1,484 | 448 | 371 | 1.39 |
| nothing changed | 237 | 10.7 | 11.9 | 5.1 | 22.21 |
<!-- /numbers -->

<!-- numbers builds-command -->Intel Core i7-12700K, 2027-01-02, 8 cores for each language, Koob 0.1.11 at a6355c4, Rust 1.100.0, Blood 0.0.30, medians of 5 runs, `bench/languages/run.py sizes`<!-- /numbers -->.

The size of the executables. Blood is ahead in the large one:

<!-- numbers sizes -->
| KiB | Koob | Rust | Blood |
|---|---|---|---|
| a program that says hello | 17 | 4,387 | 104 |
| a program that says hello, stripped | 14 | 329 | 104 |
| the 19 programs | 130 | 986 | 524 |
| the 19 programs, stripped | 120 | 683 | 524 |
| the project of 2,000 functions | 726 | 860 | 452 |
| the project of 2,000 functions, stripped | 703 | 714 | 452 |
<!-- /numbers -->

## Running time

19 small programs, which give the same results in every language. Koob checks every integer for overflow, as Blood does, so there is also Rust that does. The last column divides by the fastest Rust of the row.

With one core each:

<!-- numbers one-core-all -->
| milliseconds | Koob | Rust | Rust, checked | Blood | Koob / fastest Rust |
|---|---|---|---|---|---|
| gravity | 33 | 32 | 32 | 32 | 1.03 |
| matrix | 10.7 | 10.7 | 10.7 | 11.7 | 1.01 |
| primes | 10.9 | 10.3 | 12.4 | 11.5 | 1.06 |
| sparks | 25 | 28 | 27 | 28 | 0.90 |
| fractal | 60 | 57 | 57 | 58 | 1.05 |
| maze | 34 | 39 | 44 | 56 | 0.88 |
| life | 38 | 30 | 33 | 32 | 1.24 |
| words | 25 | 10.8 | 11.2 | 9.9 | 2.28 |
| sort | 30 | 25 | 25 | 59 | 1.24 |
| shapes | 13.1 | 13.4 | 13.3 | 13.5 | 0.99 |
| fib | 45 | 73 | 141 | 120 | 0.61 |
| collatz | 374 | 374 | 580 | 558 | 1.00 |
| enemies | 47 | 40 | 42 | 83 | 1.18 |
| rollback | 24 | 31 | 29 | 42 | 0.82 |
| fight | 36 | 39 | 51 | 54 | 0.92 |
| contacts | 37 | 38 | 61 | 56 | 0.97 |
| path | 31 | 38 | 40 | 42 | 0.81 |
| rules | 30 | 35 | 38 | 38 | 0.85 |
| replay | 44 | 44 | 55 | 57 | 1.00 |
<!-- /numbers -->

<!-- numbers one-core-command -->Intel Core i7-12700K, 2027-01-02, 1 core for each language, Koob 0.1.11 at a6355c4, Rust 1.100.0, Blood 0.0.30, medians of 30 runs, `bench/languages/run.py speed --turns 15`<!-- /numbers -->.

On all cores. Koob shares loops by itself but doesn't find every loop that could be shared. In Rust and Blood we wrote that by hand. Two programs can't get
faster that way and stay on one core:

<!-- numbers all-cores-all -->
| milliseconds | Koob | Rust | Rust, checked | Blood | Koob / fastest Rust |
|---|---|---|---|---|---|
| gravity, on one core | 34 | 33 | 33 | 34 | 1.03 |
| matrix | 4.8 | 3.8 | 4.6 | 5.7 | 1.27 |
| primes | 9.8 | 1.0 | 2.0 | 1.3 | 9.62 |
| sparks | 10.9 | 3.8 | 5.5 | 16.4 | 2.86 |
| fractal | 7.9 | 8.6 | 11.5 | 8.2 | 0.92 |
| maze | 9.6 | 6.7 | 8.1 | 10.1 | 1.42 |
| life | 6.4 | 7.4 | 12.6 | 5.6 | 0.87 |
| words | 25 | 2.8 | 3.4 | 3.2 | 8.79 |
| sort | 30 | 15.4 | 16.9 | 19.5 | 1.96 |
| shapes, on one core | 13.0 | 13.8 | 13.7 | 13.5 | 0.95 |
| fib | 10.0 | 9.9 | 19.4 | 18.9 | 1.01 |
| collatz | 53 | 49 | 81 | 77 | 1.07 |
| enemies | 53 | 7.1 | 7.3 | 21 | 7.42 |
| rollback | 27 | 4.6 | 5.1 | 7.8 | 5.86 |
| fight | 8.4 | 5.9 | 7.5 | 9.3 | 1.41 |
| contacts | 6.5 | 5.9 | 8.9 | 9.2 | 1.10 |
| path | 4.7 | 6.9 | 7.0 | 6.5 | 0.68 |
| rules | 4.5 | 5.2 | 5.5 | 5.6 | 0.87 |
| replay | 6.6 | 6.6 | 7.9 | 8.8 | 1.01 |
<!-- /numbers -->

<!-- numbers all-cores-command -->Intel Core i7-12700K, 2027-01-02, 8 cores for each language, Koob 0.1.11 at a6355c4, Rust 1.100.0, Blood 0.0.30, medians of 30 runs, `bench/languages/run.py cores --turns 15`<!-- /numbers -->.

`python3 bench/suite.py 15` compares the same programs on your computer, without Blood.

## Rules in a game

The rules of the enemies in `bench/live.rs` take 14 ns for each enemy and tick in Koob, about 20 ns when a
program in Rust loads them, and about 6,700 ns in
Rhai 1.27, an interpreter that Rust engines use for scripts.

These are from 24 December 2026, with Koob 0.1.0. We didn't write down the computer.

## Pages

`bench/page` has the table that web frameworks are usually compared with, in Koob, in React 19.3
with `memo`, in Solid 1.9 and by hand. In a headless Chrome on 4 cores, in milliseconds from the click
to the finished layout. In parentheses is the part that is code, since the rest is the same work for the
browser each time, and varies by 20% from run to run:

| | Koob | React | Solid | By hand |
|---|---|---|---|---|
| Create 1,000 rows | 40.8 (6.9) | 44.5 (13.7) | 47.5 (8.3) | 46.2 (3.6) |
| Replace 1,000 rows | 51.6 (12.2) | 64.1 (24.1) | 47.0 (14.2) | 49.1 (8.7) |
| Create 10,000 rows | 477.5 (68.0) | 599.0 (220.2) | 510.8 (73.6) | 477.3 (36.6) |
| Append 1,000 to 10,000 | 98.9 (7.4) | 132.5 (26.5) | 102.4 (9.0) | 125.6 (4.6) |
| Update every 10th of 1,000 | 15.3 (0.9) | 20.3 (3.0) | 16.8 (1.2) | 23.9 (1.0) |
| Update every 10th of 10,000 | 159.2 (5.4) | 190.5 (24.6) | 182.6 (6.1) | 190.2 (7.6) |
| Select one of 1,000 | 0.5 (0.5) | 1.5 (1.5) | 0.4 (0.4) | 0.2 (0.2) |
| Select one of 10,000 | 2.1 (2.1) | 7.9 (7.9) | 0.5 (0.4) | 0.2 (0.2) |
| Swap two of 1,000 | 6.8 (1.8) | 42.9 (12.8) | 8.1 (1.2) | 8.4 (0.6) |
| Remove one of 1,000 | 4.9 (0.6) | 6.3 (2.2) | 6.6 (1.0) | 5.8 (0.2) |
| Remove one of 10,000 | 78.3 (2.3) | 82.8 (11.5) | 94.6 (5.3) | 78.1 (0.3) |
| Clear 10,000 rows | 55.5 (55.3) | 98.0 (97.9) | 79.8 (79.5) | 76.9 (76.7) |
| Download, compressed | 18 kB | 69 kB | 5 kB | 1 kB |
| Ready after | 44 ms | 84 ms | 40 ms | 36 ms |
| Memory with 10,000 rows | 19 MB | 21 MB | 13 MB | 10 MB |

`race.py` puts two of them on one page that races them.

## Where each number comes from

<!-- numbers sources -->
| Number | Where it comes from |
|---|---|
| Running time on one core | [results](../bench/languages/results.md): 12th Gen Intel Core i7-12700K, 1 thread for each language, Koob 0.1.11 at a6355c4 |
| Running time on all cores, 8 threads | [results](../bench/languages/results.md): 12th Gen Intel Core i7-12700K, 8 threads for each language, Koob 0.1.11 at a6355c4 |
| From saving a change to the answer of the tests | [results](../bench/languages/results.md): 12th Gen Intel Core i7-12700K, 8 threads for each language, Koob 0.1.11 at a6355c4 |
| An optimized build of the same project | [results](../bench/languages/results.md): 12th Gen Intel Core i7-12700K, 8 threads for each language, Koob 0.1.11 at a6355c4 |
| sizes | [results](../bench/languages/results.md): 12th Gen Intel Core i7-12700K, 8 threads for each language, Koob 0.1.11 at a6355c4 |
| 5 % | EVEN in `bench/claims.py` |
| 3.6 million | Blood's own page, January 2027 |
| About 0.2 s | Blood's own page, January 2027 |
| 100 ms | Rattle's own page, January 2027 |
| 90 kB | `koob web examples/grill -o page`, the size of page/index.html |
<!-- /numbers -->
