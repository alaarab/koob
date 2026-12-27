# Koob in one page

Syntax like TypeScript. A program includes nested `.koob` files. Keep these examples in separate folders.
`koob test .` checks edits, `koob watch .` repeats on save, `koob map .` lists entry points.

## Games

```js
const TITLE = "Jump count"
const WIDTH = 320
const HEIGHT = 180
type World = { y: number, jumps: int }

function start(): World { return { y: 170, jumps: 0 } }
function update(ref w: World, input: Input, dt: number) {
  if (input.fired || input.tapped) {
    w.y -= 40
    w.jumps++
  }
  w.y = clamp(w.y + 60 * dt, 10, HEIGHT - 10)
}
function draw(w: World) uses Canvas {
  clear(0x152030)
  circle(160, w.y, 10, 0xffcc44)
  label(160, 20, 16, 0xffffff, `Jumps ${w.jumps}`)
}
test("Space lifts once", () => {
  let w = start()
  update(w, { ...noInput(), fire: true, fired: true }, 1 / 60)
  update(w, { ...noInput(), fire: true }, 1 / 60)
  expect(w.y).toBe(132)
  expect(w.jumps == 1)
})
```

- Keep all three `update` parameters even when unused. No `uses` on `start` or `update`.
  `dt` is 1/60 s. `w = start()` resets the world. `noise(seed)` gives repeatable numbers in [0,1).
- Built-in `Input` has `left right up down` (arrows/WASD held), `fire` (Space held), `fired` (Space just pressed),
  `input.keyDown("E")` for letters/digits. Pointer `x y` in canvas pixels, `touching` held, `tapped` just pressed. `second` has these four fields.
- Canvas starts at top left, y increases down. `clear(color)`, `rect(left,top,width,height,color)`,
  `circle(x,y,radius,color)`, `line(x1,y1,x2,y2,width,color)`, `pie(x,y,radius,from,to,color)` in radians,
  centered `label(x,y,size,color,text)` and `picture("file.png",x,y,width,height,angle)`. Colors use `0xRRGGBB`, `rgb(r,g,b)`, `fade(color,opacity)`.
  Optional `function sound(w: World) uses Sound` calls `tone(fromHz,toHz,seconds,volume)` after ticks.
- `koob play .` reloads on save. `koob web . -o page` builds for browsers. Try `koob drive . replays/jump.play` with two lines,
  `0 press Space` then `1 expect world.jumps == 1`. Tests run `replays/*.play` headlessly.
- `never("off screen", (w: World) => w.y < 0)` makes tests seek a failing replay.
  For custom moves use `step(ref w: World, input: Move)` and `bot(w: World, seed: int): Move`.

## Programs

`koob new` creates, tests and runs a game. `koob new app` starts a CLI project. `koob run .` calls `main()`. `koob build . -o app` builds it.
Memory defaults to half of RAM. Set `MAX_MEMORY` in GB.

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

## Values and control flow

- Annotate parameters and nonvoid results. Top-level data constants and trailing defaults (`n: int = 1`) must be scalar literals.
  Types include `type Mode = "idle" | "busy"`, `boolean`, `string`, `int`, `number`, `T[]` and `Record<K,T>`. Type empty lists (`let xs: int[] = []`).
- `let b = a` cheaply copies nested data. `const` freezes it deeply. `==` and `===` compare contents. NaN differs from itself. Use `{ ...p, x: 1 }`, `[...xs, x]`, `const { x, y } = p`, `const [a, b] = xs`.
- Return changed copies, or declare `function hit(ref p: Player)` and call `hit(w.players[i])`.
  `ref` takes a `let`, another `ref` or part of either. `x.f(y)` calls `f(x,y)`.
- Boolean conditions. `if else while break continue`, `for (let i = 0; i < n; i++)`. One variable per `let`.
  `for (const x of xs) x.hp--` changes list items. Iterating text gives characters.
- No null, undefined, classes, exceptions, regex, switch, async or for-in. Use enums for absence or errors.
  Guard invalid indexes and missing keys to avoid stopping, e.g. `m[k] ?? fallback`.
- Arguments run once, left to right. Assignments, `push` and `splice` evaluate the destination first and check it at the write.
  `&&`, `||` and `?:` skip unneeded expressions.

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

## Numbers

`0` is signed 64-bit `int`. `0.0` is `number`. Mixed comparisons promote to number. Keep IDs as ints beyond 2^53
(2^24 with `const FLOAT_BITS = 32`). `int(x)` truncates, clamps overflow, maps NaN to zero.
`/` returns number. `1 / 0` gives `Infinity`, `-1 / 0` gives `-Infinity`, `0 / 0` gives `NaN`.
`Math.trunc(a / b)` and `Math.floor(a / b)` give exact integer quotients of ints. `%` follows the dividend's sign.
Integer overflow and integer division by zero stop execution. `& | ^ ~ << >>` operate on 64 bits. Mask for 32.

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

Recursive types need an enum, list or map. Match enums, booleans, ints or strings exhaustively, e.g. `match (s) { "a" | "b" => 1, _ => 0 }`.
Lowercase names bind values. Qualify lowercase cases (`Outcome.win`). No nested patterns.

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

Functions, types and enums specialize per type, inferred or explicit (`empty<int>()`). `T` supports copy and equality.
Use `<T extends int | number>` for arithmetic, `<K extends int | string>` for keys. Pass functions as names or untyped arrows.
Captures can change, effects reach the caller. No stored functions.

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

All files share names until any file imports. Then each sees its definitions and imports only.
`export function hit(...)`, `import { hit, Player as P } from "./rules"`. Relative paths, no extension. Cycles work.
Keep entry points in one file that nobody imports.

## Library

- Lists have `length`, `push(x)`, `pop()`, `shift()`, `splice(i,count,...items)` (statement), `slice(from,to)`, `at(-1)`.
  Negative positions in splice, slice and at count from the end. `indexOf(x)` and `findIndex(x => ...)` return -1 on miss.
  `includes` finds NaN. `map filter some every sum forEach` take one item per call, no index. `reduce((a,x) => ...,start)`, `join(",")`.
- `sort()`, `sortBy(x => -x.score)` and `reverse()` change the list as statements, give copies as expressions.
  Stable sorts accept numeric or string keys, or `sort((a,b) => b.score - a.score || a.name.localeCompare(b.name))`.
- Map keys are int, string or payload-free enums. Use `k in m`, `m[k] = v`, `delete m[k]`, `m.length`.
  `Object.keys(m)` and `Object.values(m)` follow ascending key order. Insert that way to avoid shifting entries.
- UTF-8 strings count and compare bytes. `s[i]` gives the character starting there or `""` in mid-character.
  `slice` takes characters starting in range. `split("")` gives characters. `length slice substring charAt charCodeAt indexOf includes`
  `startsWith endsWith split lines words trim replace replaceAll repeat padStart padEnd toLowerCase toUpperCase`.
  Case and `isLetter isDigit isSpace` are ASCII. `String.fromCodePoint(n)` replaces invalid scalars with �.
- `isInt(s)`, `isNumber(s)` guard `parseInt(s)`, `parseFloat(s)`. `Number("bad")` gives `NaN`. `Number.isNaN(x)`,
  `String(x)`, `x.toFixed(2)`, `hash(x)`. On `Math` use `PI floor ceil round trunc abs min max sqrt pow sin cos tan atan2 exp log hypot sign imul`.
  `clamp(x,lo,hi)`, `lerp(a,b,t)` and `distance(x,y,u,v)` return `number`. `remainder(a,b)` returns nonnegative `int`.
- Declare effects on every caller, e.g. `function load(): string uses Console, Files`.
  **Console** has `console.log(a,b)`, `console.error(s)`, `args()`, `readInput()` (all stdin).
  **Files** has `readFile(path)`, `writeFile(path,text)`, `fileExists(path)`, `isTextFile(path)`, `listFiles(dir)`.
  Input and files must be UTF-8. **Clock** has `Date.now()`, `sleep(ms)`. **Random** has `Math.random()`, `randomInt(n)`.
- `declare function probe(x: int): int { return 0 }` supplies a fallback for Rust. Callers add `uses Engine`.
  Tests can isolate effects, e.g. `test("load", { Files: fake, Clock: 1000, Random: 7 }, () => { ... })`. Use `real` for actual effects.
- Avoid function names matching effectful builtins or `String Number sort hash has get int isInt parseInt isNumber parseFloat noise toString`.

## Pages

```js
type App = { count: int }
function start(): App { return { count: 0 } }
function view(app: App): Html {
  return <button onClick={() => app.count++}>Add {app.count}</button>
}
test("click", () => {
  const app = Page.click(start(), "Add 0")
  expect(Page.text(view(app))).toBe("Add 1")
})
```

Use `onInput={e => app.text = e.value}` and `<Row key={x.id} item={x} />` for `function Row(item: Item): Html`.
`Page.type(app,label,text)` and `Page.press(app,label,key)` return state. `Page.html(view(app))` returns HTML. CSS loads automatically.
