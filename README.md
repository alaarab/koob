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

**Waiting after an edit.** From saving one line to the finished tests, in the same generated project of about 40,000 lines with 2,100 tests. It isn't a real
game. `koob watch` keeps running. The others start anew each time, and so can Koob:

<!-- numbers edits -->
| | Koob `watch`, keeps running | Koob, started anew | Rust in 12 packages | Rust in one package | Blood |
|---|---|---|---|---|---|
| One test reaches the edit | **10 ms** | 36 ms | 178 ms | 694 ms | 221 ms |
| Many tests reach it | **61 ms** | 87 ms | 345 ms | 704 ms | 710 ms |
<!-- /numbers -->

<!-- numbers edits-line -->Intel Core i7-12700K, 2027-01-02, 8 cores for each language, Koob 0.1.11 at a6355c4, Rust 1.100.0, Blood 0.0.30, medians of 5 runs<!-- /numbers -->.

**Running.** Time of 19 small programs divided by Rust's, always the faster of Rust with and without checks for overflow, so under 1 is faster than Rust, and up to 5 % apart counts as about the same. With one core each, Koob is <!-- numbers one-core-count -->faster in 7, about the same in 7 and slower in 5<!-- /numbers -->:

<!-- numbers one-core -->
| Koob is faster | About the same | Rust is faster |
|---|---|---|
| fib 0.61 | contacts 0.97 | primes 1.06 |
| path 0.81 | shapes 0.99 | enemies 1.18 |
| rollback 0.82 | collatz 1.00 | life 1.24 |
| rules 0.85 | replay 1.00 | sort 1.24 |
| maze 0.88 | matrix 1.01 | words 2.28 |
| sparks 0.90 | gravity 1.03 | |
| fight 0.92 | fractal 1.05 | |
<!-- /numbers -->

<!-- numbers one-core-line -->Intel Core i7-12700K, 2027-01-02, 1 core for each language, Koob 0.1.11 at a6355c4, Rust 1.100.0, Blood 0.0.30, medians of 30 runs<!-- /numbers -->.

Two of them can't be split. Of the other 17, with 8 cores each, Koob is <!-- numbers all-cores-count -->faster in 4, about the same in 2 and slower in 11<!-- /numbers -->. Koob shares loops between cores by itself, but it doesn't
find every loop that could be shared. In Rust we wrote that by hand:

<!-- numbers all-cores -->
| Koob is faster | About the same | Rust is faster |
|---|---|---|
| path 0.68 | fib 1.01 | collatz 1.07 |
| life 0.87 | replay 1.01 | contacts 1.10 |
| rules 0.87 | | matrix 1.27 |
| fractal 0.92 | | fight 1.41 |
| | | maze 1.42 |
| | | sort 1.96 |
| | | sparks 2.86 |
| | | rollback 5.86 |
| | | enemies 7.42 |
| | | words 8.79 |
| | | primes 9.62 |
<!-- /numbers -->

<!-- numbers all-cores-line -->Intel Core i7-12700K, 2027-01-02, 8 cores for each language, Koob 0.1.11 at a6355c4, Rust 1.100.0, Blood 0.0.30, medians of 30 runs<!-- /numbers -->.

Koob checks every integer for overflow, which Rust only does if it is told to. [Speed](docs/speed.md) has every table and the commands to repeat them, also for web
pages against React and Solid.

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
| After an edit | <!-- numbers edits-koob -->10 to 61 ms<!-- /numbers --> to finished tests in about 40,000 lines, <!-- numbers edits-anew -->36 to 87 ms<!-- /numbers --> if it starts anew | <!-- numbers edits-rust -->178 to 345 ms<!-- /numbers --> in the same project in 12 packages | About 0.2 s to check one line in 3.6 million | Aims for under 100 ms to a program |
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
