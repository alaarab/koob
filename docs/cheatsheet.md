# Koob in one page

```js
type Unit = { hp: int, name: string }
function hit(ref u: Unit, damage: int) {
  u.hp = Math.max(0, u.hp - damage)
}
function main() uses Console {
  let u: Unit = { hp: 5, name: "Red" }
  hit(u, 2)
  console.log(`${u.name} ${u.hp}`)
}
test("damage stops at zero", () => {
  let team: Unit[] = [{ hp: 2, name: "Blue" }]
  const before = team
  hit(team[0], 3)
  expect(team[0].hp).toBe(0)
  expect(before[0].hp == 2)
})
```

Save as `main.koob`. Try each block separately. A folder includes every `.koob` file below it.
At file scope use `type`, `enum`, `function`, `const`, `test`, `never` or module declarations.
Put `let` and actions inside functions or tests. A test needs no main. Write `test("name", () => { expect(condition) })`.

- `koob new app` starts a project. Run commands inside its folder. `koob run .` calls main (above prints `Red 3`).
- `koob check .` checks types. `koob test .` runs affected tests, `koob test . --no-cache` runs all, `koob watch .` retests on save. Run tests after each edit.
- `koob map .` shows entry points. `koob map . hit --tests` finds affected tests. `koob guide` prints the longer reference.

## Values and calls

- `0` is signed 64-bit `int`, overflow stops. `+% -% *%` wrap around, for hashes and random numbers. `0.0` and `a / b` are floating `number`. Use `Math.trunc(a / b)` for integer division, `%` for remainder. Keep IDs as ints.
- `boolean` conditions, `true`, `false`, `!`, `&&`, `||`, `ok ? a : b`. `==` and `===` compare contents. Every assignment and ordinary argument copies, even nested lists. Shared memory lasts until a write.
- `const` freezes deeply. Use `let` for changes. To edit the caller's variable or field, declare `ref` only on the parameter. `u.hit(2)` means `hit(u, 2)`. To edit a private copy, start with `let copy = u`.
- Hot loops: reading an item is cheap, also as `const e = xs[i]`. Change it in place, `xs[i].hp--`, or through `ref`. Taking `const old = world` inside the loop copies the whole list each round. `koob guide` lists the costs.
- Define `function inc(x: int): int { return x + 1 }`. Omit the result type for no value. Pass functions as parameters (`f: (x: int) => int`) or inline (`xs.map(x => x + 1)`). You cannot store them. Top-level constants are computed once.
- Declare effects after the result type, e.g. `function read(): string uses Console { return readInput() }`. Callers must declare them too. Combine as `uses Console, Files`.

## Choices and collections

```js
enum Move { Pass, Add(int) }
function points(m: Move): int {
  return match (m) { Pass => 0, Add(n) => n }
}
function first<T>(xs: T[]): T { return xs[0] }

test("scores", () => {
  const moves = [Move.Pass, Move.Add(3)]
  let scores: Record<string, int> = {}
  for (const m of moves) scores["a"] = (scores["a"] ?? 0) + points(m)
  expect("a" in scores && scores["a"] == 3)
  expect(first(Object.keys(scores))).toBe("a")
  delete scores["a"]
  expect(scores.length == 0)
})
```

- Cover every case or finish with `_ => value`. Also match strings or ints. Use an enum for missing data. No null or exceptions.
- Map keys are strings, ints or enum cases without payloads. `Object.keys(m)` and `Object.values(m)` follow ascending keys. Missing keys and bad indices stop execution. Guard reads with `in` or use `??` for a missing key.
- `for (const u of team) u.hp++` writes through to a mutable list. `xs.push(x)`, `xs.pop()`, `xs.splice(i, count)` change it. `slice(i, end)`, `filter`, `map`, `sort()`, `sortBy(x => -x.hp)` give new lists in expressions. A standalone `xs.sort()` sorts in place. `findIndex(x => x.id == id)` returns -1 on a miss. Also `some`, `every`, `includes`, `sum(x => x.hp)`, `join(",")`.
- `string` length and indices count UTF-8 bytes. `for (const c of s)` reads characters. Use `s.lines()`, `words()`, `split(",")`, `trim()`, `startsWith`, `includes`, `slice`. Guard `parseInt(s)` with `isInt(s)`. `Number.parseIntOr(s, 0)` returns 0 on invalid text or overflow.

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

`noise(seed)` is pure, from 0 up to but excluding 1. Use `noise(seed + i)` for successive draws. `randomInt(n)` uses Random. Tests can fake Files, Console, Clock and Random. For whole states in a Rust host use `state.save()?` then `script.restore(&bytes)?`.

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

Handlers update state. Page tests need no browser. For a canvas, update at 60 Hz. Use `koob web . -o site` to build either page.

```js
type World = { x: number }
function start(): World { return { x: 0 } }
function update(ref w: World, input: Input, seconds: number) {
  if (input.right) w.x += 60 * seconds
}
function draw(w: World) uses Canvas {
  clear(0)
  rect(w.x, 10, 8, 8, 0xffffff)
}
test("right", () => {
  let w = start()
  let input = noInput()
  input.right = true
  update(w, input, 1 / 60)
  expect(w.x == 1)
})
```

## Imports

All files share names until the first import. Then export and import across files, omitting the extension. These two files form one program.

```js
// score.koob
export function double(n: int): int { return n * 2 }
// main.koob
import { double } from "./score"
test("double", () => { expect(double(3)).toBe(6) })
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
