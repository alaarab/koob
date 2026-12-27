# Should late commands change Koob?

Keep command lifetimes in ordinary types. Try **typed replay output in the test runner**
next. The two examples need no new syntax to find a fault. The awkward part is making
a runnable recording from the events that found it.

## What the game knows

Suppose a beacon keeps its number when a new round starts. A request carrying only
that number can light it after a restart.

```js
function light(c: Client): int { return c.seen.target }

function receive(ref b: Beacon, target: int) {
  if (target == b.address.target) b.lit = true
}
```

In [beacon.koob](beacon.koob), the client keeps the address it observed. The queue
holds that value even when the client takes a fresh observation.

```js
function light(c: Client): Command<boolean> { return send(c.seen, true) }

function receive(ref b: Beacon, cmd: Command<boolean>) {
  if (cmd.seen == b.address) b.lit = cmd.action
}
```

The receiver compares two integers. Sending both costs one extra integer over sending
just the target. Use IDs that distinguish replacements for as long as messages can
arrive. A command to disconnect from a room can outlive a round. A rule that stamps
every command with a round would reject that legitimate request.

## What the test runner could know

Today the [library](orders.koob) needs file and console access even for passing tests.
It prints enum values as source, assumes a predicate named `valid` and writes a file
relative to the working directory.

```js
test("light only in the round that asked", { Files: real, Console: real }, () => {
  orders("beacon", [Event.Queue, Event.Restart, Event.Deliver], 3, start(), step, valid)
})
```

A possible test API, **not implemented**, would take the same events and a named
predicate. The runner would resolve the game's `start` and `step` as `drive` does.

```js
test("light only in the round that asked", () => {
  expectOrders([Event.Queue, Event.Restart, Event.Deliver], 3, valid)
})
```

Check event and predicate types before running. Try the same 15 nonempty orders,
shortest first, each event at most once. Only `Queue` can ask the client to create
the command. A fixture that constructs the command could mask a client that missed
the restart. Report the count and limit. On failure, write the shortest order beside
the game in `replays/` only after verifying that `drive` reproduces the same failure.
The runner could cache a deterministic pass and keep the search out of shipped code.

Before adding that API, try another game with a different lifetime. Check that the
library and runner find the same failures, that fresh commands still work and that
the saved cases run after a fix. Measure edit-to-answer time separately from the
cost of carrying and checking IDs in live and built games.
