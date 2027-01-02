# Changes

## Unreleased

- A loop over `s.words()` finds one word at a time and no longer makes a list of all of them first. If the cores share its rounds, it still does. In embedded scripts such a loop can take another number of steps than before.

## 0.1.11

**Before you update from 0.1.10**

- In an embedded script some calls take more steps than before. Reading a long number with `parseInt` or `isInt` counts a step for every 8 characters, and making room or closing a gap in a list or a map one for every 256 bytes.
- Functions that call each other can take another number of steps than before. From now on it is the same number in every order of the source, and when other functions are added.

**New**

- `koob impact` names the edit behind each recorded match that ends differently, and the first line that does something else.
- `koob test` plays only the recordings again that an edit can reach.
- An editor offers the members of a value while arguments of the call are still missing, or while the record has another mistake.
- `bench/languages` compares Koob with Rust and Blood in closed containers: the answer after an edit, builds, running time and size.

**Faster**

- Built programs leave out more checks: of sums that the callers, a second look at a loop or the length of a list prove small enough, and of places in a list that a loop has filled.
- Loops that look for the largest or smallest whole number are shared between the cores, written with `if` or with `Math.max` and `Math.min`. The result is the same as on one core.
- Loops whose rounds make lists are shared between the cores too, such as `for (let seed = 0; seed < 1000; seed++) wins += play(seed)`. The rounds may get only numbers from outside and give back sums or a largest number. Each core has its own memory for them.
- Loops in loops that fill one list share whole rows, such as the next state of a grid.
- Functions that only compute something and call themselves several times, such as a search through possible moves, run on several cores if a number that counts down limits how deep they go.
- Loops that build a list of lists make all of its rows before they start, if the rows are equally long. So the cores can fill them together, and also change a row before it is added, as in multiplying two matrices.
- A loop that only reads a row and stores numbers doesn't count the row's users any more.
- Short lists that stay the same get a loop for each length. Parts of a text are appended directly, and short texts are compared without a call.
- Large maps remember more keys, and large blocks of memory no longer share the same places of the cache.

**Fixed**

- Programs with hundreds of copies between variables compile quickly.
- On a Mac, `koob run --profile` and `koob test --profile` no longer end now and then without a word. The signal for a sample could reach a new thread while macOS was still making its variables. The signal for a test's time limit waits for that too.
- `koob build` no longer hangs on some small loops in loops, which kept clang busy for days. If clang still needs more than 60 seconds of work for one piece, the build says so and tries again without writing out the rounds of loops (not on Windows). `CLANG_SECONDS` sets another limit.
- `koob play` keeps a click for the repair when the page comes again with older code. The tab of a game that becomes an HTML page loads that page.
- `m.at(-1) = f()` wrote the wrong key of a map, and `rows[0].splice(0, 0, f(rows))` read the row before `f` could make it.
- `lerp` reaches both of its ends and stays finite.
- A `match` that has an enum case twice, as a name and as a text, is reported.
- A component with two callbacks compiles in every order of its attributes.
- When an operation such as sorting, formatting or comparing lists runs out of steps in an embedded script, `took too long` names the file and the line of its call.

**Slower**

- A test run with nothing kept takes about 12 % more processor time than in 0.1.10, most of it for compiling. In a generated project with 2,000 tests, the answer after an edit that many of them reach took 52 ms instead of 45 in `koob watch`. After one that a single test reaches it took about as long as before.

**Corrected**

- The README and the website compared Koob on up to 4 cores with Rust on one and called it "on one core". Five wins stood there that were unfair to Rust: fractal, sort, matrix, sparks and life. In optimized builds after a change to one line, too, Koob stood there as faster, but Rust is if it may keep what didn't change.
- Running times, builds and the wait after an edit are measured again with the same number of cores for each language. A test now compares these numbers with the results, and every other number in the README and on the website needs a source.

**Also**

- Koob has a website, <https://alaarab.github.io/koob/>, with games to play in it. The new example `examples/grill` is on its first page.
- The README is shorter. Its long chapters are now pages of their own in `docs`.

## 0.1.10

- `koob play` can send the game back sooner by rebuilding only the functions that changed.
  We compared median times with 0.1.9 on one Linux computer using the tower game, Rocks and Squeeze. For edits we measured from saving to getting the game back.
  - On one core in the tower game, switching from `Math.sin` to `Math.cos` took 5 ms instead of 28 ms. Adding `Math.floor` took 5 ms instead of 84 ms.
  - A whole rebuild can take longer. On one core, new label text in the tower game took 85 ms instead of 77 ms. In Rocks, adding a field to the game state took 144 ms instead of 125 ms. Opening the first page took 149 ms instead of 136 ms.
  - On one core, adding the first `line()` in the tower game went from 39 ms to 7 ms. The extra 1,687 bytes are only in `koob play`. Built games stay the same size.
- **Fixed.** Koob lets constants call `view`, reports invalid page state types and misplaced handlers without crashing, restores test advice and `koob map` references after `return`, and, when checking unreachable empty collections, accepts them again where only a later value says what they hold.

## 0.1.9

**Before you update from 0.1.7**

- **Fixed.** Empty lists and maps or code after a `return` could cause a wrong result or a crash, and a page could skip a call inside an empty spread.
  A choice between empty maps can now go on either side of `==` when the other side gives the map its type.
- Koob now also rejects `[]` where a map is required and `{}` where a list is required if they are inside `...`, or if the type comes only from a later branch or the other side of `==`.
- A host that reads the step count after an error can see fewer steps than a call took if it failed inside a short `while` loop, as it already could in a `for` loop.
  Calls that finish count the same as before, and the limit stops them at the same place.
- With `CLANG` set, Koob no longer keeps compiled pieces between builds. A script in place of the compiler can change its flags, so Koob compiles the pieces again and repeated builds take longer.
- A command whose output nobody reads any more, as in `koob run . | head`, ends quietly. If output can't be written for another reason, such as a full disk, it says why and fails.

**Other changes**

- **Rules are faster again** without changes to your code. We counted instructions for 22 pairs of the same program in Koob and Rust and compared the Koob counts with 0.1.7.
  - A large loop is compiled together with the only function that calls it. `xs = xs.filter(...)` keeps the list's place in memory, also in a field of the state,
    and gives memory back if little of a long list is left. In executables, four of the pairs take 19 to 34 percent less.
  - In live code, short loops count their steps in a register, small fixed loops are written out, and shifts, comparisons and constant tables take less work.
    Five of the pairs take 17 to 46 percent less.
- **`koob play` shows an edit sooner.** A page gets a new game only if the game changed, so a save that changes only a test leaves the page as it is.
  The page keeps its compiled functions in groups, and a small edit compiles only the groups that it changes. A large change still compiles everything.
  A new number in a function without parameters that returns just that number goes into the finished page without the C compiler.
  We compared the unpublished 0.1.8 with 0.1.9 in a tower defence game of 783 lines on a busy computer with 32 threads.
  The median time from a save until the change could be seen went from 133 to 35 ms for a number and from 108 to 74 ms for a rule.
  A new field in the state takes as long as before. After the start and after such an edit, play prepares the groups in the background with low priority.
- **HTML pages in `koob play` keep more.** Typed text and clicks survive a lost connection, a restart with the same code and a save that doesn't compile.
  A page that stopped works again after the next save that compiles, and one that waits for its first good code no longer loads itself every 25 seconds.
- Building a web game again is faster, because its runtime is compiled once and kept.
- **`koob watch`, `koob play` and `koob impact` rest between saves on Linux.** Reading the files no longer wakes them, and a file that isn't UTF-8 gives one error instead of hundreds a second.
  They also look for changes the system didn't report, such as in a linked folder, up to twice a second and at least every few seconds if looking takes long.
  A folder that can't be watched no longer ends `koob watch`.
- Saving a file by putting a new one in its place no longer says for a moment that there are no `.koob` files.
- If a file can't be read, a file that it had imported no longer stays part of the program as if it were in the folder.
- On Linux, a crash file no longer holds the address range that live code reserves and doesn't use. Under Windows' Linux it could take 69 GB, and one of `koob play` now took 9 MB.
- The [short guide](docs/cheatsheet.md) shows copies, loops and text input, and its sections are found by heading.
  The [full guide](GUIDE.md) says in which order `a[i]` and `a[i] += b` read and check the list.
- Known limits of `koob play` apply only while you develop. If a tab is frozen while the server starts again and the next save doesn't compile, a click that stopped the page can be lost.
  A tab that shows a canvas game has to be loaded again if the program becomes an HTML page.

## 0.1.7

- **Rules that do a lot of small work are faster**, most of all in live code. There is nothing to write for it:
  - Small lists of numbers, booleans or records of those that stay in one function no longer need the heap, such as `let sums = [0, 0, 0, 0]` in a loop,
    a copy of it, or a short list that grows. Rules that fill such tables take about half the instructions.
  - In live code, 32-bit floats stay 32 bits between functions, limits by a constant and turning a number into an int need no call,
    a field is read where it is first needed, and `&&`, `||` and `!` jump straight to their branch.
  - Small choices in a loop, such as those in Collatz, run without a branch in live code too, about 40 percent faster there.
  - Rules called from Rust count the steps of most innermost `for` loops once, where the loop ends, also if it ends early. The counts are the same as before.
  - Hashes, checksums and random numbers: a short loop counts its steps in a register if nobody knows its number of rounds. In live code,
    `x >> 8 & 0xffffffffffffff` is one shift, `x >= 0 && x <= 255` one comparison, and a constant table keeps its length at hand.
  - Rules built into a Rust program add to lists and take off their last item without a call into the library.
    If that program is built for x86-64-v2 or newer, its rules are too.
  - Comparing two lists of numbers with `==` is faster.
- **New: arithmetic that wraps around.** `a +% b`, `a -% b` and `a *% b` keep the lowest 64 bits of an int instead of stopping on overflow,
  for hashes, checksums and random numbers. `+%=`, `-%=` and `*%=` change a place.
- **New: the bits of an int.** `Math.lowestBit`, `Math.highestBit` and `Math.countBits`, for sets of units or cells.
- The guide says [what a hot loop costs](GUIDE.md#what-a-hot-loop-costs): which ways to read and change an item are cheap, and which copy a list each round.
- **Changed for a host with a fixed step limit:** an append takes steps for the added bytes only if an earlier append in the same call made the text and
  nothing else holds it, also deep in a state, as in `s.docs[0].sections[0].body += line`. Every other append counts the whole text, including the
  first one to a text from `slice`. A call that really copies large texts many times can now run out where 0.1.6 finished.
  With the default limit that takes about 25 GB of copies, such as 25,600 appends to separate copies of a million bytes.
- **Changed: some functions that call themselves can go less deep** before the error about the stack, because each call keeps more there.
  In rules built into Rust, a function with a counted loop fits up to a third fewer calls inside of each other. In live code, one with a small list fits about a quarter fewer.
- The editor renames a parameter of an exported function without checking other programs, unless a tag in some file could name it.
- `xs[at++]` says that `++` is a statement, and `[...ints, 1].join()` names the list of strings that it needs.

## 0.1.6

- Renaming a shared name checks every affected program in the workspace before offering edits.
  If a call would break or a name would point somewhere else, the editor explains where it stopped.
  Renaming a local checks just its own program.
- Type a dot after a list, map or record to see its members. This also works in text expressions,
  conditions and loop headers while you type.
- A script can run out of steps while formatting a large value, searching or copying text, comparing lists or sorting.
  An append counts both parts unless the compiler can reuse the old text. Passing a text around
  costs no extra steps.
- Comparing equal values takes the same number of steps before and after a save and restore.
  Comparing a large state with itself can take longer because nested lists and texts count too.
- Random tests now cover jumps inside loops over characters, including characters that take several bytes.

## 0.1.5

- `koob new` starts a playable puzzle. `koob guide --short` prints the [cheat sheet](docs/cheatsheet.md) included in new projects.
  `koob check PATH` reports mistakes without running tests or calling `main`.
- The editor can rename symbols across files, find uses, suggest fixes and show test results beside the code.
- The compiler now packs independent numeric updates into vectors. On Linux, frequently called loops can compile in the background.
- Browser builds use Canvas 2D when the browser reports a software WebGL renderer.
- Saves identify types by module, so an unrelated type with the same name cannot replace a saved value.
  Rust and browser restores report losses before applying changes. They reject development saves from format 1.
- Replay checks now compare enum cases by name and detect changes in drawing. Recordings keep the initial random seed.
  A recording that cannot be read or parsed fails the test and names the file.
- A top-level `const` can hold a list, record, map or enum and call functions without effects.
  The compiler evaluates it once. Edits to an inferred type invalidate cached tests that use the constant.
- `koob map PATH NAME --tests` shows callers, tests and recordings that use a definition.
  `koob map PATH --join LEFT RIGHT` compares changes in two branches.
- `console.readLine()` reads a line of input, `Number.parseIntOr` takes a fallback and `minIndexBy` returns the first index with the lowest key.
  The [simulation examples](examples/parts) cover timers, turn order, navigation and replay.
- Rust programs can borrow numeric slices, call a rule on a batch of numeric rows and generate type declarations with `Declarations`.
  Restoring a save keeps new defaults in a recursive case and drops values whose map keys no longer exist.
- **Objects and enums can hold more than 64 values.** The new limit is 65,535 slots, counting nested fields and the tag of an enum.
  The same limit applies separately to a call's arguments and to its results, including updated `ref` parameters.
- **New: `koob run --profile PATH` and `koob test --profile PATH`** show which functions and lines take the CPU time, library work included. Some systems take
  only about 100 samples a second, so let it run for a few seconds. On Linux and macOS, not on Windows.
- A running state can be saved as bytes and restored after the code changes. Fields and enum cases match by name, and new fields get defaults.
  See [Saving a running program](GUIDE.md#saving-a-running-program) for Rust and the browser.
- **A program may use half of the computer's memory, and at most 64 GB.** Until 0.1.4 it was always 64 GB, so one that never stops asking for more could take
  everything from the others. On Linux, a smaller memory limit on a container counts too. The message says how much the program may use. `MAX_MEMORY=16` in the environment allows 16 GB, for `koob run` and for executables. Only a plain number counts, and 0.1 is the least. A test may
  still use 1 GB. Scripts in a program in Rust and pages in a browser are as before.
- **`koob build` is faster for large programs.** It compiles them in pieces side by side, and keeps the pieces in the user's folder for caches, up to 500 MB and for two
  weeks. A generated program of 36,000 lines takes 2.0 to 2.4 s instead of 4.7 on an Apple M4, and 0.4 s after a change to one line. Small programs are built as before.
- When a program or a test fails, the message also shows the calls that led there, each with its file and line. This works with `run` and `test`, but not in executables. A program that runs out of time or stack never shows calls, also in a loop that cores share. On Windows only integer overflow and division by zero can show them, and not always.
- Small functions that call themselves more than once, as for trees, are faster in `run`, `test` and executables.
- `match` on a parameter that the function doesn't change is faster, because it no longer counts who holds the value.
- Loops that call a function with a `match` on its parameter can now run on several cores.
- Counting loops can omit integer overflow checks when the number of iterations and the changes on each iteration prove the result fits.
- `koob impact PATH` compares recorded games after each save and reports the first tick that changed,
  even if the final state agrees. Add `--against BASE` to compare two versions once.
- A comparison passed to `sort` now calls functions only when comparing two items. For a costly key that should run once per item, use `sortBy`.
  Sorting from high to low with `(a, b) => b - a` works even for the smallest `int`.
  Computed numeric keys put NaNs last, just like field keys.
- Reserving space for a list no longer hides earlier output or arithmetic errors in a loop.
- A negative start in a list's `indexOf` counts from the end, as in `at` and `slice`.
- `toFixed` keeps the last digits at high precision. With `FLOAT_BITS = 32`, `0.5.toFixed(18)` used to give `0.499999992153374720`.
- In Rust, `make` names both files if a type name is ambiguous. `quick` and `write` reject out-of-range `UncheckedCase` numbers.
  Deep lists can pass through `adopt` without exhausting the stack. A failed Rust callback points to the line that called it.
- In Rust, a script that has no memory for an argument or a change now gives back an error, also inside of a callback. Until now that ended the program,
  or left the script locked forever. `==` and `hash` on deep values panic instead.
- Loops share only the processors that the process may use, on Linux and Windows.
- More errors show a repair, including a missing starting value in `reduce`, `=` in a comparison and a misspelled field name.

## 0.1.4

**Every version until 0.1.3 can compute a wrong result without an error, in one rare kind of program. Please update if you have it:** a `while` inside of
`forEach` whose condition itself contains `break` or `continue`, as in `while (match (x) { 0 => { break }, _ => more })`. Programs without that aren't touched.

- **Fixed: a wrong result without an error.** That `break` and `continue` belong to the loop around the `while`, as everywhere else. Inside of `forEach`, `break` only
  ended the `while`, and `continue` could go on forever. A random test found it that runs for some seconds with each change. From now on all of them
  run for minutes, on four machines, before a version goes out.
- **Fixed: values lost without an error.** `adopt` left out values whose type had moved to another file, if yet another file has a type of the same name.
  It now finds the type if it is the only one of that name that moved.
- **Changed on Windows:** `console.log` and `console.error` end a line with `\n`, as on every other system, and a `\n` inside of a text stays one byte.
  Until 0.1.3 both became `\r\n`.
- **Known on Windows, and measured:** while `koob watch` reads a file, Windows can refuse to let another program put a new one in its place. With saves
  like an editor's that happened in 0 of 654, and with a new save every few milliseconds in 10 of 2,673. The old file stays as it was, and saving again works.

## 0.1.3

**0.1.1 can compute wrong results without an error, in rare kinds of programs. Please update.** The points marked **Fixed** say which. 0.1.2 was never published.

- **Fixed: a wrong result without an error, or a crash.** In 0.1.1, in `b = [b, match (i) { 0 => { continue }, _ => c }][0]`, `b` lost its value when `break` or `continue` left the assignment before it was done. Later reads got memory that
  was used for something else by then. The same happened to a `ref` parameter when `return` left the assignment, and to a variable in `return f(b, ...)` with a `break` or `continue` in it.
- **Fixed: wrong results in 0.1.1 with `const FLOAT_BITS = 32`.** A decimal literal, `parseFloat`, `Number.parseFloat` or `Number(text)` could round twice. For example, `1.000000059604644775390626` gave 1 instead of the next number above it.
- **Fixed: wrong results without an error.** If a program had its own `charCodeAt`, `slice` or `indexOf` with the same parameters as the language's, `trim`, `words`, `split`, `toUpperCase`, `splice` and others called that one. With other parameters it
  was an error inside of the library. Your own `split`, `join`, `repeat` and `padStart` work now too. The same goes for pages, and for what plays a game by itself.
- **Fixed: wrong results without an error.** `key in map` and `map[key] ?? other` called the program's own `has` or `get`, if a function got one as a parameter with that name. With imports, own ones crashed the compiler.
- **Fixed: wrong results without an error.** Your own `push`, `pop`, `shift`, `splice` or `at` takes the place of the language's, as the guide says. `xs.push(1)` still did what the language's does, and so did `xs.pop()` in most places.
  Your own `sortBy`, `reverse` and `forEach` were an error as a statement, and so was `Stack.push(s, 1)`.
  This only matters to a program with a function of its own called `push`, `pop`, `shift`, `splice` or `at`. Look for `function push(` and so on: `xs.push(1)` calls that one from now on. If you meant the language's, give yours another name.
- `xs.sort(...)` with any comparison works on its own line, also in a row with others, as in `xs.reverse().sort((a, b) => (a - b) * 2)`. It was an error.
- Fixed: `enum Text` was an error inside of the library, and `enum Never` broke a game's rules.
- The message for a name that belongs to the language, such as `line`, says so.
- Fixed: `choose(1, 2.5)` was an error where `choose(2.5, 1)` was none. An `int` for a type parameter now becomes a `number` if another argument is one.
- Fixed: with imports, `const p = { score: 1 }` could be an error because of a type that only another file sees. The types that a file sees now come first.
- **Now an error:** more types than a type has parameters, as in `Box<int, string>` for `Box<T>`, and the name of another enum in a `match`, as in `Other.Ready => ...`. Both were ignored.
- **Changed, as in TypeScript:** `"abc".replaceAll("", "-")` gives `-a-b-c-`. Before, it gave `abc`, although `replace("", "-")` always gave `-abc`.
- **Fixed: wrong results without an error.** Three rare ones: a function that gives `int` and goes on as one that gives `number`, `"" + (c ? 1 : 0.5)` with ints over 2^53, and a function as an argument whose variable a later argument changes, as in `read(() => x, bump(x))`. The last one is now an error.
- **Now an error:** a function with a `ref` parameter that changes a list or an object which isn't `ref` and doesn't come back. The change was lost, which is an error in all other functions.
- Fixed: `[...match (x) { _ => [] }, 1]` crashed the compiler, four or more functions in one call were too many to find their types, and `Option.Some([1])` can be an `Option<number[]>`.
- **Fixed: a test could stay "cached" although it fails now**, after a change of only the new name in an import, as from `a as b` to `a as c`.
- **Fixed: wrong results without an error, with imports.** `Ops as Object` still called the language's `Object.keys`, a variable with the name of an enum called the language's function instead of the imported one, and
  `const FLOAT_BITS = 32` in two files that import from each other did nothing. If two files want something else there, it is an error now. A pattern that is also a case of the enum was no error if an import had that name.
- Fixed: `koob watch .` and `reload` with the folder `.` didn't notice a change in an import from outside of the folder, a file saved with its old time and size wasn't read again, and a file that went away in the middle of a save could hide another change.
- Fixed: `Vec as v` in an import crashed the compiler at `v.length()`, and a file that was imported through the parent folder counted as another one.
- **Fixed: wrong results without an error, in the order of things.** `a[i][next(i)].pop()`, `rows[i].sortBy(...)` where the function changes `i`, `list.splice(0, 0, [i], next(i))` and `i in maps[next(i)]` used an `i` that something later had changed.
- **Fixed: wrong results without an error.** In `x => { if (a) return 1 else { const n = 2 } return n }` the last `n` was the one from the `else`, and a `return` in the condition of a loop inside of `forEach` ended the whole function.
- **Fixed: wrong results without an error.** `const xs = xs.pop()`, with an outer list of the same name, took the item from the new variable instead of the outer list.
- **Fixed: wrong results without an error.** `const i = rows[i].pop()`, with an outer `i`, read the item from one row and took it out of another, and so
  did `shift`. This is in 0.1.1.
- **Now an error:** `return` in a loop inside of what `sort` compares with. It ended the function around the `sort`, without an error in 0.1.1.
- **Fixed: wrong results without an error.** `for (...; xs.sort((a, b) => { ... }))` didn't sort `xs`. A comparison in `sort` that gives `NaN` turned the
  two items around, and now they keep their order. Both are in 0.1.1.
- Fixed: `c ? [] : { 1: 2 }` ran out of stack. It's an error, because an empty map is `{}`.
- **Changed, as in TypeScript:** `"abc".substring(2, 0)` gives `ab`, because the lower place comes first. Before, it gave an empty text.
- **Changed, as in TypeScript:** `includes` finds `NaN` in a list of numbers. `indexOf` still gives -1 for it.
- **Now an error:** `- 2` on a line of its own after `return 10`. It was ignored. And `return`, `break` or `continue` inside of the last part of `for (...; ...; ...)`.
- Your own `localeCompare` counts in `sort` too, `list.filter(...).forEach(...)` works, and so does the smallest int, `-9223372036854775808`. A variable called `sortCompare` in a comparison hung the compiler.
- **Fixed for Rust: values lost without an error in `adopt` and `adopt_into`.** What a case holds was lost if a change of the code made its type hold itself, or ended that. A new field inside of a case ignored `base`. If two files have a
  type of the same name, a value could become the other one's. `adopt` also carries over what is inside of a `Value::List` or `Value::Case` now. This also holds between a built program and the same code loaded live.
- **Fixed for Rust: `build::folder` with two names such as `a-b` and `a_b`** gave both the same code.
- **Now an error for Rust:** a `bool` in `quick` for an enum that is inside of another one, where every case but the first was `true`. Such an enum can have its own type from `cases!` now.
- Fixed for Rust: `set` with a conversion that reads from the same script waited forever, `==` on one thread could read a count that another one was changing, and a panic while a `quick` call reads its result kept its lists in memory.
- **Fixed: replays that passed although the game was wrong.** `koob test` didn't play the files in `replays` if the game had no `never`. A replay that the bots wrote lost the sign of `-0.0`, wrote an infinite number or `NaN` as a name, and
  played a failure that only comes by chance while drawing with other chance. It could also hold W without going up, which no player can do. A new replay is only saved now if it shows the failure again.
- Fixed for rules: one with the state before and after a step was also asked before the first step, with the same state twice. `koob drive --seconds 4.1` played one step too few. The bots searched for many seconds after an input with `NaN`.
  A rule without a letter in its name got a replay that was never found again.
- Fixed in the page of `koob play`: "Copy script" left out the step that failed, and a finger or Space that went down during a pause.
- New in scripts for games: `chance 7` as the first command decides what the game itself does with chance.
- **Fixed: pages that showed something else than `view` says.** SVG elements from a component or a list, such as `xs.map(x => <circle ... />)`, weren't drawn. The arguments of a component ran in the order of its parameters, not in the one that they
  are written in. `key="abc"` and `key={hash("abc")}` were one key. After its options changed, a `<select>` could stay at another value. A component kept what it had if only `0.0` became `-0.0` in a list. A text that begins with U+FEFF moved the ones after it.
- **Fixed: tests of pages that passed although a browser does something else.** `Page.click` gives the click to the innermost element with the name. The event's `value` is that of the element itself and not of the one around it that listens, and
  `checked` is only `true` for something that can be checked. In `Page.press` only Enter sends a form, and not in a `<textarea>`.
- **Fixed: `Page.click` on a `<button type="button">` sent the form around it**, which a browser doesn't do. An `<input type="submit">` does it now.
  In `Page.press`, `e.checked` was always `false`.
- **Changed:** `aria-pressed={false}` writes `aria-pressed="false"`, in tests as well, because that says something else than no `aria-pressed`.
- **Changed: what isn't text stops the program.** `readFile`, `readInput`, `args` and `listFiles` took any bytes, and texts that aren't UTF-8 had wrong lengths and lost bytes in `slice`. Now a program stops there and says which file and which byte.
  **New: `isTextFile(path)`** says if `readFile` can read a file, so a program that goes through a whole folder can leave the others out.
- **Fixed: a built program that ran out of stack** ended without a word. It now prints what was still waiting to be printed and says why, as `koob run` does.
- **Fixed for Rust: a panic while a `quick` call reads its result**, such as an `UncheckedCase` that the code doesn't have next to a `Value`, could leave the script locked forever.
- **Faster: a state with lists inside of lists.** With an older copy kept in each tick, a rule with 72 units takes 0.44 µs instead of 0.65, and
  with 1,000 units 2.9 instead of 6.9. Changed in place, a tick with one to three events takes 120 ns instead of 131. Any `quick` call has less work around it.
  `bench/host` measures all of this with `state`.
- In 0.1.1 a line break in a string case could make `String` show a later field with the wrong type, for example `[1]` for `[true]`.
- In 0.1.1 `String` left out the opening brace of an empty object.
- **Fixed: a wrong result without an error.** With `set(xs.at(-1), grow(xs))`, where `set` has a `ref` parameter, 0.1.1 took the length after `grow`, so another item changed. The place comes first now, as for an assignment, so what comes before `.at` has to be there already, also if a later argument would add it.
- **Fixed: a wrong result without an error.** In 0.1.1 `const xs = empty ? [] : other` inside of a loop kept the list from the round before if `empty` was true, or crashed the program, and `empty ? {} : other` could crash the compiler.
- **Fixed: wrong results without an error.** `break` and `continue` in the condition of a loop that is inside of another loop, or `continue` in the list after `of`, belong to the loop around that one.
  In 0.1.1 such a program could go on after the inner loop with values that were given back already, stand still, or make the compiler crash.
- **Fixed: wrong results without an error, with numbers at the edges.** In 0.1.1 `Math.min`, `Math.max` and `clamp` could ignore a `NaN` or give the wrong sign for zero, `Math.hypot` gave infinity or 0 for very large and very small sides,
  `Math.pow` gave 0 for small results such as `Math.pow(2, -1024)` and was wrong for some powers of `NaN`, `-0.0` and infinity, `Math.sin` and `Math.cos` of large angles gave numbers beyond 1, and `toFixed(0)` made 1 of the number just below 0.5.
- **Fixed:** with `run`, `test` and `watch` on Windows, and with code that Rust loads there or in a browser, a number in the middle between two texts
  got another last digit than everywhere else: `2 ** -25` was `2.9802322387695313e-8`, not `2.9802322387695312e-8`. 0.1.1 has this fault. Only the text was off, never the number.
- **Tested more on Windows:** all checks run there now, except those with a real browser, checked memory and `rename.sh`. Until 0.1.1 only a part did,
  and on a Mac with an Intel processor that is still so. The README says which.
- **Known on Windows:** `console.log` ends a line with `\r\n`, and a `\n` inside of a text becomes that too. While `koob watch` or `koob play` reads a file,
  Windows can refuse to let an editor put a new file in its place. The old file stays as it was, and saving again works.

## 0.1.1

**Copies of the source that call themselves 0.1.0 can compute wrong results without an error, in two cases. Please update.** The first point below
says how. 0.1.0 was only the number in the source, and never a package.

- **Fixed: wrong results without an error.** The optimizer could take a variable for unchanged that a loop had changed (from `014eb92` until `1a0b718`), and a direct write to a list inside of a list could also change a copy made with `slice` or given back through `ref` (from `014eb92` until `796293a`). If you use Koob from git, run `cargo update -p koob`, or set `rev` to `796293a` or later if you name one.
- **Fixed: `koob test` could die or stand still** after a test that ran out of time or stack. On a Mac two such tests were enough. Where time ran
  out inside of a function of the system, such as while reading a file, its lock stayed taken for the tests after it.
- **Fixed: code that ran, but did something else than it says.** `return` inside of `forEach` left the whole function. `rows[next()].pop()`, `shift`,
  `splice` and `sort` called `next` more than once. In a loop that changes its items, an inner variable with the item's name changed the item, and
  items that the loop added were gone through too. What comes after `??` ran even if it wasn't needed. After `return;` in front of a call became
  `return` with that call, `koob test` could take the old result from its cache.
- **Fixed: wrong results in rare places.** `NaN` in lists that share memory, `remainder` with a negative second number, loops that end at the largest or
  smallest `int`, `%` of very small numbers in the browser, `toFixed` of large numbers, and an object or map that is written right into a string and calls something.
- **Changed, all as in TypeScript:** `splice(i, 1)` and `at(i)` count from the end if `i` is negative, also if `i` is a variable, and `splice` past the
  end does nothing. Before, both depended on how it was written. Something can be changed through any `at(i)`, as in `rows.at(i).push(1)`. After `sort((a, b) => a.x - b.x || a.y - b.y)` the second part runs only for items that are equal in the first.
- **Changed:** `rows[f()] = g()` calls `f` first and then `g`, as in TypeScript, and so do `+=`, `push`, `splice` and `delete`. Before, it was the other way round.
- **Changed:** in a `match`, a name that is also a case of the enum is an error, because it fits every value. Write `Outcome.win`.
- **Changed:** `slice` of a string gives whole characters, those that start in its range. Before, it could cut one apart.
- **Changed:** `parseFloat` stops at a string that isn't a number, as the guide always said and `parseInt` does. `Number(s)` gives `NaN` for it.
- **New for Rust: `Script::load_restricted`** refuses rules that use the console, files, the clock or random numbers, in imports and after a change too.
- **New for Rust: `Value::try_hash`** gives up after as much work as you allow. Hashing counts as steps inside of a script, and `==` looks only once at what is shared.
- **Changed for Rust:** implementing the traits for the arguments of built-in code, and `Built::at`, are `unsafe`, because a wrong one breaks memory.
- Fixed at the border with Rust: enums that hold themselves could be cut apart, a changed type could mix up new fields, `quick` rounded single-precision numbers differently
  from `call`, a failed reload wasn't tried again, and loading a script took over the program's own alarm.
- Fixed: powers of negative numbers above 1024, and `Math.random()` with 32 bits could be exactly 1.
- Fixed in scripts for games: keys that overlap end each on their own, and `input` is worked out where the script says it, not at the start. Going on from an earlier
  moment in the browser forgets what came after it.
- **New: 15 more examples**, three of them games.
- Fixed in the tools: a saved replay can't hang every later test, a failing bot says where, paths work in the editor on Windows, and `rename.sh` stops before it overwrites a file.
- Faster: searching long texts that repeat, sorting lists that are shared, `startsWith` and `endsWith`, and compiling long conditions and chains of small functions.
- Fixed: `sort` with the name of a function, a string next to an enum whose cases hold values, `[] ==` a type with fields, `Math.max` with many values and a
  type parameter that depends on itself made the compiler crash or stand still. A loop that `break` inside of a value leaves counts as one that ends.
- **Changed: an enum in Rust needs names for its cases.** `koob::cases!` makes one, and its cases have to be those of the code. Before, two cases that changed places went unnoticed, because only their number was compared. `Case` is now called `UncheckedCase`, so that this has to be asked for, and a `bool` can't take the place of an enum any more.
- If a type has a field that Rust doesn't know, or the other way round, the error names it.
- **New: `quick` takes and gives a whole state**, as a `Value`, and lists that come back as a `Vec`. It can also call functions that return something and have `ref` parameters. In a rule with lists inside of lists, this took 2.4 times as long as Rust, where writing the lists, calling and reading them took far more.
