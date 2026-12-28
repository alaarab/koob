# Room server

One command per input line. The local driver stands in for a transport and
prints replies and deliveries in order. Names are single words. Ignore blank
lines and separate words by ASCII whitespace. Use synthetic names only.
This example assumes trusted input from a transport that supplies the names.

- `join NAME` connects a new member at the current sequence, without history.
  A returning member gets only messages missed since their last delivery,
  oldest first. Keep the three latest messages in the room. Report how many
  were missed beyond that limit before replaying the available ones.
- `drop NAME` disconnects a member, preserving their last delivered sequence.
- `say NAME WORDS...` assigns the next message number starting at one and
  delivers it to every connected member, including the sender, in name order.
  Join the words of a message with one space.
- Reject malformed commands, duplicate joins, and actions by disconnected
  or unknown members without changing state.

The sample tests repeated reconnects, gaps, UTF-8, a late arrival, and
rejections that must leave message numbers intact.

## Development log

Rust came first here. The transcript and protocol were written before either
implementation. Elapsed seconds start at each language's first draft and
include queue waits. Other work continued during the waits.

| Language | First matching transcript | Two tests and transcript green | Queue waits, seconds |
|---|---:|---:|---|
| Rust | 73.3 | 73.5 | 50 |
| Koob | 52.0 | 52.5 | 30 |

No compiler errors. Both batch versions passed all 25 commands and two tests on
the first attempt. The vertical-tab case from the card shop informed the Rust
split predicate. Rust's slice patterns made argument counts clear. Matching
a slice of borrowed words required dereferencing `name` for `get_mut(*name)`.
Koob needed explicit length guards before indexing. Updating every connected
member took a loop over `Object.keys` and two keyed accesses per recipient.
Rust's mutable map iterator gave both the name and a writable member.

The batch driver had one serious limitation. A client sending `join A` and
waiting for a reply without closing the pipe could wait forever. Rust's
`stdin().lines()` passed the transcript and tests at 124.1 s including
another 35 s queued. With the pipe held open, the Rust executable returned
`joined A` while the original Koob executable using `readInput().lines()`
produced nothing within the two-second check. Closing the pipe produced
the expected reply. That exposed the missing line-input operation.

The current Koob driver uses `console.readLine()`. It keeps a line break,
so a blank input line differs from end of input. Both Koob modes and Rust
answered join, say, drop and rejoin one command at a time with stdin open.
Try `koob run bench/write/chat` and send `join A`, then `say A hello`.
