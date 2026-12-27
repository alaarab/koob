# Six small game libraries

Run `koob test examples/parts` and `koob run examples/parts` from the repository root.
[The example](main.koob) seats two players, deals the turn order and sends both
runners around a wall. They reach the flag on the same tick. The result is
`Finish order [11, 10]` every time.

Each module stands alone. Import just the functions your program uses. The paths
below work from a file beside these modules. Adjust them relative to your source.
For a replay, keep the initial state, tick numbers and ordered inputs, including
the commands as originally sent. Save the whole state on rewind, including any
pending events and the partly drawn bag. All six modules use integer arithmetic
and have no external effects.

## [Timers and cooldowns](ticks.koob)

```js
import { cooldown, tryUse, after, takeDue } from "./ticks"

test("a dash and a periodic hit", () => {
  let dash = cooldown()
  expect(tryUse(dash, 10, 5))
  expect(!tryUse(dash, 14, 5))
  let poison = after(10, 3)
  expect(takeDue(poison, 20, 3)).toBe(3)
})
```

A dash becomes available on tick 15. A late dash starts its own cooldown.
The hits fall on 13, 16 and 19 even if the clock jumps. Use `ready` and
`remaining` to inspect a deadline. Use nonnegative ticks, positive periods
and deadlines that fit in an `int`.

## [Seeded draws](draws.koob)

```js
import { bag, draw as pick, deal } from "./draws"

test("same first card", () => {
  let cards = bag(1, [10, 20, 30])
  const first = match (pick(cards)) { Pick(id) => id, Empty => -1 }
  expect(first).toBe(deal(1, [10, 20, 30])[0])
})
```

A bag uses the low 32 bits of the seed. Each list position is one ticket.
Supply distinct values for distinct results. Drawing from an empty bag
returns `Empty` without advancing the generator. For a whole deck, `deal`
returns the same order in one call. Both reject an incomplete final block
of random words before reducing to an index. Use at most 2³² tickets.

## [Shortest paths](path.koob)

```js
import { shortestPath } from "./path"

test("go around a wall", () => {
  const board = { width: 3, walls: [false, true, false, false, false, false] }
  expect(shortestPath(board, 0, 2)).toBe([0, 3, 4, 5, 2])
})
```

Cells count from zero in row order. Breadth-first search visits east, south,
west, then north. Both endpoints are included. Invalid grids, invalid cells,
blocked endpoints and unreachable destinations give an empty path.

## [Nearby points](nearby.koob)

```js
import { spatialGrid, forNeighbors } from "./nearby"

test("a hit exactly on the boundary", () => {
  const g = spatialGrid([{ x: 1, y: 1 }, { x: 4, y: 5 }], 8, 8, 4)
  let hits: int[] = []
  forNeighbors(g, 0, 5, j => { hits.push(j) })
  expect(hits).toBe([1])
})
```

Build a snapshot after moving the points. Queries exclude the source and
include other points at the same position. They visit cells in row order,
then points in input order. Coordinates start at zero. Points outside the
width and height are absent. Use positive dimensions up to 2³¹ − 1 and a
positive cell size near the usual radius. The grid allocates one head per
cell, including empty cells. Very small cells on a large board can exhaust
memory.

## [Events by tick](events.koob)

```js
import { tickEvents, enqueueAt, nextEvents } from "./events"

test("two actions in one tick", () => {
  let q = tickEvents<string>(7)
  enqueueAt(q, 7, "open")
  enqueueAt(q, 7, "score")
  expect(nextEvents(q)).toBe(["open", "score"])
  expect(!enqueueAt(q, 7, "late"))
})
```

Call `nextEvents` once per tick. It advances before handlers run, even on
empty ticks. Only pending ticks need buckets. Equal ticks preserve insertion
order and duplicates. The next tick must fit in an `int`.

## [Seats, ready and rematch](lobby.koob)

```js
import { openLobby, seatCommand, SeatAction, receiveSeat, finishRound } from "./lobby"

test("an old confirmation cannot start another round", () => {
  let room = openLobby(7, 1)
  expect(receiveSeat(room, 42, seatCommand(room, 0, SeatAction.Sit)))
  const ready = seatCommand(room, 0, SeatAction.Ready)
  expect(receiveSeat(room, 42, ready))
  expect(finishRound(room, 7, 1))
  expect(!receiveSeat(room, 42, ready))
  expect(receiveSeat(room, 42, seatCommand(room, 0, SeatAction.Rematch)))
})
```

Give each room a fresh ID and each player a positive ID. The caller supplies
the authenticated sender separately. Construct a command from the view the
player saw and keep that command intact in transit. A roster or phase change
invalidates old commands and votes. Different seats can vote from the same
view. A delayed leave from before that seat voted is stale. Every seat must
vote to start. Only the host should call `finishRound`, with the room ID and
round it actually finished. [Replay tests](replay.koob) exercise delayed
delivery and exact ticks above 2⁵³.

## Cost against Rust

The [paired workloads](../../bench/parts/) use the same generated inputs,
simulation rules, order and checksum in each language. From the root, run
`cargo build --release --locked`, then
`python3 bench/parts.py --seeds 4096 --trials 6`. Add names such as
`lobby draws` to narrow the run. The [runner](../../bench/parts.py) needs
Linux with user hardware counters enabled, Python 3.11+, Rust, Clang and a
C compiler.

Median retired user instructions and process CPU microseconds per seed
on x86-64 Linux at `588f9a2`, Rust 1.100.0 and Clang 23.1.5. Each seed
runs the entire workload in its row.

| Work per seed | Rust instructions | Built | Live | Rust µs | Built µs | Live µs |
|---|---:|---:|---:|---:|---:|---:|
| 128 units, 600 ticks each | 1,249,680 | 814,987 | 1,506,388 | 60.68 | 56.29 | 170.26 |
| Draw 16 decks one ticket at a time | 35,500 | 84,512 | 118,809 | 2.14 | 4.92 | 8.71 |
| Deal the same 16 decks whole | 31,569 | 48,769 | 74,906 | 1.98 | 2.80 | 4.39 |
| One 32 × 24 route with obstacles | 46,273 | 48,524 | 109,787 | 5.88 | 5.75 | 10.92 |
| Index 256 points and query every point | 75,022 | 103,719 | 174,519 | 15.03 | 16.52 | 21.03 |
| Schedule and drain 512 hits over 71 ticks | 108,010 | 71,040 | 110,104 | 6.55 | 4.38 | 8.49 |
| Eight seats, 32 rounds, replacements and late votes | 8,469 | 15,266 | 55,957 | 0.43 | 0.69 | 3.02 |

Built timers and events used fewer instructions and less CPU than Rust here.
Path times were close. **Live Koob was slower in every row.** The largest
relative gap was the lobby. A full deal is simpler to call and cheaper than
repeated draws if every card will be used. The signed draw mixer reduced
live instructions for individual draws by about 27% while adding about 4%
built in a separate 1,024-seed comparison.

Both ahead-of-time builds target x86-64-v2. Rust uses `rustc -O` with panic
abort. Koob keeps checked integer arithmetic. Live uses `koob run`. Each
process warms up on seed zero, then blocks on a pipe. The parent attaches a
pinned instruction counter to the benchmark thread and measures a batch on
one thread. The interval includes input generation, retaining answers and
pipe synchronization. It excludes compilation, warm-up and printing results.
The order rotates across trials. All per-seed checksums, including warm-up,
matched Rust. A checksum can miss a difference. The tests also check exact
outputs, every wall layout and endpoint pair on a 3 × 2 board, and neighbor
sets against an all-pairs scan. CPU time varies with load and frequency.
