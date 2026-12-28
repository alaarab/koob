# Six programs in Koob and Rust

Each directory has one set of rules, two implementations, tests, and an
input file with the expected output. The [writing study](../../docs/research/write-in-koob.md)
compares the cost of developing and running them.

| Program | Try it |
|---|---|
| [Tower fight](fight/) | Choose a lane to upgrade before each wave. |
| [Tower bot](bot/) | Get a plan for any schedule and replay it in the fight. |
| [Card shop](shop/) | Seat two players, buy cards, score the round and vote to play again. |
| [Daily course](ball/) | Use the day number to set the course. Try `0 R9 U3`. |
| [Room server](chat/) | Send a message, disconnect and catch up over a local pipe. |
| [Unit table](units/) | Check tab-separated unit stats and find broken upgrades. |

Run from the repository root. Only the chat driver reads one command at a
time. End the input to see results in the other programs.

```sh
cargo build --release
target/release/koob run bench/write/shop < bench/write/shop/input.txt
echo '0 R9 U3' | target/release/koob run bench/write/ball
target/release/koob run bench/write/chat
```

Run both test suites and compare live Koob, built Koob and optimized Rust
to the fixtures. The room also has to answer with its input pipe open.
Supply directory names to check a subset.

```sh
python3 bench/write/run.py
python3 bench/write/run.py shop chat
python3 bench/write/bot/verify.py
```

On Linux with a C compiler and access to hardware instruction counters,
`python3 bench/write/run.py --runs 5 --test-cost 3` also measures execution
and the cost of rerunning tests. Use a single CPU for comparison. The
counts include child processes and exclude kernel work.
