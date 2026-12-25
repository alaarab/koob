# Changes

## 0.1.1

**Copies of the source that call themselves 0.1.0 can compute wrong results without an error, in two cases. Please update.** The first point below
says how. 0.1.0 was only the number in the source, and never a package.

- **Fixed: wrong results without an error.** The optimizer could take a variable for unchanged that a loop had changed (from `014eb92` until `1a0b718`), and a direct write to a list inside of a list could also change a copy made with `slice` or given back through `ref` (from `014eb92` until `796293a`). If you use Koob from git, run `cargo update -p koob`, or set `rev` to `796293a` or later if you name one.
- **Fixed: `koob test` could die or stand still** after a test that ran out of time or stack. On a Mac two such tests were enough. Where time ran
  out inside of a function of the system, such as while reading a file, its lock stayed taken for the tests after it.
- **Changed: an enum in Rust needs names for its cases.** `koob::cases!` makes one, and its cases have to be those of the code. Before, two cases that changed places went unnoticed, because only their number was compared. `Case` is now called `UncheckedCase`, so that this has to be asked for, and a `bool` can't take the place of an enum any more.
- If a type has a field that Rust doesn't know, or the other way round, the error names it.
- **New: `quick` takes and gives a whole state**, as a `Value`, and lists that come back as a `Vec`. It can also call functions that return something and have `ref` parameters. In a rule with lists inside of lists, this took 2.4 times as long as Rust, where writing the lists, calling and reading them took far more.
