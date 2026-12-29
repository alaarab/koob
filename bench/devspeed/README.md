# Save to pixels

Use a fresh copy of **one** starter per writer, including hidden files.
Give each writer spec.md and the same record.md instructions. Keep the
other project, the judge and measurements out of sight. Start both clocks
at first sight of the spec. Give each writer the same time budget and
access to the installed toolchain and language docs. Collect the record
before running the judge.

From here, with an absolute path in KOOB (or koob on PATH), run

~~~sh
python3 accept/judge.py koob /path/to/finished/koob
python3 accept/judge.py rust /path/to/finished/rust
python3 see.py --pictures
python3 see.py
python3 builds.py
~~~

Use Linux x86-64 with clang, lld, stable Rust with wasm32-unknown-unknown,
Python 3, Node, Playwright and Chromium. PLAYWRIGHT can point at the Node
module and CHROMIUM at the executable. Both measurements use temporary
copies. Set TMPDIR to choose their parent. For the final measurements
pass `--source /path/to/finished` with both projects under it. The edit in builds.py finds
the first target as `x: 1, y: 1` or `(1, 1)`. Leave ink on its original two lines so each
edit changes a single line including the field, initializer and reader.

## What counts

- The judge compares all seven rows on every turn including turn zero.
  Both terminal and page call the same board function. The judge checks
  symbols, so inspect any changes to the supplied drawing code separately.
- `--pictures` compares SHA-256 of all RGBA bytes in the 480 by 336 canvas
  before input and after each of ten waits across the three starter modes.
  It also checks that a target moves and the picture wraps.
- Start timing immediately before saving by rename. Stop on receipt of
  canvas readback from the same headless Chromium tab, sampled on animation
  frames without a GPU. This includes automation overhead and frame
  scheduling. Physical display latency is outside the measurement.
- After one wait, change the sample colour literal, add to it in the
  function body, or add and read a field in the game's Ink value. Time
  15 distinct values per kind. Restore the original between trials and
  verify its pixels off the clock. Check the moved target on every edit.
  This checks one visible move. Both reloaders rebuild state by replay.
  Koob replays idle ticks too, so later edits can cost more.
- Rust restart runs Cargo's page runner and navigates the warm tab again.
  This excludes launching a fresh browser. Rust reload uses a small custom
  watcher and a fresh WebAssembly instance in the existing page. The
  browser holds the input list. No framework or asset pipeline is needed.
  That setup is supplied free to the writer. Koob includes its usual test
  run and player controls. The Rust watcher polls source files every 5 ms
  and only builds the game. These are different amounts of work.
- Each build profile starts with empty project and target directories
  apart from source, installed tools and standard libraries. Disk caches
  can be warm. One edit moves the first target. Check measures type checking.
  Dev measures server start or save through receipt of the unoptimized
  module over loopback, including Koob JSON decoding. Web produces a
  standalone optimized HTML page with its runtime. Native produces an
  optimized terminal judge program without the browser. Bytes refer to
  those three different artifacts. Each build is one observation, so
  run builds.py several times. Commands are waited for without a timeout
  argument, because Python then only looks every 50 ms.
- Game lines count the writer's file. Language lines include the host
  written in that language. Both omit blank and comment lines. Report
  the supplied Rust Python and HTML support separately from writer effort.
- When available, Linux hardware counters count user instructions for
  the harness and its descendants, including browser work during a save.
  Multiplexed counts fail the run. No cycles are sampled. Shared-machine
  wall times and one writer per language cannot establish a general ranking.
