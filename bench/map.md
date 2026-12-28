# Finding a test from a function name

Run `python3 bench/map.py target/release/koob` with ripgrep and rust-analyzer on
PATH. Use `--tools map`, `--tools rg` or `--tools ra` to run just one. Set
`RUST_ANALYZER` to select another binary. Use `--lines 20000` to select one size.

Start with the name of a rule. Find its definition, the function that calls it and
the test that calls that function. Each result must locate the rule definition,
the caller definition, the call and the test declaration by file and line.
The script checks five different rules per size and
prints each time in order. The generated Koob and Rust programs contain one
independent rule, caller and test per ten lines, in 1, 10 or 100 files.

| Tool | Queries | What the reader sees |
| --- | ---: | --- |
| `koob map . NAME --tests` | 1 | The complete command output, including the signature and effects |
| `rg` on Koob | 2 | Both whole-word searches, each with the preceding line to identify the caller |
| rust-analyzer on Rust | 3 | A workspace symbol search, then two Find References requests. The client shows file, line and source for each result, including the enclosing header at each call |

A step is one query. We count bytes in these results as a proxy for reading,
excluding protocol messages, indexing and source read internally. The script
also reports source sizes. The clock includes process startup for both command
line tools. The Rust client talks to one running analyzer per size. It reports
time from launch to the first workspace symbol separately. It uses a local
`rust-project.json` with tests enabled and no dependencies, cargo check,
diagnostics or procedural macros.

## Measurements

Five different queries per size on Linux, low priority and warm filesystem
cache. One run used Koob at `173283b` in release mode, ripgrep 16.0.0 and
rust-analyzer 1.100.0. Byte counts and query times are medians. Times in
milliseconds include reading the results. Startup was measured once per size.

| Lines | Map bytes | First map | Warm map | rg bytes | rg ms | rust-analyzer bytes | Warm analyzer | Analyzer startup |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1,000 | 167 | 2.79 | 3.80 | 338 | 6.76 | 223 | 1.14 | 65 |
| 20,000 | 159 | 29.45 | 4.31 | 308 | 8.85 | 215 | 2.14 | 405 |
| 200,000 | 163 | 99.84 | 22.72 | 316 | 7.31 | 221 | 2.97 | 15,105 |

Each first map starts without an index. It includes checking the program and
writing the index if large enough. Each warm map starts a new process and
checks the source bytes again. The smallest example never writes an index.
On these inputs the map takes one query and shows fewer bytes at every size.
The warm analyzer is faster at every size. At 200,000 lines rg also wins on
time. The whole-program summaries took 3,212, 3,783 and 2,565 bytes respectively.

The 100 ms target held for every warm map. At 200,000 lines two first
queries missed it. The first queries took 99.44, 102.39, 99.84, 102.39
and 99.77 ms. Warm queries took 17.38, 22.72, 25.57, 26.03 and 17.58 ms.
Load varied. In another run of `--tools map` on the same build the median
was 218.37 ms on first lookup and 38.96 ms warm. At `d84b672` two runs
gave 87.85 and 172.36 ms on first lookup, 17.70 and 29.28 ms warm.

Independent files are a favorable case for four workers. Imports or shared declarations can require a single
check of the whole project after trying independent checks. On an earlier
build that combined all the groups before writing the index, four first
maps under load took 117–231 ms and 322–338 ms of process CPU time.
A single check without caching took 294–316 ms and 284–291 ms of CPU time
in the same trial. Faster feedback can take more total CPU time.
There is no 100 ms guarantee. Indexing does no work in the running game.

The analyzer warned that it could not find a path to watch. The client
verified every requested location. The benchmark makes no edits after startup.

The unique names and fixed layout make search easy. Both search clients
can assume that the line before a call identifies its enclosing declaration.
Real code can use aliases, reuse a name, pass callbacks or have several callers.
An editor may show less context or jump straight to a test. There are no
recordings, edits, deep call chains or ambiguous matches in this benchmark.
These times end when the results arrive. They say nothing about time to
understand the code, write a patch, run tests or execute the program.
