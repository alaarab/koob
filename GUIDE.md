# Koob for agents

A small typed language, written like TypeScript. This page is all you need for programs, scripts and tests. (Games and web
pages have a page of their own.)

```js
type Item = { name: string, price: number, tags: string[] }

function cheapest(items: Item[]): Item { return items.sortBy(i => i.price)[0] }

test("the cheapest", () => {
  expect(cheapest([{ name: "a", price: 3, tags: [] }, { name: "b", price: 2.5, tags: [] }]).name).toBe("b")
})

function main() uses Console {
  let counts: Record<string, int> = {}
  for (const line of readInput().lines()) {        // all of standard input
    for (const w of line.words()) counts[w] = (counts[w] ?? 0) + 1
  }
  for (const w of Object.keys(counts).sortBy(w => -counts[w])) console.log(`${w}: ${counts[w]}`)
}
```

`koob new app` starts a program in a folder, `koob run .` runs main(), `koob test .` runs the tests, `koob build . -o app` makes an executable. A program may use half of the computer's memory, or as many GB as `MAX_MEMORY` in the environment says. Every `.koob` file in the folder,
and in folders inside it, is one program without imports (or [with them](#generics-and-modules)). To try something out, use a folder somewhere else.

## What differs from TypeScript

- **Lists, objects and maps are values.** `let b = a` is a copy (cheap: memory is shared until one changes). So undo is a list of old states:
  `history.push(state)`. To return two things, return an object.
- **Large objects use the same syntax as small ones.** Group fields by what belongs together, as in TypeScript.
  A value, a call's arguments and its results can each use up to 65,535 slots, including nested fields. A list takes one slot,
  a map takes two, and a result includes the new values of `ref` parameters. Lists are useful for many items of the same type.
- **A function that changes what it is given says `ref`**, in its definition only: `function next(ref p: Parser): string { p.at++; return ... }`, and the call
  is just `next(p)` or `p.next()`. The argument is a `let` variable, a `ref` parameter, or a part of one: `hurt(w.enemies[i], 5)`. Without `ref`, a function has its own copy. Changing
  a part of that is an error if the function doesn't give it back, because the caller would never see it. To work on a copy, write `let own = p` first.
- `===` and `==` are the same, and compare contents. A NaN is unequal to itself, even inside a list. `const` freezes everything inside, so use `let` for what changes.
- `for (const x of xs) x.n += 1` changes the items in the list, and so does `for (const x of xs) hurt(x)`. `for (const c of text)` goes over the characters of a string. Outside of such a head, `of` is a name like any other. So are `type` and `test`, but `match` is reserved.
- **`int` and `number`** are two types. `let x = 0` is an int with 64 bits. `/` always gives a number, so divide ints with `Math.trunc(a / b)`
  or `Math.floor(a / b)` for an exact integer quotient. `%` has the sign of the left side. Integer overflow and a zero divisor in these integer
  operations stop the program. With ordinary division, `1 / 0` gives `Infinity`, `-1 / 0` gives `-Infinity`, and `0 / 0` gives `NaN`.
- **Bit operations** `& | ^ ~ << >>` work on all 64 bits, so mask 32-bit arithmetic: `h = Math.imul(h ^ c, 16777619) & 0xffffffff`. There is no `>>>`: with the mask, `>>` is enough.
- **No null, undefined, exceptions, classes, regular expressions, `switch` or stored functions.** A missing key or a bad index stops
  the program, so check first (`key in map`, `i < xs.length`) or use `map[key] ?? 0`. For something that may fail, return an object
  with an `error: string`, or an enum.
- Conditions are booleans: `if (s != "")`, not `if (s)`.
- **Effects are declared**: `function save(): string uses Files, Console`. Every function that calls such a function needs them too.
- A `const` outside a function can hold any value, including a table like `const COLORS = [1, 2]`.
  As in TypeScript, give the name a type when the value alone doesn't say enough, as in
  `const COST: Record<string, int> = { tea: 5 }`. The compiler computes it once. It can call functions
  without effects and use constants declared later. A cycle or a failed calculation stops the build.
  To change a copy, write `let colors = COLORS`. Saving an edit changes what the running game reads
  from `COLORS`. Copies already in the state keep their old values.
- One `let` for each variable. No `for ... in`, `do`, or destructuring of lists.
- Strings are UTF-8 and **count bytes**. `s[i]` is the character that starts at byte i, or `""` in the middle of one. A slice takes the characters
  that start in its byte range, so `"é".slice(0, 1)` is `"é"`. `String.fromCodePoint` gives `"�"` for an invalid Unicode scalar.
  `s.split("")` gives the characters, so `s.split("").length` counts them. Strings compare with `<` in byte order.
- Any function can be called with a dot: `xs.add(1)` is `add(xs, 1)`.

## Evaluation order

A call to a function you define evaluates its arguments once each, from left to right. In `a.f(b)`, `a` comes first.
In `rows[f()] = g()`, and with `+=`, `push` and `splice`, the place comes first and then the value. The place is checked when the value is stored in it.
`&&` and `||` skip the right side when the left side decides the result. A conditional `c ? a : b` evaluates only the chosen branch.

```js
function next(ref i: int): int { const at = i; i++; return at }
function pair(a: int, b: int): int[] { return [a, b] }

test("reading in order", () => {
  const ids = [10, 20, 30]
  let i = 0
  expect(ids[next(i)].pair(ids[next(i)])).toBe([10, 20])
  expect(i == 2 || next(i) == 0)
  expect(!(i < 2 && next(i) == 1))
  const last = i == 2 ? ids[i] : ids[next(i)]
  expect(last == 30 && i == 2)
})
```

## Numbers and identifiers

Keep both sides of an ID comparison as `int`. Comparing an `int` with a `number` first converts the `int` to a `number`.
Every integer from −2⁵³ through 2⁵³ fits exactly by default. With `const FLOAT_BITS = 32` that range shrinks to −2²⁴ through 2²⁴.
Outside it, adjacent IDs can compare equal.

`int(x)` truncates a `number` toward zero, clamps overflow to the nearest signed 64-bit limit and gives zero for NaN.
Check the range before converting if you need an exact integer. For a wrapping 32-bit sum, mask both inputs and the result.

```js
const FLOAT_BITS = 32
function fitsInt(x: number): boolean {
  return x >= -9223372036854775808.0 && x < 9223372036854775808.0 && int(x) == x
}
function add32(a: int, b: int): int { return ((a & 0xffffffff) + (b & 0xffffffff)) & 0xffffffff }

test("integer precision", () => {
  const id = 16777217
  expect(id != 16777216 && id == 16777216.0)
  expect(fitsInt(-3.0) && !fitsInt(1.5) && !fitsInt(9223372036854775808.0))
  expect(int(-2.9) == -2 && int(0 / 0) == 0)
  expect(add32(0xffffffff, 2) == 1)
})
```

## Enums and match

```js
enum Shape { Dot, Circle(number), Box(w: number, h: number), Group(Shape[]) }

function area(s: Shape): number {
  return match (s) {
    Dot => 0
    Circle(r) => Math.PI * r * r
    Box(w, h) => { const a = w * h; a }      // the last value in braces is the result
    Group(all) => all.sum(x => area(x))
  }
}
function example(): number { return area(Shape.Group([Shape.Dot, Shape.Box(2, 3)])) }
```

- An enum can hold itself, as in `enum Expr { Num(number), Add(Expr, Expr) }`. A type can hold itself only through an enum, a list or a map:
  `type Node = { key: int, left: Tree, right: Tree }` and `enum Tree { Leaf, Branch(Node) }`.
- `match` also takes an `int` or a string: `match (word) { "a" | "b" => 1` then `_ => 0 }`. It covers every case, or has `_`. No patterns inside patterns. A name in a
  pattern fits every value, so one that is also a case of the enum, such as `win =>` with a case `win`, is an error. Write `Outcome.win`.

## Generics and modules

```js
enum Option<T> { None, Some(T) }

function find<T extends { id: int }>(xs: T[], id: int): Option<T> {
  for (const x of xs) if (x.id == id) return Option.Some(x)
  return Option.None
}
type User = { id: int, name: string }

test("find", () => {
  const users: User[] = [{ id: 7, name: "Ada" }]
  expect(match (find(users, 7)) { Some(u) => u.name, None => "nobody" }).toBe("Ada")
})
```

- Functions, types and enums take type parameters. They cost nothing when the program runs: each is compiled for the types it is used with.
- `T` alone can be any type: copy it, compare it with `==`, put it into lists. For more, say what it has to be: `<T extends { hp: int }>` has that field, and
  `<T extends int | number>` is one of these, so `+` and `<` work. A key of a `Record` is `<K extends int | string>`.
- Calls find the types from the arguments. Where nothing says them, write them: `empty<int>()`, or `const x: Option<int> = Option.None`. No defaults.
- **A parameter can be a function**: `f: (x: T) => U`, or `=> void`. Give it `x => x * 2`, `() => { ... }` or the name of a function. It can read and
  change what is around it, and its side effects are the caller's:

  ```js
  function change<T>(ref xs: T[], f: (ref x: T) => void) { for (const x of xs) f(x) }
  function best<T>(xs: T[], score: (x: T) => number): T { return xs.sortBy(x => -score(x))[0] }
  function double(x: int): int { return x * 2 }

  test("functions", () => {
    let xs = [1, 2]
    let calls = 0
    change(xs, x => {
      x += 10
      calls++
    })
    expect(xs.map(double)).toBe([22, 24])
    expect(best(xs, x => 1 / x) + calls).toBe(13)
  })
  ```

  Only parameters can be functions, not fields, results or variables. In the call, leave out the types. `return` ends the inner function.
- **Imports are optional.** Without any, all files share one set of names. As soon as one file in the folder has an `import`, each file sees only its own names and
  what it imports, so two files can both have a `helper`.
- `export function hurt(...)`, and in another file `import { hurt, Enemy, update as updateEnemy } from "./enemies"`. The path starts with `./` or `../` and has no `.koob`. It can lead
  out of the folder, to code that programs share. Two files can import from each other. No packages, `import *`, or `default`.
- `start`, `update`, `view`, `main` and so on are those of the file that no other file imports from, or of the only file that has one.

## Library

Everything there is. A name from JavaScript that isn't here doesn't exist. Your own function can have the name of most of these, and then takes its place in your code. Taken are `String`, `Number`, `sort`, `hash`, `has`, `get`, `int`, `isInt`, `parseInt`, `isNumber`, `parseFloat`, `noise`, `toString`, and all that need an effect, such as `line`, `rect`, `label`, `clear`, `args` and `sleep`, also in a program that doesn't draw. In a program with imports, a file can have any name.

- **Lists**: `length`, `push(x)`, `pop()`, `shift()`, `splice(i, count, ...items)` (a statement; `splice(i, 0, x)` inserts, and past the end nothing is left to remove), `slice(from, to)`, `at(-1)` (the last item), `map`, `filter`, `some`, `every`,
  `findIndex(x => ...)` (or -1), `minIndexBy(x => x.steps)` (the first least numeric key, or -1 for an empty list), `indexOf(x)` or `indexOf(x, from)`, `includes(x)` (only this one finds `NaN`), `reduce((a, x) => ..., start)`, `sum(x => ...)`, `forEach`, `reverse()`,
  `join(",")`. The functions in them take one value, never the index.
- **Sorting** gives a new list and keeps the order of equal items. `sortBy(x => key)`, where the key is a number or a string; `-key` for high to low.
  `sort()` for numbers and strings. For several keys: `ps.sort((a, b) => b.score - a.score || a.name.localeCompare(b.name))`. Any other comparison works too.
  In `splice`, `slice`, `at` and a list’s `indexOf`, a negative place counts from the end, as in TypeScript, also if it is in a variable.
- **Maps**, `Record<string, T>` or `Record<int, T>`: `m[k]`, `m[k] = v`, `m[k] ?? other`, `k in m`, `delete m[k]`, `m.length`, `Object.keys(m)` and
  `Object.values(m)`, both ordered by key from low to high. Adding a key between others moves those after it, so filling a very large map in mixed
  order is slow: about 0.03 s for 25,000 keys and 0.6 s for 100,000. In order from low to high it is fast.
- **Strings**: `length`, `slice(from, to)`, `substring`, `charAt(i)`, `indexOf(part, from)`, `includes`, `startsWith`, `endsWith`, `split(by)`, `lines()`, `words()` (split at white space: the space and the characters 9 to 13),
  `trim()`, `replace` (the first), `replaceAll` (an empty string is in front of each character and at the end; both put in the new text as it is, also `$&`), `repeat(n)`, `padStart(n, " ")`, `padEnd`, `toLowerCase`, `toUpperCase` (both for a to z only), `charCodeAt(i)`,
  `String.fromCodePoint(n)`, and for one character `isDigit(c)`, `isLetter(c)` (a to z), `isSpace(c)`.
- **Numbers**: `isInt(s)` and `isNumber(s)` say if a string is one, then `parseInt(s)` and `parseFloat(s)` read it.
  Both stop the program at a string that is none. `Number.parseIntOr(s, fallback)` reads once and gives the fallback for invalid text or overflow.
  For a floating-point number, `Number("bad")` gives `NaN` instead.
  `String(x)`, `x.toFixed(2)`, `int(x)`, `Math.floor`, `ceil`, `round`, `trunc`, `abs`, `min`, `max`, `sqrt`, `pow`, `sin`, `cos`, `tan`, `atan2`, `exp`, `log`, `hypot`, `sign`, `imul`, `PI`,
  `clamp(x, low, high)`, `remainder(a, b)` (never negative).
- **Console**: `console.log(a, b)`, `console.error(s)`, `readInput()` (all remaining standard input as a string), `args()`.
  `console.readLine()` flushes output and reads one line, including its line break if present. Only end of input gives `""`.
  **Files**: `readFile(path)`, `writeFile(path, text)`, `fileExists(path)`, `listFiles(folder)`.
  Strings are always UTF-8. Input, arguments and files that aren't stop the program, with the place of the first wrong byte. `isTextFile(path)` says if `readFile` can read it.
  **Clock**: `Date.now()`, `sleep(ms)`. **Random**: `Math.random()`, `randomInt(n)`.
- **Rules**: `never("a debt", (s: State) => s.money < 0)` beside `start(): State`, `step(ref s: State, input: Move)` and
  `bot(s: State, seed: int): Move`. `koob test .` plays many games to break it, and shows the shortest one that does.
- **Tests**: `test("name", () => { ... })`, `expect(condition)`, `expect(a).toBe(b)`. `hash(x)` is a number for any value.

## Saving a running program

Keep the state in a struct, enum, list or map returned by the program. In Rust the calls are the same for a live script and one built into the application.

```rust
let bytes = world.save()?;
// In the next version of the program, start supplies defaults for new fields.
let fresh = rules.call("start", [])?;
let (candidate, changes) = rules.restore_report(&bytes, Some(fresh))?;
if !changes.is_empty() { return Err(changes.join("\n")); }
world = candidate;
```

- `rules.restore(&bytes)?` and `restore_into(&bytes, Some(fresh))?` refuse to discard a saved value.
  To decide yourself, `restore_report` returns a candidate and the first 64 losses with a path and the old and new types.
  For example, changing the type of a field can give `World.items[2].id` with `old int, new string`.
- Fields and cases match by name, case arguments by position. Reordering fields or cases is safe.
  New and incompatible fields keep their values from `fresh` in structs and matching cases. Without a base, numbers start at zero,
  booleans at false, text and collections empty, and enums at their first case. A required recursive child needs a value.
  Saved lists and maps replace the whole collection. A removed case leaves the default or drops the entry if it was a map key.
- Structs and enums include their project-relative module path, even for private names and inside type arguments.
  After moving or renaming a type, use `rules.restore_mapped(&bytes, None, &[("./old.koob::Item", "./items.koob::Entry")])?`.
  This returns the same pair as `restore_report`. Name each moved type, including nested types and generic specializations.
  The mapping must be one-to-one and match all fields, cases and payloads. Koob never guesses a rename.
  To rename a field, keep the old field for one version and copy its value after restoring.
- In a page made by `koob web`, `koobState.save()` gives a `Uint8Array`.
  `koobState.restore(bytes)` throws on loss or a damaged file and leaves the running state alone.
  Pass `{ moves: [["./old.koob::Item", "./items.koob::Entry"]] }` as the second argument to name a move.
  To accept losses after reviewing the error, retry with `{ allowLoss: true }`. The call returns the loss messages.
- Saves start with `state` and format byte 2. Earlier development saves are rejected.
  The bytes use UTF-8, variable-length signed integers and little-endian floating-point bits at the program's precision.
  Changing to 32-bit numbers rounds saved numbers to that precision.
  A checksum catches accidents. Check the values yourself before trusting another player's save.
  The file and the allocation budget are each limited to 64 MiB, with a smaller budget for small inputs and a depth limit of 500. Shared lists are written once per occurrence.
