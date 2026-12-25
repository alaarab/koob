# Is Koob ready to replace Rust in Amper?

**Not as a replacement for the engine. It is ready for a trial with a small part of one game's rules, with the Rust
version kept beside it.** Rendering, sound, network and everything else that talks to the system stay in Rust.

First checked with Koob 0.1.0 and Amper at `21744b6`, on a Linux computer with 4 cores. Three things that were missing then have
been fixed since, and their numbers here are new: failing rules lost memory, all rules in a process shared one lock, and
loops with 32-bit decimals were slow. The new numbers come from an Apple M4 and from a Linux computer with an i7-12700K.

**Three small rules of one real game ran beside their Rust versions, and gave the same results.** See "The first trial" below. No whole
game has been tried. The only Amper game with Koob in it is the practice game, and only its movement: 72 lines, tests included.

## 1. What is ready

- **Test**: a check passed. "Here" is one of the two computers above. "GitHub" is this repository's
  checks on Linux, Windows, Macs, browsers, Android and the iPhone simulator, which have to pass before each change.
- **Trial**: reported by those who ran the first trial, not repeated here.
- **Measured**: a number from this check. `bench/host` and `bench/suite.py` give them again.
- **Code**: read in the source, not tried.
- **Guess**: neither.

| Area | State | What that means | How we know |
|---|---|---|---|
| Language | Partly | Enough for rules: types, enums, lists, maps, generics, modules, and functions that take functions. No stored functions, no bytes or other small ints, no threads, and one size of decimals for a whole program. | Test, here. The last three are new. |
| Compiler | Partly | It has computed wrong results without an error in two cases, see "Two wrong results without an error" below. Both are fixed, and random programs are now also compared with the same ones in Python. After both fixes, a run of five and a half hours found no wrong result in 1.2 million random programs, see "The long run" below. | Test, here and GitHub |
| Speed, 64-bit decimals | Ready | `koob build` on one core takes from 0.3 to 2.9 times as long as plain Rust in 11 programs. Maps of words and recursion are the slow ones. | Measured |
| Speed inside Amper | Partly | A tick of 2,000 made-up units takes 0.05 ms, which is plenty. A heavy loop with 32-bit decimals, built in, takes 0.79 times as long as in Rust on Linux (4.6 ms against 5.8) and the same on the M4 (3.4 ms). Loaded live it takes 1.22 times as long on Linux (7.1 ms), and 1.9 times on the M4 (6.4 ms), because the compiler for live code doesn't use vector instructions. Live loading is for development, so that is left as it is. **Small calls are slow next to Rust, see "Calls from Rust".** Rules inside a Rust program never use more than one core. | Measured on one core, on Linux with gcc 13.3 on a quiet computer, in turns with Rust, the fastest of ten |
| Memory | Ready | An hour of play stayed level, and the slowest tick took about 1 ms. A tick that fails gives back all the memory it used: 600 failed ticks leave nothing behind. | Test and measured |
| Graphics card | Missing | Rules can't use it. An experiment on the branch `graphics-card` gave exactly the same results as the processor on an NVIDIA RTX 3080 and an Apple M4, and in 236 random programs on a simulated card. Data doesn't stay on the card between two loops yet, and that is the open point. It isn't in Amper. | Test and measured |
| 3D | Missing in Koob | Amper draws in 3D, and Koob only says where things are. Koob has no shaders, meshes or cameras. | Test: the practice game's 3D arena drew in a browser |
| Sound | Partly | Rules can ask Amper to play or stop a sound by name. Koob can't mix or load sound itself, apart from simple tones on its own web pages. | Code. No test plays a sound through Amper. |
| Network | Partly | Koob has no network. Amper sends the data. The practice game predicts moves with Koob rules and stayed correct with simulated packet loss. Its conversion between Koob and Amper's network types is written by hand. | Test, here, in one process. Never between two computers. |
| Replays | Partly | The same input gives the same bits. A Koob state can be copied, compared, and saved as bytes for a file or another computer. Newer code can read them, with fields and cases matched by name. Nothing in Amper uses that yet. | Test, here and GitHub |
| Browser | Partly | Rules give the same bits in Chromium, Firefox and WebKit. The practice game ran in Chromium here with WebGL 2, and the player moved. | Test. Not tried: the game in Firefox, Safari or with WebGPU. |
| Android | Partly | Rules give the same bits in the emulator (x86). For ARM phones they are only built. No Amper game with Koob was built for Android. | Test, GitHub |
| iPhone | Partly | The same: the simulator on an Intel Mac, and only built for real iPhones. | Test, GitHub |
| Windows | Partly | Rules and the compiler pass on Windows, without the random tests, which run only on Linux and Apple Macs. The practice game with Koob was built for Windows and never started there. | Test, GitHub. The build was reported, not repeated. |
| Calls from Rust | Ready, but slow for small rules and for a state with lists | **A small call costs about ten times as much as in Rust.** In the trial, a damage rule took 48 ns built in and 51 live, against 4 in Rust, and a rule that takes lists 77 and 76, against 9. **A rule that keeps a state with lists inside of lists costs 20 to 25 times as much:** 4 to 5 µs a tick against 0.2 (busy machine, no quiet timing, no long run for this rule). Since then a quick call can take such a state: a made-up rule of the same kind took 130 ns against 55 in Rust (busy machine), and the trial's rule has not been measured that way yet. That is little for some thousand calls in a tick, and too much for millions. One call that does the work of a whole tick avoids it. In a small benchmark on the M4, a quick call took 22 to 29 ns and a normal one about 90. Each `Script` has memory and a lock of its own: four matches on four threads do three times as many ticks as one alone, the same as four separate processes on that computer. | Trial, test, also with a thread sanitizer, and measured |
| Calls to Rust | Partly | Rules can call functions that the game offers, with numbers and texts. A panic there becomes an error with a line. Where Rust can't catch panics, as in browsers, it ends the game. Such a function must not use Koob itself. | Test, here |
| Tools | Partly | Tests, live reload, bots that look for broken rules, playing without a window, and marks for errors in the editor. No debugger, profiler, packages, renaming or completion. Amper's script panel only knows Rhai. | Test for what is there, and code |
| Error messages | Ready, with one gap | File, line and a hint. 113 programs with a mistake are tested. In the trial, rules were broken in 18 ways: 9 were refused before the first call, 8 gave an error, and one was harmless. A failure at run time gives one line, not the calls that led there. | Test, here, and trial |

### The first trial

Two small rules of one real game, one for damage and one that chooses a target from lists, ran in Koob beside the Rust version, built in
and loaded live. With the compiler at `796293a`, every result had the same bits:

| | Compared with Rust |
|---|---|
| Recorded matches | 139,473 hits and 3,339,662 choices of a target |
| Made up | a million hits and 250,000 armies |
| Ten minutes of new fights | 10.6 million hits and 255 million choices |

In those ten minutes, the memory of the program was between 13.0 and 14.3 MB. Neither rule uses
lists inside of lists, which the second fault below needed.

A third rule does. Its state has lists inside of lists and stays in Koob from tick to tick. With the compiler at `f00b36b`, it gave the
same as Rust, built in and live, in 1,000 recorded fights with 394,042 ticks, in 111,150 orders of events, and in 20,000 made-up fights.
Broken in nine ways, it was either harmless or refused before the first call in five, and gave an error in four, which left the state as it was.
In an earlier round, at `796293a`, older copies of the state also stayed as they were after failed calls and after reloads.
**It is slow next to Rust:** 4 to 5 µs for a tick with about two events, against 0.2 µs, so 20 to 25 times as long. This is a rough figure:
busy machine, no quiet timing, no long run for this rule.

Since then, `quick` takes and gives such a state without writing and reading its lists around each call. In a neutral, made-up rule with 72 units,
lists inside of lists and one to three events, a call took 130 ns against 55 in Rust, 2.4 times as long, on a busy M4. With an older copy of the state kept
at each step it took 671 ns, and the way before took 2,087. The trial's own rule for such a state, on a busy PC, the fastest of ten: 144 ns in Rust, 385 built in and 370 live.

**Then a whole system of that game ran in Koob, with 0.1.1.** In 180 recorded matches all 32,033 fights were the same as in Rust: 60 matches built
in with a call every 30 steps, 60 with a call at every step and the whole state compared, and 60 loaded live. On a busy PC a whole step took 19 %
longer than with Rust alone with a call each second, and 42 % with one at every step. A changed number was in the next fight 40 ms after the save.
Of eleven rules made wrong on purpose nine were found, one was refused at the start, and one is about a case that those matches don't have. Not
measured: a quiet PC, and a run of many hours.

**The trial also found a gap.** The cases of an enum were only compared with Rust by number, so two that changed places in the code went
unnoticed, and one did what the other should. Now an enum in Rust needs names from `koob::cases!`, which are compared. The number alone is
only there for those who ask for an `UncheckedCase`. The trial tried it: two swapped cases are refused by name. This changed nothing in the compiled code: 1,350 random programs give byte for byte the
same before and after it.

**What this doesn't show:** nobody played with these rules, and they are three rules, not a game.

### The long run

With the compiler at `796293a`, which has both fixes below, the random tests ran for five and a half hours on an Apple M4, on up to four cores
and with new seeds each time:

| | Number | Differences |
|---|---|---|
| Programs compared with the same ones in Python | 262,609 | none |
| Programs whose copies have to stay copies | 63,456, of these 15,872 with checked memory | none |
| Programs with and without the optimizer | 122,051 | none |
| Programs on one core and on several | 47,753 | none |
| Programs with type parameters, or functions as arguments, and the same without | 558,673 | none |
| Programs with maps, in several files, or with known results | 152,454 | none |
| Broken or random source | 488,740 | an answer each time, no crash |
| Edits while the program is watched, or with results kept | 146,985 | none |

The first round didn't write down its numbers for the first two rows, so they are missing here. In the last round the run was paused twice,
because the disk was almost full, and two programs ran past their time limit in the second pause, of five minutes. The tests reported both as different. Each was then run nine more
times, with and without the optimizer and on several cores, and gave the right result every time.

What changed since then is only at the border to Rust: 3,500 random programs still compile to exactly the same code, for `run` and for `build`.

### Two wrong results without an error

Both were in the optimizer, both from the first public version, 0.1.0, until 25 December 2026, and both in loaded and built-in rules.
Both were found in one night.

**A loop took a variable for unchanged that had changed.** Code that compared it later took the wrong way. It needed a variable that
gets its value from a second one, where the second one is only sometimes written in the loop, from the first. This printed `one`, and `last` is 3:

```ts
let hp = 3
let last = 1
for (const x of [1, 2, 3]) {
  const before = last
  if (x > 5) hp = before
  last = hp
}
console.log(last == 1 ? "one" : "three")
```

A random test for something else, functions as arguments, met it after about 28,000 programs (fixed in pull request 11).

**A copy changed with what it was made from.** It needed a list whose items hold lists, a `slice` of it or a copy that came back through
`ref`, and then a direct write to an inner list. After this, `before[0].xs[0]` was 9 as well:

```ts
type Unit = { xs: int[] }
let units: Unit[] = [{ xs: [] }]
units[0].xs = [1, 2, 3]
units[0].xs[1] = 5
const before = units.slice(0)
units[0].xs[0] = 9
```

It was found while asking why no test noticed some faults that had been planted in the optimizer on purpose (fixed in pull request 14).

**Why the tests had missed them:** they never made such programs. So the many random programs that had passed said nothing about it.

**What changed since:**

- `tests/fuzz_reference.py` writes each random program twice, for Koob and for Python, so a mistake that all of the compiler shares shows up too.
- `tests/fuzz_copies.py` shares values in every way that the language has and changes one side in every way, three deep and more. A part of
  the programs runs in checked memory. `tests/built/src/copies.rs` does the same with values that Rust holds.
- Both count what they make, and fail if one kind gets rare. Every random test now has a smallest number of programs or steps, prints it,
  and fails below it. Before, the new test for copies once passed without having tried a single program. The page tests were skipped on GitHub
  and shown as passed; they run there now.
- The tests were tested: 81 faults were planted in the compiler, the runtime and the code for Rust, one at a time. The tests find 68 of
  them, most within 100 programs. The other 13 are all in the optimizer, and change no result as far as we can tell:
  - Two take an exact product for one of 32 bits. It is only read where it gets rounded, and writing it into 32 bits rounds it the same way.
  - Three leave out that `unique`, `push` and `insert` can share what is inside of a list. They only copy a list that is shared already, and that was noticed before.
  - Two leave out the same for `sortBy`, which holds on to its list first, and that is noticed.
  - Four leave out that a loop shares lists. A loop that changes an inner list also writes it back, and that alone makes the optimizer forget it.
  - One keeps what was found out inside of an `if`, about values that nothing after it can reach. One changes an order that only decides how much is left out.

  These are reasons, not a formal proof. With nine of the 13, the compiler made exactly the same code for 3,500 random programs.

**What to conclude:** a wrong result without an error is the worst fault that a language can have. Two in one night means that there may be
more. Compare rules with the Rust version on recorded matches before you trust them, and build them once with `SKIP_OPTIMIZER=1` to
compare Koob with itself.

## 2. What a game can use today

**Safe to try,** if the Rust version stays and can be switched back on:

- Small rules that turn numbers into numbers: movement, damage, cooldowns, scores, waves, prices. If one is called very often in
  a tick, give it all the work in one call.
- Rules on the player's computer or on a server, also with several matches in one process. Each needs its own `Script`.
- Heavy loops with 32-bit decimals on one core, if they are built in.
- Tests, bots and `never` rules for game logic, even if the logic that ships stays in Rust.
- Changing rules while a game runs, on a developer's computer.

**Not yet:**

- The only copy of a game's rules in a match that counts.
- Work that needs several cores within one match, such as physics for a large world.
- Saved games, or players who join in the middle, without code in Rust that converts each part of the state.
- Anything for a real phone.
- Rendering, shaders, mixing sound, network protocols, loading files.

## 3. Before the first real game ships with it

In this order. **Small** is one change. **Medium** is several changes with new tests. **Large** is a project with a
design of its own. These sizes are guesses.

| | Step | Size |
|---|---|---|
| 1 | Done for three small rules, see "The first trial". Next, let one of them decide in real play, with the Rust version running beside it and compared after every tick. | Medium |
| 2 | Run the check for exact results on a real Android phone, a real iPhone and a Windows computer. Then start the practice game with Koob on each, and make that a regular check in Amper. | Medium |
| 3 | Decide what a game does when a tick fails. The state from before it is still there, and no memory is lost. | Small |
| 4 | Give a Koob state a file format with a version, for saves, replays and joining a match. | Medium |
| 5 | Connect a Koob state to Amper's `Rules` and `Predicted`, so that a game doesn't convert it by hand. | Medium |
| 6 | Only for rules that are too heavy for one core: loops on several cores inside Amper. | Medium to large |
| 7 | Freeze a version of Koob for the game, and play for some weeks with testers, with a switch back to Rust. | Medium |

## 4. Before the whole engine can move

Amper has about 369,000 lines of Rust and 4,800 lines of shaders. Everything here comes on top of section 3:

| What Koob needs | Why | Size |
|---|---|---|
| Bytes, small ints, and 32-bit and 64-bit decimals together | File formats, network packets, vertex data | Large |
| Functions that can be stored, and a way to describe what types have in common | Callbacks, plugins, systems that can be swapped | Large |
| Calls to C and to Rust packages without writing each by hand | Windows, sound devices, phones, wgpu, physics | Large |
| Threads, and waiting for things | Loading, sound, servers | Large |
| Control over memory layout | Rendering without copies, steady frame times | Large |
| Shaders and data that stays on the graphics card | 3D | Large |
| Several numbers in one instruction (SIMD) | Animation, sound, culling | Large |
| Packages, a debugger and a profiler | Work on a program of this size | Large |
| Then the move itself, one crate at a time, each compared with the old one | | Larger than all of the above |

**My advice is not to plan this.** Slow rebuilds and hard-to-change rules are what Koob solves, and moving the rules
gets most of that. The engine would lose Rust's libraries and years of testing for little that a player sees. Look at
it again when two real games have shipped with Koob rules.

## 5. The five biggest risks

1. **It is new, and it has computed wrong results.** No player has used it. What is known about it comes from tests written along
   with it and from three small rules in a trial. Four compiler bugs were found in the first days, two of them silent. Expect more.
2. **A difference between two devices would break online matches and replays.** Results were the same on every system
   that was tried, but no real phone has run it, and nothing has played between two different computers.
3. **Koob and Amper only know each other from one small game and three rules.** A real game may need something that is missing, or that is
   too slow.
4. **The newest parts are in the middle of everything.** Memory for each match, what happens after a failure, and 32-bit
   arithmetic all changed at once. Random tests cover each of them, but no server has run for days with them.
5. **Only this project maintains it.** Rust has thousands of people, a stable language and tools for every
   system. A bug in Koob's compiler waits for you, also on the day a game ships.

## 6. What another team should test first

Start with what would hurt most. All commands run from this repository's folder and need Rust and clang.

**1. The same bits on real devices.** Nobody has done this. It prints `58 lines are the same`, or the first difference.

```
cargo run --release --features live --manifest-path tests/built/Cargo.toml --bin check       # Linux, Mac, Windows
```

For an ARM Android phone, connected with `adb`, on Linux with the NDK in `$NDK`:

```
rustup target add aarch64-linux-android
bin=$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin
export CC_aarch64_linux_android=$bin/aarch64-linux-android26-clang AR_aarch64_linux_android=$bin/llvm-ar
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$CC_aarch64_linux_android
cargo build --release --target aarch64-linux-android --manifest-path tests/built/Cargo.toml --bin check
adb push tests/built/target/aarch64-linux-android/release/check /data/local/tmp/
adb shell /data/local/tmp/check
```

These phone commands follow what GitHub does for the emulator, and were not tried on a phone. A real iPhone needs a
signed app around the same check, which doesn't exist yet.

**2. A server and rules that fail.** Change `bench/host/rules/rules.koob` to look like your game, then:

```
cargo build --release --features live --manifest-path bench/host/Cargo.toml
bench/host/target/release/host matches     # several matches at once
bench/host/target/release/host fail        # 600 ticks that fail
bench/host/target/release/host long        # an hour of play, and the slowest tick
bench/host/target/release/host cores       # a heavy loop against Rust, with the same results
```

**3. The compiler, for a night.** Each takes a seed and a number of seconds, and stops at the first difference. Use other
seeds than 1. Here they ran for five and a half hours, see "The long run".

```
cargo build --release
python3 tests/fuzz_reference.py target/release/koob 1 28800  # the same program in Python
python3 tests/fuzz_copies.py target/release/koob 1 28800     # copies that have to stay copies
python3 tests/fuzz_opt.py target/release/koob 1 28800        # with and without the optimizer
python3 tests/fuzz_cores.py target/release/koob 1 28800      # one core and several
python3 tests/fuzz_values.py target/release/koob 1 28800     # against Python
python3 tests/fuzz_source.py target/release/koob 1 28800     # broken source
```

**4. A bad connection.** In Amper's folder. Then try it between a phone and a computer, which has no command yet.

```
cargo run --release -p practice_koob -- --headless --loss
cargo run --release -p practice_koob -- --check              # a million moves in Rust and in Koob
```

**5. Another graphics card,** only if the experiment matters to you: `cargo run --release --features gpu --example gpu` on
the branch `graphics-card`.

## What was not tested

- A whole real game. Only three small rules of one were tried, and the speed of the third only roughly.
- A real phone, Safari itself, and graphics cards other than the two above.
- Amper with Koob on Windows, on a Mac, on Android or on an iPhone.
- An online match between two computers, or between two kinds of systems.
- A whole replay from a real game, or an old replay with newer rules.
- Sound started by Koob rules.
- More than an hour of play, and memory and battery on phones.
- Steam, consoles, and whether app stores accept a game with Koob in it. Rules become ordinary machine code in the game, so
  I expect no trouble, but that is a guess.
- Security: whether rules or network data from a stranger could do harm.
