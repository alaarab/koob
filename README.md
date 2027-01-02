# Koob

**[alaarab.github.io/koob](https://alaarab.github.io/koob/)** · [Guide](GUIDE.md) · [Cheat sheet](docs/cheatsheet.md) · [Changes](CHANGELOG.md)

[![Five skewers of koobideh over glowing coals, from raw to charred](docs/img/grill.png)](https://alaarab.github.io/koob/)

Koob is a small typed language for games, web pages and tools, written like TypeScript. Tests rerun within
milliseconds of a save. The same program runs at once, as an optimized executable, as a web page or inside Rust.

The grill above is [a Koob program](examples/grill/grill.koob) that plays itself. On [the website](https://alaarab.github.io/koob/) you can take over.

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

Needs Rust, on Linux, a Mac or Windows.

```
git clone https://github.com/alaarab/koob
cd koob
cargo build --release
target/release/koob new                          # a small puzzle, its tests and its first two moves
target/release/koob play examples/grill          # then open the address it prints
target/release/koob watch examples/squeeze       # runs the affected tests on every save
target/release/koob web examples/rocks -o page   # open page/index.html
target/release/koob build examples/count -o count
```

`build`, `web` and `play` also need clang, and the last two need lld. On a Mac those two need Homebrew's `llvm` and
`lld`, because Apple's clang can't build for browsers. On Windows the compiler itself needs LLVM's `clang-cl`.

More about each command is in [Tools](docs/tools.md), and all the [examples](docs/tools.md#examples) have tests.

## Against Rust

**Waiting after an edit.** From saving one line to the finished tests, on 4 cores, in the same generated project of 36,000 to
41,000 lines with 2,000 tests. It isn't a real game.

| | Koob `watch` | `cargo test` | `go test` |
|---|---|---|---|
| One test reaches the edit | **15 ms** | 1,281 ms | 360 ms |
| 545 tests reach it | **60 ms** | 1,399 ms | 6,829 ms |

`koob watch` keeps running, and the other two start anew each time. That makes the lead look larger than it is: when Koob starts anew too, it takes 30 ms
against 627 in Rust for one test, measured later on an x86 laptop. Rust also gets quicker when the project is split. In a similar one, Rust in 12 packages
takes 176 to 441 ms and `koob watch` 10 to 52. [How it was measured](docs/speed.md)

**Running.** Here Rust is still ahead. Time of 9 small programs divided by Rust's, on an Apple M4, so over 1 is slower than Rust. Koob shares loops between
cores by itself and could use 4 here, while Rust used one:

| About the same | Rust is faster |
|---|---|
| rollback 0.97 | enemies 1.13 |
| shapes 0.98 | fib 1.32 |
| gravity 1.02 | collatz 1.45 |
| | primes 1.60 |
| | words 1.74 |
| | maze 1.83 |

**Five results are gone, because they were unfair to Rust.** Until 2 January 2027 fractal, sort, matrix, sparks and life stood here as wins "on one core". But
only Rust used one core. With one core each, fractal is even. Sort and matrix also ran against an older and slower version of our Rust programs, and
against today's Koob loses sort. In life our Rust program kept the width of the field from its compiler, while Koob's file told it. A new table with one core
each follows.

Koob checks every integer for overflow and ordinary Rust doesn't, which is most of what it loses in fib and collatz. When Rust uses
all 4 cores it is ahead in most of them, by up to 6.9 times. [Speed](docs/speed.md) has every table and the
commands to repeat them, also for web pages against React and Solid.

## What is different

It reads like TypeScript, but these are on purpose:

- **Objects and lists are values.** `const saved = world` is a snapshot of a whole game and costs next to nothing.
- **Effects are in the signature.** Without `uses Files` or another effect, a function always gives the same result for the same arguments. That is why
  a test only runs again when something it reaches has changed.
- **The same bits everywhere.** Decimals and `Math.sin` agree in the compiler, an executable and WebAssembly, so replays and lockstep games do too.
- **Mistakes stop the program.** Overflow or a wrong index is an error with a file and a line, never a wrong number.
- **Bots try to break your rules.** Write what must `never` happen. They play hundreds of games, and the shortest way to break a rule is saved as a test.
- **Cores are shared without asking**, with the same result as on one.

A page is a function too, and its tests need no browser:

```js
type App = { count: number }

function start(): App { return { count: 0 } }
function view(app: App): Html {
  return <main>
    <h1>{app.count} clicks</h1>
    <button onClick={() => app.count++}>One more</button>
  </main>
}

test("clicking", () => {
  let app = start()
  app = Page.click(app, "One more")
  expect(Page.text(view(app))).toBe("1 clicks One more")
})
```

## Koob, Rust, Blood and Rattle

[Blood](https://github.com/anomalyco/blood) and [Rattle](https://github.com/anthropics/rattle) also want answers quickly. They aim at different things:

| | Koob | Rust | Blood | Rattle |
|---|---|---|---|---|
| Made for | Game rules, web pages, small tools | Anything close to the machine | General programs | Programs proven correct |
| After an edit | 15 to 60 ms to finished tests in 36,000 lines | 0.2 to 1.4 s in such a project, depending on how it is split | About 0.2 s to check one line in 3.6 million | Aims for under 100 ms to a program |
| Tests | Only those the edit reaches, and bots | All tests of what was rebuilt | Skips those that can't have changed, with generated input | Proofs beside the code |
| Memory | Values, counted by the compiler | Ownership and lifetimes | Ownership without lifetimes | Ownership and proofs |
| Runs on | Linux, macOS, Windows, browsers, inside Rust on phones | Nearly everything | Linux, macOS, WebAssembly, Windows as an experiment | Linux on x86 |
| State | Young, 0.1 | Stable since 2015 | Early pre-alpha | Research preview, not maintained |

We measured Koob and Rust. What stands under Blood and Rattle comes from their own pages in January 2027, so don't compare
those times with ours. We're writing a benchmark with the same programs in all four.

## Read on

- [If you know JavaScript](docs/javascript.md): what is the same and what isn't
- [Games](docs/games.md): `play`, scripts, bots, late commands and replays
- [Web pages](docs/pages.md)
- [From Rust](docs/rust.md): load rules into a Rust program and change them while it runs, also in browsers and on phones
- [Tools](docs/tools.md): examples, editor, profiles and checks
- [Speed](docs/speed.md)

`koob guide` prints the whole guide, and `koob guide --short` the cheat sheet, so an AI agent needs nothing else to start.

## Not there yet

- Functions can be given to other functions, but not kept in a list, a field or a variable.
- `match` has no patterns inside patterns.
- Adding a key to a map moves the keys after it, so building a map of 100,000 keys in random
  order takes a second.
- A program can't mix 32-bit and 64-bit decimals.
- Pages have no routing, loading from a server, timer or storage.
- No real phone has run it yet, only Android's emulator and the iPhone simulator.
- No debugger or packages. The editor offers member completion. It still lacks formatting.

## License

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), whichever you prefer. The font in `src/font.ttf` has a
[license of its own](src/font-license.txt), and so do the [website's fonts](docs/fonts/LICENSE.txt).
