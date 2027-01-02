# If you know JavaScript

[GUIDE.md](../GUIDE.md) has the language and its whole library on one page. `koob guide` prints it, so an AI agent
needs nothing else to start.

These work as you'd expect: `const` and `let`, `function`, `for`, `for (const x of list)`,
`while`, `? :`, `` `text with ${values}` ``, `{ ...ball, y: 5 }`, `[...a, ...b]`,
`const { x, y } = point`, `list.map(x => x * 2)`, `filter`, `reduce`, `some`, `every`, `sort`,
`push`, `pop`, `Math`, `split`, `slice`, `padStart` and the like. Semicolons are optional.
Types are TypeScript's: `number`, `string`, `boolean`, `Ball[]`, `Record<string, Ball>`,
`type Mode = "idle" | "busy"`.

These are different, and most of them on purpose:

- **Objects and lists are values, not references.** `const b = a` is a copy, `===` (or `==`,
  which is the same) compares what is inside, and a function has its own copy of what it gets.
  Copies share memory until one of them changes, so they cost next to nothing. A snapshot of a
  whole game is `const saved = world`.
- **A function that changes its caller's variable says so**: `function fall(ref ball: Ball, seconds:
  number)`. The call is just `fall(ball, 0.1)` or `fall(world.balls[i], 0.1)`, and copies nothing. A
  function that changes its own copy by accident doesn't compile.
- **`const` covers everything inside.** With `const list = [1]`, `list.push(2)` is an error. Use
  `let` for what changes. In `for (const e of enemies) e.x += 1`, the change does reach the list.
- **There is `int` next to `number`.** Whole numbers are ints of 64 bits, and turn into numbers by
  themselves. `7 / 2` is `3.5`, and `Math.floor(7 / 2)` is an int. An int that gets too big stops
  the program. `let x = 0` is an int, so write `let x = 0.0` or `let x: number = 0` for a number.
- **Bit operations work on all 64 bits.** `x << 5 & 0xffffffff` cuts a number off at 32, and
  `Math.imul` is JavaScript's.
- **No `null` or `undefined`.** A wrong index or a missing key stops the program with the file and
  line. `counts[word] ?? 0` gives something else for a missing key, `word in counts` asks, and an
  `enum` can have a case for nothing.
- **Side effects are in the signature.** `function save(w: World) uses Files`. A function without
  `uses` always gives the same result for the same arguments, so its tests are cached until
  something that they reach changes. The effects are Clock, Random, Files, Console, Canvas,
  Sound and Engine.
- **An `enum` can hold values**, also of its own type: `enum Tree { Leaf, Branch(Tree, int, Tree) }`. `match` takes them out, and has to cover every case, so adding one
  shows where the code must handle it. Patterns can also be ints and strings.

  ```js
  enum Event { Quit, Hit(damage: int, who: string), Say(string[]) }

  const points = match (event) {
    Hit(damage, who) => damage + who.length
    Say(lines) => lines.length
    _ => 0
  }
  ```
- **Type parameters** work as in TypeScript: `function first<T>(xs: T[]): T`, `enum Option<T> { None, Some(T) }`,
  `<T extends { hp: int }>`. Each function is compiled for the types it is used with, so they cost nothing at run time.
- **Functions can take functions**: `function each<T>(xs: T[], f: (x: T) => void)`, called with `each(names, n => total += n.length)`
  or `each(names, greet)`. This is compiled for the function that it gets, too, so it is as fast as a loop.
- **Any function can be called with a dot.** `ball.fall(0.1)` is `fall(ball, 0.1)`. A program's own
  function takes the place of one of the library's with the same name.
- **Records keep their keys in order**, from low to high, so equal ones look the same everywhere.
- **Strings count bytes**, as UTF-8, so `"é".length` is 2. `s[i]` is the whole character that
  starts there, or `""` in the middle of one.
- **Files in a folder see each other**, so a small program needs no `import`. When one of its files has
  one, each file sees only its own names and what it imports. A function can have a space in
  front of its name: `function Combat.hit(...)` is called with `Combat.hit(...)`.
- There are no classes, `this`, closures that you can store, promises, exceptions, or `switch`.
  The compiler says what to use instead.

## What you get for that

- **Tests bring their own world.** `test("...", { Clock: 1000, Files: fake }, () => { ... })` runs
  against a clock that the test controls and files that exist only in memory.
- **Rules that nothing may break.** `never("a point is lost", (before: World, w: World) => w.score <
  before.score)` is tried by bots in hundreds of games, and the shortest way to break it is saved as
  a test. See below.
- **One number for a whole state.** `hash(world)` is the same on every machine.
- **The same bits everywhere.** Decimals, `Math.sin` and the rest give identical results inside the
  compiler, in an executable and in WebAssembly, so replays and lockstep netcode agree.
- **Mistakes stop the program.** Integer overflow and a wrong index are errors with a file and
  a line, never a wrong number. In `run` and `test`, the next lines show which calls led to the
  mistake. For a long chain of calls, you see the first six and last six, and how many are in between.
  Out of time or stack shows no calls. On Windows only integer overflow and division by zero can show them, and not always.
- **An optimizer that knows more.** Values and declared effects tell it what can't change, so it
  takes out checks, copies and calls that a JavaScript engine has to keep.
- **All cores without asking.** When the rounds of a loop, a `map` or a sum of ints don't depend on
  each other, and there is enough to do, all cores share them. The result is always the same as
  on one core, and so is the failure if there is one. In `stars.map(a => pulled(a, stars))` each
  round may read the whole list. Pages in a browser and code
  that runs inside a Rust program use one core.
- **Every value has a text.** `console.log(world)`, `${list}` and a failed `expect` show it the way
  you would write it in the code. `expect` also works outside of tests, and stops the program.
