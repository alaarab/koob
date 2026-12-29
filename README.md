# Koob

[Cheat sheet](docs/cheatsheet.md) (`koob guide --short`) · [Full guide](GUIDE.md)

A small typed language for games, web pages and tools, written like JavaScript and TypeScript. Tests rerun
within milliseconds of a save, and the same program runs at once, as an optimized executable, as
a web page, or inside a Rust program.

It saves time between an edit and its result: 15 to 60 ms from a save to the finished tests in a project of about 36,000 lines, where
`cargo test` takes 1.3 to 1.4 seconds. That project is generated, not a real game. The code itself doesn't always run
faster than Rust. Of 14 small programs, built with Koob and compared with ordinary Rust on one core, five are faster, three about the same, and six take 1.1 to 1.8 times
as long. Compared with Rust that uses all 4 cores, two are faster, four about the same, and eight take 1.1 to 6.9 times as long. The tables are under [Speed](#speed).

```js
type Ball = { y: number, speed: number }

function fall(b: Ball, seconds: number): Ball {
  b.speed += 9.8 * seconds
  b.y += b.speed * seconds
  return b
}

test("a ball falls 4.9 meters in a second", () => {
  let b: Ball = { y: 0, speed: 0 }
  for (let i = 0; i < 1000; i++) b = fall(b, 0.001)
  expect(Math.abs(b.y - 4.9) < 0.01)
})
```

## Try it

Needs Rust, on Linux, a Mac or Windows. `build`, `web` and `play` also need clang, and the last two need
lld. On a Mac those two need Homebrew's `llvm` and `lld`, because Apple's clang can't build for browsers. On
Windows the compiler itself needs LLVM's `clang-cl`.

```
cargo build --release
target/release/koob new
```

`koob new` makes a puzzle in `game`, runs its tests and plays the first two moves in your terminal.
Each digit flips a light and its neighbours. At the prompt, press one more digit and Enter to light
all seven. With input or output redirected it finishes automatically. Try your own moves with
`koob run game 14`.
To play with taps and see changes on save, run `koob play game` and open the address it prints.
Use `koob new FOLDER --game` to choose another new or empty folder.

```
target/release/koob test examples/squeeze
target/release/koob watch examples/squeeze
target/release/koob play examples/squeeze             # then open the address it prints
target/release/koob web examples/squeeze -o page      # open page/index.html
target/release/koob run examples/count .
target/release/koob new my-app                       # start a command-line program
target/release/koob build examples/count -o count
cargo run --release --example engine
```

On x86-64, an executable from `koob build` needs a processor with x86-64-v2, which Intel has had since about 2009 and AMD since 2011.
An older one stops it with "illegal instruction".

- `examples/squeeze` is a game for touch and mouse. Its tests include a player that plays it.
- `examples/rocks` is a game for two thumbs, or a keyboard and a mouse, with pictures.
- `examples/swarm` has 20,000 bugs on screen that push each other away.
- `examples/todo` is a web page with a list of things to do.
- `examples/count` counts the lines of code in a folder.
- `examples/json` reads a JSON file and shows a part of it, neatly laid out.
- `examples/four`, `examples/warehouse` and `examples/twentyone` are games to play in a browser or with arguments.
- `calendar`, `csv`, `diff`, `index`, `life`, `queue`, `routes`, `runoff`, `schedule`, `split`, `stack` and `wrap`, also in `examples`, are small programs for
  the command line, each with tests.
- `examples/engine` is a program in Rust that runs Koob rules, takes snapshots, goes back in
  time, and takes over new rules while it runs.

## Where the time goes

On Linux and macOS, `koob run --profile PATH [ARGUMENTS]` and `koob test --profile PATH`
print a profile to standard error. The test profile covers the `test` blocks, including
those that passed last time. It leaves out games played by bots. The first
line gives elapsed time and the number of CPU samples. Each percentage is a share of
all samples, across cores. After 100 samples, the first suggestion points to the busiest
known line in your code, counting its direct runtime calls too. Try the change and profile
the same input again. The rows below count those calls separately.
The busiest lines appear beside their function, even if it
was copied into its caller. Work whose line isn't known shows only its function, and
library work shows the calling line only if there is just one. `unknown` is time in
neither, for example while cores wait for each other.
Some systems take only about 100 samples for each second of CPU time, so let it run for
a few seconds.
Waiting for input uses little CPU, and a short run can finish before the first sample.

## If you know JavaScript

[GUIDE.md](GUIDE.md) has the language and its whole library on one page. `koob guide` prints it, so an AI agent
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

## Games

A game is three functions, and a fourth for sound if you want it:

```js
function start(): World
function update(ref world: World, input: Input, seconds: number)     // no side effects
function draw(world: World) uses Canvas
function sound(world: World) uses Sound
```

`play` serves the game on this computer and changes it on every save, about 0.2 seconds later.
The page keeps the player's input and plays all of it again with the new code, which takes half
a second for an hour of the example, so the game goes on from the same moment. Drag the bar to go
back in time, and press Play to go on from there. When the code fails, the game waits, and goes
on from the step that failed once you save a fix. Escape pauses, `[` and `]` go one step back
and forward, and Backspace starts again. A game that never returns from `update` freezes the page.

`const FLOAT_BITS = 32` makes every `number` of a program 32-bit, with the same results as
Rust's `f32`.

`update` runs 60 times a second on every screen. The constants TITLE, WIDTH and HEIGHT set up
the page. M turns the sound off.

`picture("ship.png", x, y, width, height, turn)` draws an image file from the game's folder, with
its middle at x and y. The page holds the files itself. `input` has the arrow keys, WASD and Space,
`input.keyDown("E")` for any other letter or digit, and `input.second` for a second finger.

### Without a window

`drive` plays a game from a short script, for tests and for AI agents. A minute of `examples/rocks`
takes about a millisecond.

```
koob drive examples/rocks script.txt
```

```
0    hold D
0.5  release D
1    touch 700 100
     always world.score >= 0
3    picture three.png
     until world.score >= 2
+0.5 show world.score, world.ship
     set world.score = 100
```

Expressions can use everything that the game defines. `koob drive examples/rocks` lists the
commands. In the page of `play`, Copy script gives you what you just did as a script, which comes to
exactly the same state. The first command, `chance N`, records the seed. A `start` function that
declares `uses Random` gets the same sequence from `randomInt` and `Math.random` when replayed
by `drive`, `test` or `impact`. Keep `update` free of effects.

### Rules that a game can never break

```js
never("the ship leaves the screen", (w: World) => w.ship.x < -10 || w.ship.x > W + 10)
never("a point is lost during a game", (before: World, w: World) => isPlaying(before) && w.score < before.score)
```

A rule gets the state after a step, or the states before and after it. `koob test` lets bots play
until they broke a rule, stopped the game with a mistake, or did a fixed amount of work, which is up to
1,000 games and about half a second. Then it takes away all input that doesn't matter, and shows
what is left:

```
FAIL never "more than 5 rocks"
  examples/rocks/rocks.koob:304: this was true after 53 steps
  To see it again: koob drive examples/rocks examples/rocks/replays/more-than-5-rocks.play
    0.00 input { ...noInput(), second: { x: 780, y: 223, touching: true, tapped: false } }
    0.88
```

The file in `replays` is a script like the one above, so it can also show values and save pictures.
A recording that can't be read or parsed fails the test with its path. Empty files and comments
alone fail too. Write `0` to check just the initial state. Generated recordings have a
`# recording` header and a `# end recording` line so a cut-off file fails even at a command
boundary. You can add expectations after that line. A hand-written script can omit the markers.
In that case a cut at a complete command is indistinguishable from a shorter script.
`koob test` plays it again from then on, and it passes once the rule holds. Results are cached
like those of tests.

### What if a command arrives late?

Run `koob test examples/orders`. The [test library](examples/orders/orders.koob) tries
each named event once at most, in every nonempty order through the given length.

```js
orders("beacon", [Event.Queue, Event.Restart, Event.Deliver], 3, start(), step, valid)
```

The [beacon](examples/orders/beacon.koob) tries 15 orders (3 + 6 + 6).
The client makes a command from the round and target it saw. The receiver compares both
with the current address. Change its check to `cmd.seen.target == b.address.target`
and a delayed command lights the beacon in a fresh round. The test prints the shortest
failure and writes a replay in the working directory.

```text
beacon: tried 15 orders up to 3 events
shortest failure: [Event.Queue, Event.Restart, Event.Deliver]
saved beacon.play
```

Run `koob drive examples/orders/beacon.koob beacon.play` before and after the fix.
The [parcel](examples/orders/parcel.koob) tries 4 orders. Comparing only the round
lets a replacement parcel get the first one's label. Both tests also require timely
delivery to work. These searches cover just the listed events and lengths.

To use the library, import `orders`, give the test real Console and Files access,
and supply a deterministic `start()`, `step(world, event)` and `valid(world)` under
those names for the replay. Use two or three distinct, plain enum cases and a limit
from one through the event count. Return false from `valid` for a bad state.
A different recording with the same name gets a numbered suffix.
See [what could belong in the test runner](examples/orders/README.md) for a design sketch.

### Where is a rule used?

`koob map .` shows the entry points, files and tests in at most 32 lines and
4 KiB. Large projects get counts and a notice of what was left out. Look up
one name to get its full set of direct callers.

```text
$ koob map . step --tests
./rules.koob:12  function step(w: State, input: Move): State · no effects
  used by simulate  ./round.koob:9 (use ./round.koob:14)
  test "last move"  ./tests/round.koob:3
  recording ./replays/close.play:5
```

Look up a function, type, constant, import alias or quoted rule title. If
several files have their own `step`, each gets a separate answer. The first
location on a caller line is its declaration. The second, when present, is
the use. Map shows declared effects separately from those that callbacks
can add in the checked program.

`--tests` follows calls backwards, including through other functions. Put
a test in any source file under the project directory. The compiler also
follows imports outside it. Recordings come from `replays/*.play`. Map checks
their script expressions and reports the first possible matching line, including
implicit calls at startup, on a step or when drawing. It runs neither the tests
nor the game. A bad script can prevent a complete answer.

These are possible paths. A branch may never run. Some type uses come from
names in a declaration and can include unrelated fields. Calls from Rust,
data read from files and moves absent from the recordings can escape the map.
Keep running the tests. For large directories the command can write
`.koob-map-cache`. It checks all source paths and contents before reuse.
Add `--no-cache` last for a single whole-program check without the index.
See [the search comparison](bench/map.md) for reading sizes and timings.

Before combining branches, run `koob map . --join LEFT RIGHT` with two local
Git revisions. It compares each tip with their common ancestor, lists both
locations of a possible collision and exits nonzero on a match or an error.
It reads committed changes under the directory without changing the checkout.
It checks top-level names, fields and enum cases within a type, test and rule
titles, and literal integer or text values for tags, ids and names. For example,
`const MOVE_TAG = 17` and `{ tag: 17 }` on different branches can collide.
The key words are case insensitive and can be separated by underscores or dots.
Independent modules or moved definitions can give false alarms. Computed
values, outside imports and uncommitted changes can be missed. Check the
combined program too.

### Which replays changed?

Run `koob impact .` in a game with scripts in `replays/*.play`. It remembers the first run in which
all the scripts passed. Edit a rule and save. Even when every expectation still holds, you can see
a difference that lasted only one step.

```text
rules.koob:8: edited const GRAVITY  ·  koob map . GRAVITY --tests
replays/tap.play: first difference at tick 26, different final state
  world.players[0].score: 43 -> 42
1 of 1 replays changed, 0 not compared
```

The line points to an edited definition. The comparison can't tell which edit caused the
difference or what would happen after a move that no replay tried.
Tick 0 is the result of `start()`. Impact compares the actual values there, after each step
(60 per second) and after each `set`. It matches fields and enum cases by name.
It compares map keys in the order returned by `Object.keys`. Reordering enum cases
can change that order even when each key still has the same value. Impact also
compares a pure `result(world)` function when present, the canvas size and commands from
`draw(world)`, and console output such as `show`. Automatic draws leave the clock and random
sequence alone. The report gives the first differing path and values for each recording.
The final state is the last world in the script. A script can choose its next input from the
world, so the same script can make different moves.

Pictures are drawn without writing files. Impact compares the picture filename and placement.
It doesn't compare the image files themselves, browser rendering, audio or frames between ticks.
Keep running `koob test` for tests and bot searches.

Impact reports added, edited and removed declarations, including changes to imports.
A removal points to its old location in the baseline.
The baseline stays in memory until you stop the command. An added, removed or edited script
is reported separately. A failure can still show the first difference up to that point.
Each script has the replay test's two-second run limit and room for 65,536 samples
with up to 64 MiB of data and 500 nested lists. Finding the changed field can descend
through 1,024 nested values. The baseline holds up to four million
samples and 512 MiB of data in all. Reaching beyond these limits fails the comparison.

Short scripts share a compiled driver in batches of up to 512. Each still starts a fresh
game. A script that fails to compile is isolated so its neighbours can still run.
On Linux, `python3 bench/impact_many.py target/release/koob 5 rocks` times the baseline
and five edits through the final report for 500 two-second recordings.

For a single comparison, `koob impact . --against ../before` runs the earlier version first.
Each version has its own `replays` folder beside the source file or inside the project folder.
Use the same filenames and contents. The exit status is 0 for matching runs, 1 for differences
and 2 for an incomplete comparison, including failures and missing scripts.

### Playing with bots

Bots press keys and touch the screen at random. If the game has `function bot(world: World): Input`,
every second game is played by that one, with moments of random input in between. A `seed: int` as a second
parameter gives it chance, through `noise(seed)`, `noise(seed + 1)` and so on, up to 63.

This also works for rules without a screen, such as those of a server: `start(): State`,
`step(state: State, input: Command): State` and `bot(state: State, seed: int): Command`, with any types.

`koob drive examples/rocks --random 10000 --seconds 120` lets the bots play for longer, and `--always
"world.score >= 0"` adds a rule for once.

A frame is one list of shapes and one call to WebGL 2, however much is on screen. The page uses
Canvas 2D when WebGL is unavailable or the browser reports a software renderer such as SwiftShader.

## Web pages

A page is two functions, and HTML is a value like any other:

```js
type App = { count: number }

function start(): App { return { count: 0 } }
function view(app: App): Html {
  return <main>
    <h1>{app.count} clicks</h1>
    <button onClick={() => app.count++}>One more</button>
    {app.count > 9 && <Praise count={app.count} />}
  </main>
}
function Praise(count: number): Html { return <p>{count} is a lot.</p> }

test("clicking", () => {
  let app = start()
  app = Page.click(app, "One more")
  expect(Page.text(view(app))).toBe("1 clicks One more")
})
```

- A handler changes the state, whichever component it is in. There are no hooks, no `setState` and no
  rules about when something runs. `e => app.text = e.value` gets the event.
- A component can take a function, as in `<List items={app.items} row={x => <li>{x.name}</li>} />` with
  `row: (x: Item) => Html`. What starts with `on` is a handler instead, for later.
- After each event, `view` says what the page should be, and only what differs changes in the
  browser. Components whose arguments stayed the same aren't called at all, without a `memo`.
- `key={x.id}` in a list keeps each element with its item when the order changes.
- The innermost element that listens for an event gets it, and nothing else does.
- Tests need no browser. `Page.click`, `Page.type` and `Page.press` find an element by its text, its
  label or its placeholder, and `Page.html` and `Page.text` show the page.
- `play` shows each save about 0.3 seconds later, with what you did on the page done again.
- All `.css` files in the folder are part of the page.

There is no routing, loading from a server, timer or storage for pages yet.

## In an editor

Start `koob editor` over standard input and output. Open a folder as one program, including
its subfolders. Koob checks your changes while you type, using unsaved edits in place of files on disk.

- Hover over a name for its type or signature. Jump to the definition, list uses, or rename
  across files. Renaming an import alias keeps the exported name. Renaming an export keeps
  existing aliases. Open a folder that includes all callers. For a shared name, the editor
  checks each program that reads a changed file before and after the proposed edits. For a local
  variable, it checks just that program. The same goes for a parameter, unless its function is
  exported and a tag such as `<Card title="Koob" />` in some file could name it. Then it checks each program too.
  A local can have the same name as an unrelated field.
  If a name would refer to a different definition, a caller would break or a link or unreadable
  file prevents a safe check, the editor stops and tells you where. Review callers outside the
  workspace separately.
- Type a dot to see list operations, map members or the fields of a record. For example,
  `names.` on a list of strings offers `join`, and `counts.` on a map offers `keys` and `values`.
  Suggestions work inside `${...}` and while writing a loop condition such as `for (let i = 0; i < names.`
- Use Quick Fix on a marked mistake. Where the compiler can identify the edit, it can fix
  a typo, add an import or a missing effect, change `const` to `let`, or add `ref`.
- Turn on inlay hints to see **passed** or **failed** next to a test. A failure also marks
  the line that failed. Tests that use real effects never run automatically here.

See [editor timings](bench/editor.md) for the first jump, full check and subsequent edits
in programs of 1,000 to 200,000 lines.

`editors/vscode` is the extension for VS Code. `npm install`, `npm run package` and
`code --install-extension koob.vsix` install it. The setting `koob.path` says where the compiler
is. Any other editor that knows the Language Server Protocol can run `koob editor` for files that
end in `.koob`.

## From Rust

Use `Script::load` and `Script::load_with` only for trusted code. Rules can read and write files, wait for
input or sleep with the permissions of the host program. The step limit cannot interrupt those operations.
`Script::load_restricted` rejects rules that declare effects, including in imports and on reload.
It still compiles native code, follows imports and shares the host's memory. Run untrusted rules in a
separate process with its own file permissions and resource limits.

`Script` in `src/script.rs` loads a file or folder, calls its functions, and reads and changes
their values by path. A `Vec` becomes a list. `reload` compiles again after a save, and `adopt` carries the running
state over to the new code. After a mistake each `reload` compiles again, so ask a few times each second, not for every picture.
In a path, `keys` and `values` are the lists of a map, which can only be read, so Rust can't reach entries with these two names. `limit` stops a script that never returns, after the same number of
steps on every machine. `save` turns a value into bytes for a file or another computer, and `Script::restore` reads them, also
after the code has changed. Each `Script` has memory of its own, so a server can run one for each match, all
at once on several threads.

Calls and loop rounds count against `limit`. Some long operations count too, including formatting,
text search, text concatenation, list comparison and sorting. Comparing equal lists or texts costs the
same after a save and restore. Parsing an integer, moving map entries and copying a shared list on
a write can still take time without using steps. A call that runs out of steps reports `took too long`.
The next call starts with the full budget.

Passing, returning or storing a text costs no extra steps. An append makes a text. Appending to that one again
in the same call, while nothing else holds it, costs one step for every 256 bytes added, also deep in a state, as in
`s.docs[0].sections[0].body += line`. Every other append counts both parts and rounds down to whole blocks of 256 bytes.
So the first append in each call pays for the whole text once. That includes a text that `slice`, `join` or
another function just made, and one that another variable, list or older state holds too. Putting a piece in front, returning `s + x`
from a function, writing `xs[0] = xs[0] + x` and returning `{ ...b, out: b.out + x }` from a
function all copy the growing text. In a long loop, use `s += x` or gather the pieces and join once.

A shared tree can have many more paths than nodes. Adoption copies each shared list once.
Formatting writes each occurrence and counts eight steps per 64 bytes of output.
Hashing visits every path, and each item of a list counts as a step of `limit`, as does each
eight bytes of a text in one. In Rust,
`value.try_hash(limit)` returns `None` if the budget runs out. `value.hash()` has no limit.

`declare function raycast(from: Vec3, length: number): number { return -1 }` is a function that the
program around the code can put its own in place of, with `Engine::give` and `Script::load_with`. Calling it
`uses Engine`. Tests use what is written there. `Value::read` and `Value::write` copy whole lists, or one field
of all their items. With `""` as the path, that is the value itself, such as a list that a function returned.
`Script::quick` compares types once. A [scalar increment](docs/research/inside-rust.md) took less than 0.1 microseconds per call. A slice in `quick::<(&[Item], i64), i64>("pick")` becomes a list the rule can keep
or change. Each call copies those items.

For a read-only decision per unit, [borrow Rust rows and replay a wave](docs/research/borrowed-rows.md).
`RowRule::<Unit>::load_for::<12>` and `built_rows!("pick", Unit)` read the same structs in place.
One batch takes the units, a window of neighbour indices for each decision and a slice for the answers.
The companion derive supplies the type declaration and field offsets. Edit the rule with the headless
[example](bench/inside/examples/targets.rs) running to see the first decision that changes.

A state with lists inside of lists goes in and out as a `Value`, without a copy, and a `Vec` takes a list that comes back:
`quick::<(Value, &[Event]), (Vec<Hit>, Value)>("step")` for `function step(ref world: World, events: Event[]): Hit[]`. What the function
returns comes first, and then its `ref` parameters. To keep an older state, pass a clone. A call that fails takes the state it got with it.
These go by the order of fields. With a struct from `koob::fields!` in Rust the names have to be the same too, so fields that
change places are an error and not a wrong number. An enum in Rust comes from `koob::cases!`, and has to have the cases of the one
in the code. Only a `koob::UncheckedCase` takes the number of a case, and notices nothing if two of them change places.
A rule that is called often should get a small `limit` of its own: a call
that never ends takes about 0.2 seconds with the usual one, and microseconds with 10,000.

To find out whether the compiler or a rule is wrong, set `SKIP_OPTIMIZER=1` for the build of the program, or when it runs if it loads
its rules live. The code then does the same without the optimizer, only slower. Play a recorded match both ways and
compare the `hash` of the state after each tick. Raise `limit` for that, since such code takes more steps.

### In browsers and on phones

There a program can't load code, so its build script makes the code a part of it:

```toml
[build-dependencies]
koob = { git = "https://github.com/alaarab/koob", default-features = false, features = ["build"] }
[dependencies]
koob = { git = "https://github.com/alaarab/koob", default-features = false }
```

```rust
// build.rs
koob::build::folder("rules", "rules").unwrap_or_else(|e| koob::build::stop(&e));
// the program
let rules = Script::built(koob::built!("rules"), Engine::default())?;
```

The rest of `Script` is the same, except that `reload` finds nothing new. A mistake in the code still comes back as
an error with the file and line, and `limit` stops at the same step. Every `declare function` needs one from
the program. With the feature `compiler`, which is on unless you turn it off, a program on a computer can load code
too, so a game can load its rules while you write it and build them in when it ships.

`tests/built` runs the same code live and built in and compares all results, down to the last bit. GitHub runs it for
each change on:

| System | What runs it |
| --- | --- |
| Linux | x86-64 and ARM |
| macOS | Apple and Intel processors |
| Windows | x86-64 |
| Browsers | Chromium, Firefox and WebKit |
| Android | the emulator, x86-64. For ARM phones it is only built. |
| iOS | the simulator, x86-64. For real iPhones it is only built. |

## Checks

`python3 tests/run.py` runs everything in half a minute: the tests, random programs compared
with Python, copies that have to stay copies in checked memory, random edits with and without the cache, saves at random moments under `watch`,
12,000 steps of the game compared between the compiler, an executable and WebAssembly, and, with
PLAYWRIGHT set, a real browser that plays while the code changes.

GitHub runs all of it for each change on Linux, and without the real browser on a Mac with an Apple processor. On Windows checked memory
and `rename.sh` are left out too. On a Mac with an Intel processor only a part runs: the tests that are written in the
language, code that is loaded live and built in, the tests for Rust, and one executable. The random programs don't run there.

## Speed

On 4 cores, for the same generated project in each language (36,000 to 41,000 lines, 2,000
tests). Time from saving a one-line edit to the test results:

| | Koob `watch` | `go test` | `cargo test` |
|---|---|---|---|
| A function that one test reaches | 15 ms | 360 ms | 1,281 ms |
| A function that 545 tests reach | 60 ms | 6,829 ms | 1,399 ms |

`python3 bench/generate.py OUT 100 koob`, then `python3 bench/edit_loop.py target/release/koob OUT 5`.

An optimized executable of 2,000 generated functions (36,000 lines) on an Apple M4, in seconds:

| | Koob `build` | `cargo build --release` |
|---|---|---|
| All of it | 2.0 to 2.4 | 5.9 to 6.2 |
| After a change to one line | 0.4 | 4.8 to 6.1 |

The Rust is one crate there. Split into several, a change would take less. Koob keeps the pieces that didn't change in the user's folder for caches.
Run `python3 bench/rebuild.py target/release/koob` for a clean build, an edit and an unchanged build, or add `--perf` on Linux for instruction and cache counts.

Running time in `bench/speed`, in milliseconds:

| | Koob `build` | Koob `run` | Rust `-O` | Go |
|---|---|---|---|---|
| fib(40) | 767 | 692 | 378 | 682 |
| Collatz up to 3 million | 1,212 | 1,620 | 651 | 1,115 |
| 1,000 enemies, 20,000 ticks | 279 | 270 | 190 | 288 |
| The same with 8 ticks of rollback, 1,000 ticks | 120 | 117 | 88 | |

`python3 bench/suite.py 15` compares 19 programs with the same in ordinary Rust. The table below covers the original 14 on an Apple M4 with 4 cores, in milliseconds.
The five additions run independent matches so Rust can use all cores. They cover 200 fighters with targets, stun and burning,
collisions among 384 discs, finding a route around walls, looking up combat rules and replaying a tick after a correction.
For instruction and cache counts, pass names to either executable, for example `perf stat -e instructions:u,cache-misses:u ./built fight replay`
or `perf stat -e instructions:u,cache-misses:u ./suite cores fight replay`.
Koob shares loops between cores by itself. The Rust runs once on one core and once with rayon wherever its loops or calls can be
shared. Koob checks every integer for overflow, so there is also Rust that does. The last two columns are Koob `build` against Rust on one core
and on all: under 0.95 is won, over 1.05 is lost.

| | Koob `build` | Koob `run` | Rust | Rust, checked | Rust, all cores | against one core | against all cores |
|---|---|---|---|---|---|---|---|
| gravity | 33.0 | 35.5 | 32.5 | 33.0 | 32.4 | even, 1.02 | even, 1.02 |
| matrix | 41.2 | 44.9 | 49.5 | 49.4 | 15.8 | won, 0.83 | lost, 2.61 |
| primes | 8.0 | 12.0 | 5.0 | 7.6 | 5.0 | lost, 1.60 | lost, 1.60 |
| sparks | 15.1 | 14.5 | 16.9 | 16.0 | 21.9 | won, 0.89 | won, 0.69 |
| fractal | 14.6 | 15.6 | 53.8 | 53.2 | 15.2 | won, 0.27 | even, 0.96 |
| maze | 34.4 | 61.8 | 18.8 | 27.6 | 5.0 | lost, 1.83 | lost, 6.88 |
| life | 34.4 | 220.6 | 48.9 | 65.4 | 15.6 | won, 0.70 | lost, 2.21 |
| words | 28.9 | 33.6 | 16.6 | 16.9 | 13.5 | lost, 1.74 | lost, 2.14 |
| sort | 6.0 | 6.9 | 14.0 | 15.0 | 13.4 | won, 0.43 | won, 0.45 |
| shapes | 19.1 | 22.9 | 19.4 | 18.9 | 19.9 | even, 0.98 | even, 0.96 |
| fib | 85.9 | 129.8 | 65.0 | 83.6 | 16.9 | lost, 1.32 | lost, 5.08 |
| collatz | 455.2 | 623.4 | 312.9 | 466.5 | 85.2 | lost, 1.45 | lost, 5.34 |
| enemies | 40.4 | 77.0 | 35.6 | 33.4 | 36.5 | lost, 1.13 | lost, 1.11 |
| rollback | 20.2 | 34.6 | 20.9 | 20.8 | 20.9 | even, 0.97 | even, 0.97 |

Against one core, Koob wins 5, is even in 3 and loses 6. Against all cores it wins 2, is even in 4 and loses 8. The check for overflow is most of what it loses
in fib and Collatz on one core. On all cores the Rust shares more: Koob doesn't yet share calls of a function to itself, loops that look for
the largest value, or functions that make lists.

A step of `examples/swarm` with 20,000 bugs takes 1.5 ms in Koob (3.5 on one core), 3.1 to 3.6 ms in
ordinary Rust and 15 ms in JavaScript with Node. In a browser it takes about 5 ms.

The rules of those enemies take 14 ns for each enemy and tick in Koob, about 20 ns when a
program in Rust loads them, and about 6,700 ns in
Rhai 1.27, an interpreter that Rust engines use for scripts.

### Pages

`bench/page` has the table that web frameworks are usually compared with, in Koob, in React 19.3
with `memo`, in Solid 1.9 and by hand. In a headless Chrome on 4 cores, in milliseconds from the click
to the finished layout. In parentheses is the part that is code, since the rest is the same work for the
browser each time, and varies by 20% from run to run:

| | Koob | React | Solid | By hand |
|---|---|---|---|---|
| Create 1,000 rows | 40.8 (6.9) | 44.5 (13.7) | 47.5 (8.3) | 46.2 (3.6) |
| Replace 1,000 rows | 51.6 (12.2) | 64.1 (24.1) | 47.0 (14.2) | 49.1 (8.7) |
| Create 10,000 rows | 477.5 (68.0) | 599.0 (220.2) | 510.8 (73.6) | 477.3 (36.6) |
| Append 1,000 to 10,000 | 98.9 (7.4) | 132.5 (26.5) | 102.4 (9.0) | 125.6 (4.6) |
| Update every 10th of 1,000 | 15.3 (0.9) | 20.3 (3.0) | 16.8 (1.2) | 23.9 (1.0) |
| Update every 10th of 10,000 | 159.2 (5.4) | 190.5 (24.6) | 182.6 (6.1) | 190.2 (7.6) |
| Select one of 1,000 | 0.5 (0.5) | 1.5 (1.5) | 0.4 (0.4) | 0.2 (0.2) |
| Select one of 10,000 | 2.1 (2.1) | 7.9 (7.9) | 0.5 (0.4) | 0.2 (0.2) |
| Swap two of 1,000 | 6.8 (1.8) | 42.9 (12.8) | 8.1 (1.2) | 8.4 (0.6) |
| Remove one of 1,000 | 4.9 (0.6) | 6.3 (2.2) | 6.6 (1.0) | 5.8 (0.2) |
| Remove one of 10,000 | 78.3 (2.3) | 82.8 (11.5) | 94.6 (5.3) | 78.1 (0.3) |
| Clear 10,000 rows | 55.5 (55.3) | 98.0 (97.9) | 79.8 (79.5) | 76.9 (76.7) |
| Download, compressed | 18 kB | 69 kB | 5 kB | 1 kB |
| Ready after | 44 ms | 84 ms | 40 ms | 36 ms |
| Memory with 10,000 rows | 19 MB | 21 MB | 13 MB | 10 MB |

`race.py` puts two of them on one page that races them.

## Not there yet

- Functions can be given to other functions, but not kept in a list, a field or a variable.
- `match` has no patterns inside patterns.
- Adding a key to a map moves the keys after it, so building a map of 100,000 keys in random
  order takes a second.
- A program can't mix 32-bit and 64-bit decimals.
- No real phone has run it yet, only Android's emulator and the iPhone simulator.
- No debugger or packages. The editor offers member completion. It still lacks formatting.

`./rename.sh NAME` renames the language.

## License

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), whichever you prefer. The font in `src/font.ttf` has a
[license of its own](src/font-license.txt).
