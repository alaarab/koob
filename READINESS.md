# Is Koob ready to replace Rust in Amper?

**Not as a replacement for the engine. It is ready for a trial with a small part of one game's rules, with the Rust
version kept beside it.** Rendering, sound, network and everything else that talks to the system stay in Rust.

Checked on 25 December 2026, with Koob at `58a31df` and Amper at `21744b6` (branch `release/2027-01-20`). Amper itself
uses an older Koob, `accbf1a`. These short names are from before this
repository was started fresh; Koob 0.1.0 has the same code as the last of them, `176e243`. Its Koob tests also pass with `58a31df`.

**The four real games were not looked at.** The only Amper game with Koob in it is the practice game, and only its
movement: 72 lines, tests included. Whatever this file says about real games is drawn from that and from made-up programs.

## 1. What is ready

- **Test**: a check passed. "Here" is a Linux computer with 4 cores. "GitHub" is this repository's
  checks. Linux, browsers and Android had passed for `58a31df` when
  this was written. For Windows, Macs and the iPhone simulator it means `9c56d04`, from earlier the same day.
- **Measured**: a number from this check. `bench/host` and `bench/suite.py` give them again.
- **Code**: read in the source, not tried.
- **Guess**: neither.

| Area | State | What that means | How we know |
|---|---|---|---|
| Language | Partly | Enough for rules: types, enums, lists, maps, generics, modules, and functions that take functions. No stored functions, no bytes or other small ints, no threads, and one size of decimals for a whole program. | Test, here. The last three are hours old. |
| Compiler | Partly | Random programs gave the same results with and without the optimizer, on one core and on several. The random tests found two bugs on 25 December, both fixed that day. | Test, here and GitHub |
| Speed, 64-bit decimals | Ready | `koob build` on one core takes from 0.3 to 2.9 times as long as plain Rust in 11 programs. Maps of words and recursion are the slow ones. | Measured |
| Speed inside Amper | Partly | A tick of 2,000 made-up units takes 0.06 ms, which is plenty. But Amper's rules use 32-bit decimals, and there a heavy loop took 25 ms built in and 72 ms loaded live, against 7.4 ms in Rust. Rules inside a Rust program also never use more than one core. | Measured, and code |
| Memory | Partly | An hour of play stayed level, and the worst tick took 0.2 ms in one run and 1.1 ms in another. But each tick that fails loses its memory: 600 failed ticks lost 70 MB. | Measured |
| Graphics card | Missing | Rules can't use it. An experiment on the branch `graphics-card` gave exact results in 236 random programs, on a simulated card. It isn't in Amper. | Test, here. Speed on a real card: unknown. |
| 3D | Missing in Koob | Amper draws in 3D, and Koob only says where things are. Koob has no shaders, meshes or cameras. | Test: the practice game's 3D arena drew in a browser |
| Sound | Partly | Rules can ask Amper to play or stop a sound by name. Koob can't mix or load sound itself, apart from simple tones on its own web pages. | Code. No test plays a sound through Amper. |
| Network | Partly | Koob has no network. Amper sends the data. The practice game predicts moves with Koob rules and stayed correct with simulated packet loss. Its conversion between Koob and Amper's network types is written by hand. | Test, here, in one process. Never between two computers. |
| Replays | Partly | The same input gives the same bits. A Koob state can be copied and compared, but there is no way to save one to a file or send it. | Test, here and GitHub, and code |
| Browser | Partly | Rules give the same bits in Chromium, Firefox and WebKit. The practice game ran in Chromium here with WebGL 2, and the player moved. | Test. Not tried: the game in Firefox, Safari or with WebGPU. |
| Android | Partly | Rules give the same bits in the emulator (x86). For ARM phones they are only built. No Amper game with Koob was built for Android. | Test, GitHub |
| iPhone | Partly | The same: the simulator on an Intel Mac, and only built for real iPhones. | Test, GitHub |
| Windows | Partly | Rules and the compiler pass on Windows, without the random tests, which run only on Linux and Apple Macs. The practice game with Koob was built for Windows and never started there. | Test, GitHub. The build was reported, not repeated. |
| Calls from Rust | Ready, for one match in a process | 32 ns for a quick call and 92 ns for a normal one. All Koob code in a process shares one lock. | Test and measured |
| Calls to Rust | Partly | Rules can call functions that the game offers, with numbers and texts. A panic there becomes an error with a line. Where Rust can't catch panics, as in browsers, it ends the game. Such a function must not use Koob itself. | Test, here |
| Tools | Partly | Tests, live reload, bots that look for broken rules, playing without a window, and marks for errors in the editor. No debugger, profiler, packages, renaming or completion. Amper's script panel only knows Rhai. | Test for what is there, and code |
| Error messages | Ready, with one gap | File, line and a hint. 104 typical mistakes are tested. A failure at run time gives one line, not the calls that led there. | Test, here |

## 2. What a game can use today

**Safe to try,** if the Rust version stays and can be switched back on:

- Small rules that turn numbers into numbers: movement, damage, cooldowns, scores, waves, prices.
- Rules that run in one match per process, on the player's computer or on a server.
- Tests, bots and `never` rules for game logic, even if the logic that ships stays in Rust.
- Changing rules while a game runs, on a developer's computer.

**Not yet:**

- The only copy of a game's rules in a match that counts.
- A server with several matches in one process. Four matches on four threads together did 24% fewer ticks than one alone.
- Heavy loops: thousands of things that each look at all the others, large path searches, physics.
- Saved games, or players who join in the middle, without code in Rust that converts each part of the state.
- Anything for a real phone.
- Rendering, shaders, mixing sound, network protocols, loading files.

## 3. Before the first real game ships with it

In this order. **Small** is one change. **Medium** is several changes with new tests. **Large** is a project with a
design of its own. These sizes are guesses.

| | Step | Size |
|---|---|---|
| 1 | Point Amper at a Koob commit that is on `main` ([pull request 108](https://github.com/alaarab/amper/pull/108) does that). `accbf1a` is only kept by a closed pull request. | Small |
| 2 | Pick one small rule of one real game. Write it in Koob, run both versions on recorded matches, and compare after every tick. This is the first real evidence, so do it before the bigger steps. | Medium |
| 3 | Run the check for exact results on a real Android phone, a real iPhone and a Windows computer. Then start the practice game with Koob on each, and make that a regular check in Amper. | Medium |
| 4 | Decide what a game does when a tick fails, and stop failed ticks from losing memory. | Medium |
| 5 | Give a Koob state a file format with a version, for saves, replays and joining a match. | Medium |
| 6 | Connect a Koob state to Amper's `Rules` and `Predicted`, so that a game doesn't convert it by hand. | Medium |
| 7 | Only for servers with several matches in a process: give each match its own memory, without the shared lock. Until then, use a process for each match. | Large |
| 8 | Only for heavy rules: faster 32-bit decimals, and loops on several cores inside Amper. | Medium to large |
| 9 | Freeze a version of Koob for the game, and play for some weeks with testers, with a switch back to Rust. | Medium |

## 4. Before the whole engine can move

Amper has about 369,000 lines of Rust and 4,800 lines of shaders. Everything here comes on top of section 3:

| What Koob needs | Why | Size |
|---|---|---|
| Bytes, small ints, and 32-bit and 64-bit decimals together | File formats, network packets, vertex data | Large |
| Functions that can be stored, and a way to describe what types have in common | Callbacks, plugins, systems that can be swapped | Large |
| Calls to C and to Rust packages without writing each by hand | Windows, sound devices, phones, wgpu, physics | Large |
| Threads, and waiting for things | Loading, sound, servers | Large |
| Control over memory layout, and no shared lock | Rendering without copies, steady frame times | Large |
| Shaders and data that stays on the graphics card | 3D | Large |
| Several numbers in one instruction (SIMD) | Animation, sound, culling | Large |
| Packages, a debugger and a profiler | Work on a program of this size | Large |
| Then the move itself, one crate at a time, each compared with the old one | | Larger than all of the above |

**My advice is not to plan this.** Slow rebuilds and hard-to-change rules are what Koob solves, and moving the rules
gets most of that. The engine would lose Rust's libraries and years of testing for little that a player sees. Look at
it again when two real games have shipped with Koob rules.

## 5. The five biggest risks

1. **It is one day old.** The first commit is from 24 December 2026. No player has used it, and everything known about
   it comes from tests written along with it. Random tests found two compiler bugs on 25 December alone, so expect more.
2. **A difference between two devices would break online matches and replays.** Results were the same on every system
   that was tried, but no real phone has run it, and nothing has played between two different computers.
3. **Koob and Amper only know each other from one small game.** A real game may need something that is missing, or that is
   too slow with 32-bit decimals.
4. **Servers and failures.** The shared lock limits a server, and a rule that keeps failing eats memory until the process
   ends.
5. **Only this project maintains it.** Rust has thousands of people, a stable language and tools for every
   system. A bug in Koob's compiler waits for you, also on the day a game ships.

## 6. What another team should test first

Start with what would hurt most. All commands run from this repository's folder and need Rust and clang.

**1. The same bits on real devices.** Nobody has done this. It prints `42 lines are the same`, or the first difference.

```
cargo run --release --features live --manifest-path tests/built/Cargo.toml       # Linux, Mac, Windows
```

For an ARM Android phone, connected with `adb`, on Linux with the NDK in `$NDK`:

```
rustup target add aarch64-linux-android
bin=$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin
export CC_aarch64_linux_android=$bin/aarch64-linux-android26-clang AR_aarch64_linux_android=$bin/llvm-ar
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$CC_aarch64_linux_android
cargo build --release --target aarch64-linux-android --manifest-path tests/built/Cargo.toml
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
seeds than 1. Here they ran for seconds, not hours.

```
cargo build --release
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

**5. A real graphics card,** only if the experiment matters to you: `cargo run --release --features gpu --example gpu` on
the branch `graphics-card`.

## What was not tested

- Any of the four real games, their rules, their size or their speed.
- A real phone, Safari itself, and a real graphics card.
- Amper with Koob on Windows, on a Mac, on Android or on an iPhone.
- An online match between two computers, or between two kinds of systems.
- A replay from a real game, or an old replay with newer rules.
- Sound started by Koob rules.
- More than an hour of play, a night of random tests, and memory and battery on phones.
- Steam, consoles, and whether app stores accept a game with Koob in it. Rules become ordinary machine code in the game, so
  I expect no trouble, but that is a guess.
- Security: whether rules or network data from a stranger could do harm.
