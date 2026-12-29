# Tuning a running match

See [the measured waits](results.md) for both games.

Run `python3 bench/tuning/run.py` from the checkout. Use a release `koob` on
PATH or set KOOB to its absolute path. Install Linux tools beforehand as
for [devspeed](../devspeed), including the Rust Wasm target. Set PLAYWRIGHT
and CHROMIUM if needed. No network service or GPU is needed. Raw JSON lines
go under CARGO_TARGET_DIR or the local target folder. Run `python3 bench/tuning/report.py` to
print the medians, minima and maxima again.

The small board adapts the splash game for continuous bot play. The five-road
game has ten towers, ten enemies, objectives and a bot that builds, upgrades
and repairs. Both run at 60 ticks a second with a combat turn every six ticks.
Each version runs from the start in both languages for a comparison of all
1,000 successive state hashes. The browser runs separately and stays open.

* Change damage, speed, price, range and wave size. Require spare gold or
  energy, reverse target preference, then heal before dealing damage. Add a
  charge field that boosts every fourth turn. Set damage to zero and require
  one failure. Measure its repair separately from the ten edits.
* After warming each server, time the save through canvas readback and the
  terminal test answer. The later time is the wait for both. One canvas
  patch encodes the actual settings and rule outputs on sample arguments.
  Another shows the tick. This measures the next visible indicator, including
  automation and frame scheduling. An attack using the new rule may come later.
* Run five paired passes, alternating which language goes first. Run another
  five numeric passes with a Rust data file. For each match age, advance the
  same game in the tab to the requested tick before another series of edits.
  Record browser replay or restore through drawing, apart from full save time.
* Koob play tests affected code and replays the input history. Rust tries
  incremental debug builds at levels 0 and 1 with replay and with versioned
  saves. Pick the lowest median time for both in four warm pilot series.
  The standalone rules crate builds directly with rustc for native tests
  and Wasm in parallel, using lld when available.

A bot needs no external input, so Rust can replay by tick count. Replay in
either language preserves time but can change past outcomes. Only the Rust
save path preserves the old world byte for byte. It checks a fixed layout
of 32-bit words with no pointers. Version two appends one zero word. Moving
fields, changing their meanings or adding variable storage needs a migration.
The data file changes live settings without recompiling or replaying.
