# Games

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

## Without a window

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

## Rules that a game can never break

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

## What if a command arrives late?

Run `koob test examples/orders`. The [test library](../examples/orders/orders.koob) tries
each named event once at most, in every nonempty order through the given length.

```js
orders("beacon", [Event.Queue, Event.Restart, Event.Deliver], 3, start(), step, valid)
```

The [beacon](../examples/orders/beacon.koob) tries 15 orders (3 + 6 + 6).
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
The [parcel](../examples/orders/parcel.koob) tries 4 orders. Comparing only the round
lets a replacement parcel get the first one's label. Both tests also require timely
delivery to work. These searches cover just the listed events and lengths.

To use the library, import `orders`, give the test real Console and Files access,
and supply a deterministic `start()`, `step(world, event)` and `valid(world)` under
those names for the replay. Use two or three distinct, plain enum cases and a limit
from one through the event count. Return false from `valid` for a bad state.
A different recording with the same name gets a numbered suffix.
See [what could belong in the test runner](../examples/orders/README.md) for a design sketch.

## Where is a rule used?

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
See [the search comparison](../bench/map.md) for reading sizes and timings.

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

## Which replays changed?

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

## Playing with bots

Bots press keys and touch the screen at random. If the game has `function bot(world: World): Input`,
every second game is played by that one, with moments of random input in between. A `seed: int` as a second
parameter gives it chance, through `noise(seed)`, `noise(seed + 1)` and so on, up to 63.

This also works for rules without a screen, such as those of a server: `start(): State`,
`step(state: State, input: Command): State` and `bot(state: State, seed: int): Command`, with any types.

`koob drive examples/rocks --random 10000 --seconds 120` lets the bots play for longer, and `--always
"world.score >= 0"` adds a rule for once.

A frame is one list of shapes and one call to WebGL 2, however much is on screen. The page uses
Canvas 2D when WebGL is unavailable or the browser reports a software renderer such as SwiftShader.
