# Working on the compiler

Start with the [cheat sheet](docs/cheatsheet.md) (`koob guide --short`). See the [full guide](GUIDE.md) for the library.

`python3 tests/run.py 6` runs every check, and `python3 tests/run.py 6 WORD` those with WORD in their name.

## Reading source code

Source goes through three steps, and none of them takes a shortcut:

1. `src/syntax/lexer.rs` reads the characters one after the other, with `peek`, `next` and `eat`, and turns
   them into tokens. It is the only code that looks at the characters. The line of a token comes from there.
2. `src/syntax.rs` and `src/syntax/html.rs` turn the tokens into a tree. They look at tokens, never at the source.
3. `src/check.rs` and what follows get their meaning from the tree.

Between 2 and 3, `src/modules.rs` renames what only one file sees, if a program has imports. After it, all
names are in one set. `src/check.rs` makes a copy of what has type parameters for each type it is used with, with
`src/syntax/rewrite.rs`, so nothing after it knows about type parameters.

So when you change any of this, ask each time:

- Does it use a regex, or search or split the source to find where something ends? Then it breaks on quotes,
  comments, or code inside of code. Read it in the lexer, as tokens, the way `${value}` in a text is read.
- Does it count brackets in characters? Count tokens, or let the lexer call itself.
- Does it accept what has no end, such as an open comment? That is an error, on the line where it starts.
- Can code be so deep that something runs out of stack? `deeper` and `higher` in the parser set the limits.

`tests/fuzz_source.py` feeds broken and random source to the compiler. Each one needs an answer, never a crash.
New syntax goes into its `NESTS` or `BLOCKS`, if something can be inside of it, and each mistake that people can
make with it into `tests/errors.txt`.

## Copies

**Every value is its own copy.** After `b = a`, no change to one of them can be seen in the other, however deep it is.
Lists, maps and texts share their memory until one of them changes, and each has a count of who holds it. Three things keep the rule:

- What is kept is counted, and so is everything inside of a list whose items are copied: `own` in `src/ir.rs`, `list_copy` and `copy_items` in `src/runtime.c`.
- Before a change, every list on the way to it is made `unique`: `home` in `src/ir.rs`, `find` in `src/script.rs`.
- The optimizer leaves a `unique` out where it knows that nothing else holds the list. **So it has to know everything that shares:**
  `retain`, a call that gives back a list, also through `ref`, a list that is stored, and whatever copies items (`COPIES` in `src/opt.rs`).
  A new runtime function that copies items has to go in there.

`src/small.rs` gives small lists that stay in one function a place in its stack frame. A new runtime function that changes a list and gives it back
goes into its `CHANGES`, one that only reads it into `READS`. Any other use keeps the list on the heap. `tests/fuzz_tables.py` tries them.

Values get shared by: `=` to a variable, a field, an item or a key; arguments, results and `ref`; objects and lists with values inside, `...`;
`slice`, `filter`, `map`, `sort`, `sortBy`, `reverse`, `reduce`, `push`, `splice`, `Object.values`; enums and `match`; `for` over a list that changes;
functions that get functions. In Rust: `clone`, `get`, `items`, `set`, `write`, `arrange`, `adopt`, `restore_into`, and arguments that a call keeps, also a `Value` that `quick` takes or gives.

`tests/fuzz_copies.py` tries all of the language's ways with every kind of change, three deep and more, and `tests/built/src/copies.rs` those in
Rust. Both also run where memory that was given back can't be used any more. A new way to share or to change something goes into them.

## At the edge

`tests/stress.py` makes programs that are nested deeply, large, long, or have one mistake in them, and works out in Python what each has to print or
which line is wrong. A new kind of nesting goes into `deep_source`, with how deep it can be in `DEEPEST`, a new limit into `large_source`, and a new mistake into `MISTAKES`. It stops at the
first program that goes wrong. Each fault that it finds gets a small test of its own that always runs.

## Names

The language's name comes from Cargo.toml. `rename.sh` changes it everywhere.
