# Writing the same programs in Koob and Rust

Running a fresh Koob test suite took 6–9 ms across these six programs. The biggest
obstacle was finding a way to express the change in the first place. A room
server could replay an entire conversation correctly while making a client
wait forever for its first reply.

## Try the programs

From the repository root, build a release compiler and check all six pairs.

```sh
cargo build --release
python3 bench/write/run.py
python3 bench/write/bot/verify.py target/release/koob
```

The first script runs both test suites for each problem and compares the
complete output from live Koob, a native executable and optimized Rust
with a handwritten transcript. The second checks every allowed schedule
and upgrade prefix (174,250 inputs) and all 510 bot choices against a
separate model based on arrival times. To play a plan suggested by the bot,
run these commands. Each program also accepts its own `input.txt`.

```sh
echo LRRLRLLR | target/release/koob run bench/write/bot
echo 'LRRLRLLR LRRLLRLR' | target/release/koob run bench/write/fight
```

The links below lead to the shared specifications, rules for standard
input, and individual writing logs. The games print their state or board.
The room handles protocol commands locally over pipes. Its transport
supplies trusted names. There are no sockets or accounts.

## From a written description to a working program

For each problem the two implementations started with the same rules and
expected output. The table gives elapsed seconds from starting that language's
draft to **first correct output / initial tests green**, followed by seconds
spent in the build queue. Koob's green check includes a built transcript.
Rust's includes compiling the test executable with optimizations. Runs on
different problems overlapped. Some first drafts included fixture preparation,
and writing second meant knowing the algorithm already.

| Program and log | First draft | Koob seconds | Queue | Rust seconds | Queue |
|---|---|---:|---:|---:|---:|
| [Tower fight](../../bench/write/fight/) | Koob | 52.4 / 52.7 | 15 | 78.0 / 78.1 | 50 |
| [Card shop](../../bench/write/shop/) | Koob | 86.7 / 87.0 | 56 | 51.8 / 52.1 | 20 |
| [Daily course](../../bench/write/ball/) | Koob | 75.6 / 76.0 | 45 | 41.6 / 41.7 | 10 |
| [Room server](../../bench/write/chat/) | Rust | 52.0 / 52.5 | 30 | 73.3 / 73.5 | 50 |
| [Unit table](../../bench/write/units/) | Rust | 68.8 / 69.1 | 40 | 63.7 / 63.9 | 35 |
| [Tower bot](../../bench/write/bot/) | Rust | 33.3 / 33.6 | 20 | 49.5 / 49.6 | 35 |

No compiler errors in the twelve first drafts. All passed the initial
transcripts and tests. Additional checks changed the result in three places.

* A vertical tab separating words exposed the same mistake in two Rust
  programs. The shop rejected a valid join and the course rejected a winning
  shot. Rust's `split_ascii_whitespace` excludes byte 11. An explicit predicate
  fixed both. The expanded shop suites passed at 218.5 s in Koob and 167.2 s
  in Rust, the course suites at about 200 s and 215 s respectively.
* The room could answer only after the writer closed stdin. Switching Rust
  to `stdin().lines()` passed at 124.1 s. Koob required a library change.
  The open-pipe check passed after that change, about six minutes after
  starting the Koob draft, including time spent on other work.

Queue waits account for most of several observations. These numbers do not
establish which language gets a person from an idea to a finished game faster.

### How much had to be read and written

Counts use the o200k_base tokenizer on each UTF-8 file separately. For the
first complete set at `1d6cf7e`, read counts cover each shared brief up to
the writing log (one trailing newline), input and expected output. The bot
also reads the fight rules, another 652 Koob or 699 Rust tokens. Written
counts cover the source with tests, counting the rules once under fight.
These are reproducible file counts. Complete interaction token usage,
including repeated reads, planning and discarded text, was unavailable.

| Program | Shared read | Koob lines / written | Rust lines / written | Current Koob lines / written | Current Rust lines / written |
|---|---:|---:|---:|---:|---:|
| Fight | 567 | 101 / 1,005 | 139 / 1,090 | 97 / 968 | 140 / 1,119 |
| Shop | 522 | 110 / 1,173 | 153 / 1,349 | 110 / 1,173 | 154 / 1,377 |
| Course | 457 | 96 / 1,026 | 160 / 1,152 | 95 / 1,022 | 161 / 1,179 |
| Room | 517 | 75 / 770 | 116 / 846 | 77 / 780 | 118 / 878 |
| Table | 358 | 94 / 898 | 109 / 940 | 93 / 893 | 109 / 940 |
| Bot | 289 | 48 / 388 | 62 / 448 | 48 / 388 | 63 / 477 |
| Total | 2,710 | 524 / 5,260 | 739 / 5,825 | 520 / 5,224 | 745 / 5,970 |

The first Koob programs took 29% fewer lines and 10% fewer source tokens.
Formatting accounts for part of the line difference. Current counts include
the new library calls and explicit output buffering in Rust.

### Cost of running the tests again

Use `python3 bench/write/run.py --test-cost 3` to repeat this check.
Median of three fresh invocations on one CPU, with the source already on
disk. Each cell gives millions of retired user instructions / elapsed ms.
Koob runs `test --no-cache`. Rust compiles `main.rs` with `rustc --test`
and runs that binary with one test thread. Both Rust columns include the
linker. There is no Cargo incremental cache in this experiment. These tests
exercise the rules without building or replaying the command-line driver.

| Program | Koob | Rust default | Rust -O |
|---|---:|---:|---:|
| Fight | 30.9 / 6.7 | 306.5 / 107 | 532.2 / 144 |
| Shop | 35.4 / 6.1 | 395.3 / 102 | 1,107.4 / 289 |
| Course | 36.1 / 9.1 | 340.7 / 127 | 782.1 / 235 |
| Room | 32.1 / 6.7 | 496.6 / 169 | 1,789.1 / 428 |
| Table | 34.4 / 9.1 | 475.1 / 162 | 1,525.1 / 298 |
| Bot | 39.5 / 5.9 | 318.3 / 81 | 560.7 / 116 |

## What cost the most effort

The ranking weighs blocked behavior first, then mistakes that survived a
green run, then recurring manual work. It describes these six tasks.

| Rank | Koob | Rust |
|---|---|---|
| 1 | Reading until EOF blocked the first chat reply. | Whitespace rules silently broke two otherwise correct programs. |
| 2 | Commands and table rows need separate length checks and repeated field indexes. | Borrowed words, byte and character conversions, index types and mutable access complicate parsing and updates. |
| 3 | A local copy cannot stand in for a writable player or enemy. Finding the index and keeping it valid becomes part of the rules. | A test snapshot needs an explicit clone and equality and debug implementations on nested types. |
| 4 | A bad number needs a guard, then valid input gets parsed twice. | Each standalone test build links an executable. The delay accumulates over edits. |
| 5 | Bot tie breaking and absence of a previous best need hand-written conventions. | Matching output buffering requires extra code and explicit flushing. |

## Three small changes

### A reply before the next command

`for (const command of readInput().lines())` waits for EOF. The room now reads
one command per iteration. The newline stays on the string so a blank line
and EOF differ. The call flushes the previous replies before waiting.

```js
while (true) {
  const command = console.readLine()
  if (command == "") break
  for (const reply of handle(r, command)) console.log(reply)
}
```

The original compiler reported no function `console.readLine` and suggested
reading all the input. A bare `readLine()` now points to the
single-line operation. Tests cover input that spans buffer growth, a zero
byte, malformed UTF-8, blank lines, a final line without a newline, mixing
the two read calls, and keeping a pipe open between turns. A later Linux
check attached a directory to stdin. Both operations silently returned EOF
on a failed read. They now report `can't read standard input` at the call.
The first measurement predates this last error check.

### Read a checked integer once

The original compiler rejected `parseIntOr` and `Number.parseIntOr`, suggesting
`parseInt`, which stops on a malformed cell. The new call shares the signed
64-bit parser. For example, a table where zero is invalid can replace
`isInt(s) ? parseInt(s) : 0` with `Number.parseIntOr(s, 0)`. The caller still
checks the allowed range and excludes a leading plus. The fallback is an
ordinary argument, evaluated even on success. Use a separate validity check
where the entire integer range is legal.

### Picking a target

A tower hits the closest enemy. For equal distances it hits the first to arrive.
Sorting a copy gives the enemy but loses its position. The position matters
because the hit changes health in the original list. The base compiler
rejected `minIndexBy` and suggested printing or reading the guide. Here is
the search in the original fight.

```js
if (enemies.length == 0) return
let best = 0
for (let i = 1; i < enemies.length; i++) {
  if (enemies[i].steps < enemies[best].steps) best = i
}
```

With the library change the search is `const best = enemies.minIndexBy(e => e.steps)`.
Check `best >= 0` before the hit. The library compares keys with `<` once it has
the first key, so the first tie wins. It evaluates one key per item in list
order and keeps integer keys as integers, even above 2⁵³. Rust can go straight
from `enemies.iter_mut().min_by_key(|e| e.steps)` to changing that enemy.

### What the shorter calls cost

I kept the executables produced during the initial checks long enough to run
the same large inputs again, checking each against Rust. Median of five
runs in millions of retired user instructions. These compare whole programs,
including the compiler and library changes between builds.

| Built program | Initial | Current | Change |
|---|---:|---:|---:|
| Fight | 220.35 | 218.24 | −1.0% |
| Bot | 252.23 | 249.14 | −1.2% |
| Table | 52.51 | 50.15 | −4.5% |
| Course | 91.67 | 90.30 | −1.5% |
| Room | 47.36 | 51.39 | +8.5% |

The room now does more work per command to deliver replies while input
is still open. Keep `readInput()` for files and batches where EOF is fine.

## Running speed

With permission to use Linux hardware performance counters, run
`python3 bench/write/run.py --runs 5`. The command builds and checks the
examples before measuring. A list of folder names at the end selects a
subset. Measurements at `f29476f` used a release compiler, Linux x86-64, one
logical CPU, `MAX_CORES=1`, and rustc 1.100.0 with `-O -Ctarget-cpu=x86-64-v2`.
Elapsed measurements ran under an exclusive measurement lock. Other load
on the shared system can still affect them.

The first run used Rust `println!` per reply. It made the tower fight take
18.0 ms against 13.7 ms built. Rust now locks stdout once and buffers writes,
which **reversed that result**. Both room drivers flush between commands.
The table prints a single result. Every measured invocation has its entire
output checked against Rust on the same input. The harness rotates run order
and records five runs per size and mode. Elapsed time is measured separately
without the counter process. It includes process launch and pipes. Live
means a fresh `koob run` including compilation.

| Large input | Rust M instructions | Built M (× Rust) | Live M (× Rust) | Elapsed ms, Rust / built / live |
|---|---:|---:|---:|---:|
| 12,000 fights | 124.91 | 218.24 (1.75) | 388.85 (3.11) | 8.83 / 13.32 / 24.45 |
| 4,000 rematched rounds | 70.76 | 58.09 (0.82) | 118.38 (1.67) | 4.59 / 4.45 / 10.65 |
| 6,000 boards | 35.90 | 90.30 (2.52) | 182.66 (5.09) | 3.46 / 7.02 / 13.93 |
| 2,000 disconnect and catch-up cycles | 72.67 | 51.39 (0.71) | 96.53 (1.33) | 10.68 / 8.62 / 15.67 |
| 16,000 unit rows | 42.49 | 50.15 (1.18) | 116.38 (2.74) | 3.95 / 4.14 / 9.87 |
| 320 bot searches | 127.98 | 249.14 (1.95) | 446.37 (3.49) | 9.50 / 14.85 / 27.17 |

I repeated the comparison at `c91c928` after adding the input error check.
Large instruction counts changed by less than 0.01% outside the room.
The room took 51.57 M built and 96.72 M live, up 0.36% and 0.20%.
All six counted comparisons kept the same ordering. Elapsed time varied
substantially even under the lock. The second fight medians were 14.35 /
22.64 / 45.58 ms and the room took 21.10 / 16.43 / 25.90 ms. The shop
was effectively tied at 4.65 ms for Rust and built Koob. Fresh tests took
5.5–9.4 ms in Koob and 69–130 ms with default Rust compilation.

To estimate work after startup, subtract the median for half the input
from the large median. This also captures the effect of larger data
structures. It cannot predict the cost of a single call from a running host.

| Additional work | Rust M | Built M (× Rust) | Live M (× Rust) |
|---|---:|---:|---:|
| Fight | 62.26 | 108.98 (1.75) | 177.20 (2.85) |
| Shop | 35.22 | 28.92 (0.82) | 40.63 (1.15) |
| Course | 17.77 | 45.03 (2.53) | 73.71 (4.15) |
| Room | 36.15 | 25.57 (0.71) | 34.72 (0.96) |
| Table | 21.14 | 25.32 (1.20) | 39.37 (1.86) |
| Bot | 63.80 | 124.43 (1.95) | 202.24 (3.17) |

### Why the gaps matter

Separate live profiles on longer batches of the same shape locate the
following costs. Percentages include direct library calls. These samples
point to work worth changing. They cannot apportion the precise difference
between two compilers.

* Fight and bot use the same two-lane simulation and depth-first planner
  in both languages. Koob updates survivors and filters the list in separate
  passes. Rust uses `retain_mut` to combine them. Filtering accounted for
  24% of 428 fight samples and 23% of 561 bot samples. Target selection
  itself was much smaller. A faster planner would benefit every test that
  explores many possible ways to play.
* The course checks all 117 squares per board in both versions. Appending
  dots and water to each row took 30% of 472 samples. Koob also joins the
  rows. Rust pushes single characters into one string. This gap belongs to
  drawing the result as text as much as to the rules for moving the ball.
* The table checks rows and then resolves upgrades. Looking up the target
  cost took 28% of 178 samples, slicing another 15%. Rust borrows fields
  and uses a hash map. Koob makes string values and uses an ordered
  `Record`. IDs arrive in increasing order in the benchmark, favorable
  for insertion in Koob. Shuffled IDs were tested for correctness only.
* The shop has just two players, three cards and small replies. The room
  delivers in name order with three members. Rust uses a tree and a deque,
  Koob sorted keys and a three-message history. Reading the next command
  and flushing output accounted for 61% of 220 room samples. The shop and
  room wins in built instruction counts are specific to these small sizes.
  Live startup outweighs them on these runs.

## Larger changes to try

These sketches are proposals. The right-hand column is not accepted syntax.

| Need | Today | Proposed |
|---|---|---|
| Reject a malformed command and bind its fields together | `if (w.length == 2 && w[0] == "join") return connect(r, w[1])` | `match (w) { ["join", name] => connect(r, name), _ => invalid() }` |
| Update survivors and remove the rest in a single pass | `for (const e of enemies) move(e); enemies = enemies.filter(e => e.hp > 0 && e.steps > 0)` | `enemies.retain(e => { move(e); return e.hp > 0 && e.steps > 0 })` |
| Iterate a map in order with writable members | `for (const k of Object.keys(m)) if (m[k].online) m[k].seen = id` | `for (const [k, member] of Object.entries(m)) if (member.online) member.seen = id` |
| Compare candidate plans in priority order | `hp > best.hp \|\| (hp == best.hp && wave > best.wave)` | `(hp, wave) > (best.hp, best.wave)` |
| Distinguish a missing value from every valid integer | `if (isInt(s)) use(parseInt(s))` | `match (Number.tryInt(s)) { Some(n) => use(n), None => invalid() }` |

Start with survivor removal. It has a measured cost in both the fight and
the bot, and the exhaustive model can catch a change in arrival order.
Any writable traversal must keep earlier snapshots intact, define what
happens if the callback edits the collection itself, and preserve evaluation
order. Command patterns would be the next experiment for reducing mistakes
in the shop, room and table. They should check length before indexing and
avoid allocating a fresh list for the rest of a command.
