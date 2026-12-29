# Koob in one page

Koob looks like TypeScript. `let b = a` leaves **two independent values**. Use `let` to change one, `const` to freeze it all the way down.

Save as `main.koob`. Keep blocks in separate folders.

```js
type Book = { title: string, tags: string[] }

function tag(ref book: Book, word: string) {
  book.tags.push(word)
}

function main() uses Console {
  let book: Book = { title: "Bread", tags: [] }
  tag(book, "food")
  console.log(`${book.title} [${book.tags.join(", ")}]`)
}

test("tag leaves the original alone", () => {
  let books: Book[] = [{ title: "Bread", tags: [] }]
  const before = books
  tag(books[0], "food")
  expect(books[0].tags).toBe(["food"])
  for (const b of books) b.tags.push("new")
  expect(books[0].tags.length == 2)
  expect(before[0].tags.length == 0)
})
```

- `koob check .` checks every `.koob` file under this folder. `koob run .` calls `main()` and prints `Bread [food]`.
- `koob test .` runs affected tests. Add `--no-cache` for all tests. `koob watch .` retests on save. Tests need no main.
- `koob map .` lists entry points. `koob map . tag --tests` finds tests that reach `tag`.
- `koob new app` starts a project. `koob guide` prints the reference. Search headings with `koob guide numbers`, `koob guide library` or `koob guide pages`.

## Changing a value

- Ordinary arguments are copies too. Write `ref` **only on the parameter** to change the caller's variable, field or item. Pass a `let`, another `ref` or part of either. `book.tag("food")` means `tag(book, "food")`.
- After `let copy = book`, writing `book = copy` undoes intervening edits to `book`.
- Name record types with `type`. Annotate parameters and results. Omit the result type for no value. Use `return` even for the last expression.
- Define types, enums, functions, tests and constants at file scope. Constants are computed once. Put actions and `let` inside functions or tests.

## Numbers and loops

```js
function gaps(xs: int[]): int[] {
  let out: int[] = []
  for (let i = 1; i < xs.length; i++) {
    out.push(Math.abs(xs[i] - xs[i - 1]))
  }
  return out
}
test("gaps", () => {
  const sizes = gaps([4, 1, 3])
  let at = 0
  const first = sizes[at]
  at++
  expect(first == 3 && sizes[at] == 2)
})
```

- **`++` and `--` are statements.** Read the item first, then advance. Declare one variable per `let`.
- `0` is signed 64-bit `int`. Overflow stops. `+% -% *%` wrap. `0.0` and `a / b` are floating `number`. Use `Math.trunc(a / b)` for integer division, `%` for remainder. Also `Math.min`, `Math.max`, `Math.floor`, `Math.ceil`.
- `if`, `while` and `ok ? a : b` need a `boolean`. Use `true`, `false`, `!`, `&&`, `||`, `break`, `continue`. Both `==` and `===` compare contents.

## Text in and out

```js
function bar(line: string): string {
  const n = Number.parseIntOr(line.trim(), 0)
  return "#".repeat(Math.max(0, n))
}
function main() uses Console {
  for (const line of readInput().lines()) console.log(bar(line))
}
test("bars", () => {
  expect(bar(" 3 ")).toBe("###")
  expect(bar("oops")).toBe("")
})
```

Try `echo 3 | koob run .` to see `###`. `readInput()` reads all standard input.
`console.readLine()` flushes output and returns a line including its line break, or `""` at end.
Declare effects after the result type on every caller, e.g. `uses Console, Files`.

- String lengths and indices count UTF-8 bytes. `for (const c of s)` reads characters. Try `s.words()`, `s.split(",")`, `s.slice(i, end)`, `s.includes("a")`, `s.startsWith("a")`.
- Guard `parseInt(s)` with `isInt(s)`, `parseFloat(s)` with `isNumber(s)`. `Number.parseIntOr` falls back on bad input or overflow.

## Enums, match and maps

```js
enum Price { Unknown, Cents(int) }
function price(menu: Record<string, int>, item: string): Price {
  return item in menu ? Price.Cents(menu[item]) : Price.Unknown
}
function priceText(p: Price): string {
  return match (p) { Unknown => "ask", Cents(n) => `${n} cents` }
}
test("menu", () => {
  let menu: Record<string, int> = {}
  menu["tea"] = (menu["tea"] ?? 0) + 50
  expect(priceText(price(menu, "tea"))).toBe("50 cents")
  delete menu["tea"]
  expect(priceText(price(menu, "tea"))).toBe("ask")
})
```

- Use enums for absence or errors. No null or exceptions. Cover every case or end with `_ => value`. Also match strings, ints or booleans.
- Keys are strings, ints or enum cases without payloads. `Object.keys(m)` and `Object.values(m)` follow ascending keys. `m.length` counts entries. Missing keys stop execution unless guarded with `in` or `??`.

## Lists

- Indices start at zero. Bad indices stop execution. For n equal items, use `let xs: int[] = []` then `for (let i = 0; i < n; i++) xs.push(0)`.
- The first example’s `for` writes through to list items. `xs.pop()` removes the last item. `xs.splice(i, count)` removes a range.
- `slice(i, end)`, `filter` and `map` give new lists. `xs.findIndex(x => x > 0)` gives -1 on a miss. Also `some`, `every`, `includes`, `sum(x => x)`.
- `books.sortBy(b => b.title)` sorts in place. `const sorted = books.sortBy(b => b.title)` leaves the original alone. Both sorts are stable. The same statement rule applies to `sort()` and `reverse()`.

## What a hot loop costs

- Reading `const book = books[i]` is cheap. Edit `books[i]` directly or through `ref`.
- Lists share storage until a write. Take snapshots before the loop or risk copying a whole list each round.
- List indexing costs less than a map lookup. Use `minIndexBy` for the index of the least item instead of sorting.
- Keep a queue index instead of shifting. Append text with `+=` instead of adding at the front.
- `koob run --profile .` shows time by line. `koob guide loop` gives counts. `koob build . -o app` optimizes with clang.

## Seeds and saves

```js
function roll(seed: int): int { return 1 + Math.floor(noise(seed) * 6) }
function save(n: int) uses Files { writeFile("score", String(n)) }
function load(): int uses Files {
  return fileExists("score") ? Number.parseIntOr(readFile("score"), 0) : 0
}
test("round trip", { Files: fake, Random: 7 }, () => {
  expect(load() == 0)
  save(roll(9))
  expect(load()).toBe(roll(9))
  expect(randomInt(6) < 6)
})
```

`noise(seed)` is pure, from 0 up to but excluding 1. `randomInt(n)` uses Random. Fake Files, Console, Clock or Random in tests.

## Components and input

```js
type App = { draft: string, item: string }
function start(): App { return { draft: "", item: "" } }
function Button(text: string, onPress: Handler): Html {
  return <button onClick={onPress}>{text}</button>
}
function view(app: App): Html {
  return <main>
    <input placeholder="Item" value={app.draft} onInput={e => app.draft = e.value} />
    <Button text="Add" onPress={() => app.item = app.draft} />
    <p>{app.item}</p>
  </main>
}
test("add", () => {
  let app = Page.type(start(), "Item", "Tea")
  expect(!Page.text(view(app)).includes("Tea"))
  app = Page.click(app, "Add")
  expect(Page.text(view(app)).includes("Tea"))
})
```

Handlers update state. Page tests need no browser. Build with `koob web . -o site`. For canvas and live play see `koob guide games`.

## Imports

Files share names until the first import. Then export and import across files, omitting the extension.

```js
// lists.koob
export function first<T>(xs: T[]): T { return xs[0] }
// main.koob
import { first } from "./lists"
test("first", () => { expect(first([3, 4])).toBe(3) })
```

## Common mistakes

Wrong | Right | Compiler message
--- | --- | ---
`fn f() {}` | `function f() {}` | there is no `fn` here: use `function`
`function f() { let mut x = 1 }` | `function f() { let x = 1 }` | what `let` names can already change, so leave out `mut`. Expected a name, found `mut`
`function f() { let xs = [] }` | `function f() { let xs: int[] = [] }` | say what it holds, as in `xs: int[] = []` or `xs: Record<string, int> = {}`
`function f() { const x = [1]; x.push(2) }` | `function f() { let x = [1]; x.push(2) }` | `x` can't change, and neither can anything in it. Declare it with `let`
`function f(x: int) { x++ }` | `function f(ref x: int) { x++ }` | `f` changes its own copy of `x`, and then drops it. Write `ref x` in front of its type to change the caller's variable
`function f(): int { return 5 / 2 }` | `function f(): int { return Math.floor(5 / 2) }` | the returned value should be int, and a division gives a number. Round it, as in `Math.floor(a / b)`
`function f() { if (1) return }` | `function f() { if (1 != 0) return }` | the condition should be boolean, but it is int. Compare it with a number, as in `x != 0`
`function f() { let x = [1].map((n, i) => n * 2) }` | `function f() { let x = [1].map(n => n * 2) }` | `map` gives its function one value, so it is `x => value`
`function f() { console.log(1) }` | `function f() uses Console { console.log(1) }` | `console.log` uses Console, but `f` doesn't say so. Add `uses Console` after its parameters and return type
`function f() { let x = new Map() }` | `function f() { let x: Record<int, int> = {} }` | there is no `new` here: write the value itself, such as `[]` or `{ x: 1 }`
