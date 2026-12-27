# Running 10,000 matches from one set of rules

Does a steady three points per turn beat a streak bonus? [The rules](../../bench/gpu/rules.koob)
give the other player 0, 0, 4 or 7 points with equal probability, plus one from the
third consecutive scoring turn onwards. A match lasts 64 turns. Its signed result
is the streak player's lead. Every match has a separate xorshift32 state, seeded
from 1 through 10,000. This is a reproducible workload, not a statistical test of the generator.

Run `cargo run --release --manifest-path bench/gpu/Cargo.toml` from the repository root.
This checks each signed 64-bit margin against an independent Rust implementation,
first serially and then with the Rayon pool. Each parallel chunk has its own
script so the script heap lock cannot serialize calls across chunks.
The Rust loop uses a four-element array. Koob uses a list literal once per match.

Pass `-- --count` for retired user instructions on Linux. One warmed serial batch
on a Ryzen 9 9950X used 16.20 million in Rust, 25.21 million built (+56%) and
29.89 million live (+84%). This includes the call into Koob for each match,
its checks and its list management. Rust can inline the entire loop. These counts
do not isolate the costs. All 10,000 margins agreed in both configurations (1
and 32 workers). Pass `-- --time` for the median of 51 warm batches. Script setup,
pool startup and comparison are outside the timer. Each result is checked.
