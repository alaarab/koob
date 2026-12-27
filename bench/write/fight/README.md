# Two towers

Run `koob run bench/write/fight < bench/write/fight/input.txt` from the repository root.
Each nonblank line is a separate game. Enter a schedule of one to eight letters and an
optional upgrade plan up to that length, separated by whitespace. Use only uppercase
`L` and `R` in both. Try `LRRLRLLR LR`, then add a letter at a time to your plan.

Both towers begin at power 1 and defend a common gate with 8 health. Before each
wave, permanently add 1 power to the tower chosen in the plan. Wave numbers start
at 1. Both lanes start empty. Each tick, starting at tick 0, do the following in order.

1. Send infantry on ticks 0, 2, 4 and 6. On the side named in the schedule,
   also send scouts on ticks 1 and 5. All start 5 steps from the gate. Infantry
   have wave number + 1 health. Scouts have wave number health.
2. Each tower deals its power in damage to the nearest enemy in its lane, breaking
   ties by earliest arrival. Killed enemies disappear. Excess damage is lost.
3. Move surviving infantry one step and scouts two. Each that reaches or passes
   the gate costs it 1 health and disappears.

Finish both lanes before checking the gate. Stop after the first wave that takes
it to zero, clamping there. Print the number of waves played, remaining gate
health and one of `lost`, `won` (survived all waves) or `next L` / `next R` (the
next reinforced lane). Print `invalid` for a malformed line, even for an illegal
move after defeat. [The planner](../bot/) uses the same combat rules.

## Development log

Both versions passed the fixture and four tests on the first attempt. No compiler
errors or incorrect runs. A separate calculation used arrival times and distances
to check breaches, before running either version. Times are elapsed seconds from
starting each implementation, including the build queue. The first result is
timed at the next logged command after the output comparison. Green includes
the executable comparison for Koob and the release tests for Rust.

| Order | First correct | Green | Queue within elapsed | Lines including tests |
|---|---:|---:|---:|---:|
| Koob | 52.4 | 52.7 | 15 | 101 |
| Rust | 78.0 | 78.1 | 50 | 139 |

Koob went first and included writing the shared fixtures. Ranking the friction
within each language puts these issues first.

### Koob

1. Koob needs a manual loop to find the nearest enemy's **index**. Sorting loses
   the original position. Rust's `iter_mut().min_by_key` selects the enemy directly.
2. Koob needs separate movement and `filter` passes. Rust's `retain_mut` can
   update positions and remove dead or escaped enemies in one pass.

### Rust

1. Rust needs byte conversions for validated L/R inputs and a cast between the
   wave index and health arithmetic. Koob can use one integer type for both.
2. Rust's `split_ascii_whitespace` leaves vertical tabs intact. Splitting on
   those first matches Koob's `words()` (space and bytes 9 through 13).
