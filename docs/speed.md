# Speed

On 4 cores, for the same generated project in each language (36,000 to 41,000 lines, 2,000
tests). Time from saving a one-line edit to the test results:

| | Koob `watch` | `go test` | `cargo test` |
|---|---|---|---|
| A function that one test reaches | 15 ms | 360 ms | 1,281 ms |
| A function that 545 tests reach | 60 ms | 6,829 ms | 1,399 ms |

`python3 bench/generate.py OUT 100 koob`, then `python3 bench/edit_loop.py target/release/koob OUT 5`.

**These times make the lead look larger than it is.** `koob watch` keeps running with the project in memory, while `cargo test` and `go test` start anew each
time. And this Rust is one package. Measured again on 2 January 2027:

| | Koob | Rust | Where |
|---|---|---|---|
| Both start anew, one test reaches the edit | 30 ms, `koob test` | 627 ms | This project on 4 cores of an x86 laptop that was also doing other work, Rust 1.100.0 |
| Both start anew, 545 tests reach it | 88 ms | 644 ms | The same |
| `koob watch` against Rust in 12 packages | 10 to 52 ms | 176 to 441 ms | A [similar project](../bench/languages/README.md) on an i7-12700K, Koob 0.1.10, Rust 1.100.0 |

The first table is from 24 December 2026, with Koob 0.1.0. We didn't write down its computer. The tests are tiny, so all of this is about compiling, not about testing.

An optimized executable of 2,000 generated functions (36,000 lines) on an Apple M4, in seconds:

| | Koob `build` | `cargo build --release` |
|---|---|---|
| All of it | 2.0 to 2.4 | 5.9 to 6.2 |

Until 2 January 2027 a second row said that Koob is also faster after a change to one line, 0.4 against 4.8 to 6.1. That was unfair: `cargo build --release` only
keeps what didn't change if it is asked to, with `CARGO_INCREMENTAL=1`. Then **Rust is faster**, 0.24 to 0.27 s against 0.60 to 0.70, for a function that nothing else
calls, on an x86 laptop that was also doing other work. The Rust is also one crate there. Koob keeps the pieces that didn't change in the user's folder for caches.
Run `python3 bench/rebuild.py target/release/koob` for a clean build, an edit and an unchanged build, or add `--perf` on Linux for instruction and cache counts.

Running time in `bench/speed`, in milliseconds:

| | Koob `build` | Koob `run` | Rust `-O` | Go |
|---|---|---|---|---|
| fib(40) | 767 | 692 | 378 | 682 |
| Collatz up to 3 million | 1,212 | 1,620 | 651 | 1,115 |
| 1,000 enemies, 20,000 ticks | 279 | 270 | 190 | 288 |
| The same with 8 ticks of rollback, 1,000 ticks | 120 | 117 | 88 | |

`python3 bench/suite.py 15` compares 19 programs with the same in ordinary Rust. The table below covers the original 14 on an Apple M4 with 4 cores, in milliseconds.
The five additions run independent matches so Rust can use all cores. They cover 200 fighters with targets, stun and burning,
collisions among 384 discs, finding a route around walls, looking up combat rules and replaying a tick after a correction.
For instruction and cache counts, pass names to either executable, for example `perf stat -e instructions:u,cache-misses:u ./built fight replay`
or `perf stat -e instructions:u,cache-misses:u ./suite cores fight replay`.
Koob shares loops between cores by itself. The Rust runs once on one core and once with rayon wherever its loops or calls can be
shared. Koob checks every integer for overflow, so there is also Rust that does. The last two columns are Koob `build`, which
could use all 4 cores, against Rust on one core and on all: under 0.95 is won, over 1.05 is lost.

| | Koob `build` | Koob `run` | Rust | Rust, checked | Rust, all cores | against one core | against all cores |
|---|---|---|---|---|---|---|---|
| gravity | 33.0 | 35.5 | 32.5 | 33.0 | 32.4 | even, 1.02 | even, 1.02 |
| matrix | 41.2 | 44.9 | 49.5 | 49.4 | 15.8 | unfair to Rust | lost, 2.61 |
| primes | 8.0 | 12.0 | 5.0 | 7.6 | 5.0 | lost, 1.60 | lost, 1.60 |
| sparks | 15.1 | 14.5 | 16.9 | 16.0 | 21.9 | unfair to Rust | unfair to Rust |
| fractal | 14.6 | 15.6 | 53.8 | 53.2 | 15.2 | unfair to Rust | even, 0.96 |
| maze | 34.4 | 61.8 | 18.8 | 27.6 | 5.0 | lost, 1.83 | lost, 6.88 |
| life | 34.4 | 220.6 | 48.9 | 65.4 | 15.6 | unfair to Rust | lost, 2.21 |
| words | 28.9 | 33.6 | 16.6 | 16.9 | 13.5 | lost, 1.74 | lost, 2.14 |
| sort | 6.0 | 6.9 | 14.0 | 15.0 | 13.4 | unfair to Rust | unfair to Rust |
| shapes | 19.1 | 22.9 | 19.4 | 18.9 | 19.9 | even, 0.98 | even, 0.96 |
| fib | 85.9 | 129.8 | 65.0 | 83.6 | 16.9 | lost, 1.32 | lost, 5.08 |
| collatz | 455.2 | 623.4 | 312.9 | 466.5 | 85.2 | lost, 1.45 | lost, 5.34 |
| enemies | 40.4 | 77.0 | 35.6 | 33.4 | 36.5 | lost, 1.13 | lost, 1.11 |
| rollback | 20.2 | 34.6 | 20.9 | 20.8 | 20.9 | even, 0.97 | even, 0.97 |

"Against one core" means one core for Rust only, as Koob could use 4. Until 2 January 2027 we called that "on one core" and counted wins with it, which was wrong. So
what may come from the other cores doesn't count:

- fractal: the 4 cores are the whole lead. With one core each it is even on the computer where we checked it, an i7-12700K.
- matrix and sort also ran against an older and slower version of our Rust programs. Against today's, with one core each, Koob loses sort there.
- life: our Rust kept the width of the field from its compiler, while Koob's file tells it. When both know it, Rust is faster there.
- sparks took longer on all cores than on one, because our Rust waited for all of them after every step. Without that waiting, Rust was faster there, too.

On all cores, primes, enemies and rollback used only one core in Rust, although they can be split, so those three flatter Koob as well. A new table with one core each follows.

The check for overflow is most of what Koob loses
in fib and Collatz against Rust on one core. On all cores the Rust shares more: Koob doesn't yet share calls of a function to itself, loops that look for
the largest value, or functions that make lists.

With one core each, a step of `examples/swarm` with 20,000 bugs takes about as long in Koob as in Rust: 3.5 ms against 3.1 to 3.6. JavaScript with Node takes 15.
Koob shares the loop between cores by itself and then takes 1.5 ms. Our Rust and JavaScript don't share it. In a browser Koob takes about 5 ms.

The rules of those enemies take 14 ns for each enemy and tick in Koob, about 20 ns when a
program in Rust loads them, and about 6,700 ns in
Rhai 1.27, an interpreter that Rust engines use for scripts.

The numbers in `bench/speed`, of the swarm and of these rules are from 24 December 2026, with Koob 0.1.0. We didn't write down the computer.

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
