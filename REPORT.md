# Koob field test

I built Koob at `5665cc2` on x86-64 Linux with Rust 1.101.0 and used
Clang 19 for native builds. The compiler and its dependencies in the
repository are unchanged. All 70 uncached Koob tests passed. Each of
the 15 programs also produced identical stdout under `run` and a native
executable for one sample input. Those comparisons cover the examples
in [check.sh](field-test/check.sh), not every possible input.

## Reproduce

Run from the repository root with Cargo and Clang on PATH.

```sh
cargo build --release --locked
bash field-test/check.sh
```

Each directory is a separate program. Running Koob on the parent would
combine all the entry points. Each main.koob has 100–119 physical lines
including its tests. To try individual programs, set
`k=target/release/koob` and run, for example,

```sh
$k run field-test/warehouse rrrlllddrrr
$k run field-test/twentyone 12
$k run field-test/twentyone 12 h
printf 'compile 3\nlink 2 compile\ndocs 4\n' | $k run field-test/schedule 2
printf 'name,city\n"Lee, Jo",York\n' | $k run field-test/csv
$k test field-test/routes --no-cache
```

## Programs

Append the arguments below to `$k run field-test/NAME`. The games replay
a move string, so append a move and rerun to continue. Rows come from
standard input unless the program takes filenames or moves.

| Name | Arguments | Input and behavior |
| --- | --- | --- |
| warehouse | [moves] | Push both crates to goals with l/r/u/d. Use z to undo. |
| four | [columns] | Alternate drops in columns 1–7. Preview winning moves. |
| twentyone | table [moves] | Seed 1–65535 deals a repeatable deck. Hit with h or stand with s. Dealer stands on soft 17. |
| csv | | Parse quoted CSV including multiline fields. Emit escaped TSV or reject the entire input. |
| schedule | [workers] | Give name, duration and prerequisite names per row. Assign ready jobs in input order, default two workers. |
| life | [limit] | Evolve a rectangle of # and . with dead borders until repetition or the limit, default 100. |
| queue | desks | Give name, arrival, duration and patience. Report assignments in arrival order, losses and served customers’ 95th percentile wait. |
| wrap | [width] | Reflow prose and bullets by code point, default 72. Wide glyphs and combining marks can affect visual alignment. |
| index | [prefix] | Count ASCII words and compress line references into ranges. |
| diff | old new | Compare files by line with a shortest edit script. Ignores final newline differences. Caps the table at four million cells. |
| split | | Give payer, positive cents and beneficiaries. Assign spare cents in listed order and net payments. |
| routes | origin destination | Give directed edges as origin, destination and nonnegative minutes. Find a shortest journey. |
| runoff | | Rank names per ballot. Exclude exhausted ballots. Break low ties alphabetically last unless everyone ties. |
| calendar | year month | Give day and note per row. Print a Monday-first calendar with a sorted agenda. Use empty stdin for no notes. |
| stack | | Enter postfix expressions per line. Use +, -, *, /, min, max, neg, dup, drop, clear or a separate undo line. Errors roll back a line. |

## Findings and minimal reproductions

Save each example separately as `probe/main.koob` outside the checkout.
Run `koob run probe` or `koob build probe -o example && ./example` with
the release binary on PATH. For rows in tables, put the statement inside
`function main() uses Console { ... }`. Diagnostic examples fail at check
time. The distinctions below reflect what GUIDE.md promises.

### UTF-8 can be broken by a slice

```js
function main() uses Console {
  const s = "é".slice(1)
  console.log(s.length, s.split("").length, s)
}
```

Both execution modes emit hex `31 20 30 20 a9 0a` (pipe to `od -tx1`).
The result has one byte, zero characters and a lone continuation byte
in stdout. Byte indexing is documented, but this breaks the stated UTF-8
representation. Reject a split boundary or specify how it is rounded.
The CSV parser splits into characters first. The wrapper slices only
after checking for an ASCII prefix.

### Two surprising library edge cases

These reproduce in both modes. The guide leaves the edge semantics open.

```js
function main() uses Console {
  console.log("abc".replace("", "-"), "abc".replaceAll("", "-"))
}
```

Output is `-abc abc`. The first function finds a match and the second
finds none. I expected `-abc -a-b-c-` from the JavaScript names. Document
the empty-pattern rule or handle it consistently. The TSV writer only
passes nonempty patterns.

```js
function main() uses Console {
  console.log(isNumber("1e9999"), parseFloat("1e9999"))
}
```

Output is `true Infinity`. Successful validation alone cannot guarantee
finite arithmetic. A finite-number predicate would help. The calculator
checks the result against the largest finite double after each token.

### Diagnostics and guide gaps

```js
function line(): int { return 1 }
```

The checker says “`line` is already defined” even in this one-line file.
The drawing primitive is registered in src/check.rs. The guide says user
functions can replace library functions and gives no warning about this
collision in console code. Name the built-in in the diagnostic and list
reserved drawing names. Renaming the helper to `aligned` fixed four.

```js
function adjust(b: int[]): int { b[0]++; return b[0] }
```

The checker says “`adjust` changes its own copy of `b`, and the caller
never sees that.” The caller could observe the computed result. The
guide describes private copies but omits this check. Explain that a
mutation of the parameter itself cannot reach the caller and show the
explicit local-copy idiom in the guide. In split, `let b = original`
keeps settlement private. Changing the parameter to ref would change
the meaning.

### Missing facilities and text conventions

These are limitations encountered while writing the programs. Some
are explicit design choices in the guide.

| Minimal statement | Observed behavior and impact |
| --- | --- |
| `console.log(readLine())` | “there is no function `readLine`”. The suggested readInput consumes all stdin. A line reader would support a live prompt between turns. Games use replay instead. |
| `exit(1)` | The diagnostic suggests `expect(false)`. An assertion failure would obscure an ordinary input error. A status code would let shell callers distinguish invalid input. The tools print diagnostics and return normally. |
| `console.log(["a"].map((c, i) => i))` | “`map` gives its function one value”. Indexed callbacks would simplify numbered output. Use a counted loop as in runoff. |
| `console.log("é".toUpperCase())` | Prints é unchanged. Document case conversion limits. The concordance explicitly targets ASCII. |
| `console.log("a b".words().length)` | Prints 1 with U+00A0 between the letters. The guide says whitespace. Specify the separator set for users reflowing pasted text. |
| `console.log("x\ry".lines().length)` | Prints 1 for a bare carriage return. The CSV reader handles CR, LF and CRLF directly. |
| `console.log("é".padEnd(3, "."))` | Prints é. with one dot. Consistent with byte lengths, but code-point padding would simplify Unicode tables. Use split("") to count characters. |
