# Koob beside Rust, Blood and Rattle

What these four are for differs, and the numbers don't show that:

- **[Rust](https://www.rust-lang.org)** is the one to beat. It is finished, runs everywhere, and its libraries cover almost everything.
- **[Blood](https://github.com/anomalyco/blood)** is young, as Koob is. Its aims are servers and tools with very many tasks at once, which nothing here measures.
- **[Rattle](https://github.com/anthropics/rattle)** proves that a program does what its specification says, down to the bytes of the executable. None
  of the others can do that. It has no times here: nobody has released a built compiler, and its README says that making one takes
  four to six hours on 12 cores. A dash means "not measured", never "slow".

## What is measured

- `speed`: the 19 programs of [`suite.py`](../suite.py) on one core. [`blood`](blood) has them in Blood, written after its guide of 0.0.30. All results have to be the same.
- `cores`: the same programs on all cores. Rust's are written for that by hand with [`rayon`](https://docs.rs/rayon) and Blood's with its `std.tasks`
  ([`cores.blood`](blood/cores.blood)), each split the way that was fastest. Koob's are the same files as on one core, and the compiler shares the work. `gravity` and
  `shapes` can't get faster that way and stand on one core in every language: a round of the first takes 33 ns and needs the one before, and the second adds
  fractions, where another order gives another sum.
- A constant of a program is one in every language, like the width of the field in `life`. Only how much there is to do is kept from the compilers, and then from
  all of them: by `black_box` in Rust and Blood, and by a number that depends on the arguments in Koob.
- `edits`: one project of 2,100 functions and 2,100 tests in each language ([`project.py`](project.py), 39,000 to 42,000 lines). From saving a change to the answer of all tests, for
  each kind of change apart. Before each change that counts comes one that has to make a test fail, so an old answer can't pass for a new one. Rust has the project
  twice: as one package, and as 12, which builds less again after a change.
- `builds`: an optimized build of that project, from nothing, after one number changed, and without a change.
- `sizes`: the executables.

Koob and Blood check every whole number for overflow. Rust doesn't unless it is told to, so it has a second column where it does. All may use the instructions of
x86-64-v2. Blood's own default is newer, with AVX2, and has a column of its own.

The compilers run in a closed container without a network. How to start it is at the top of [`run.py`](run.py).

## What came out

[Speed](../../docs/speed.md) has the medians, and [the results](results.md) every single run. [`claims.py`](../claims.py) copies the numbers from there, so none
stand here. The running times were measured [twice](results-again.md), and both count together.
