# Working on the compiler

`README.md` says what the language is, and `GUIDE.md` is the whole language on one page. `python3 tests/run.py 6`
runs every check, and `python3 tests/run.py 6 WORD` those with WORD in their name.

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

## Names

The language's name comes from Cargo.toml. `rename.sh` changes it everywhere.
