# Time from a save to the next decision

In these runs Rust showed a change and answered the tests sooner.
Koob gave the test verdict first. The quickest way to tune a number
was to change the data file while the Rust game was running.

| Game and change | See it (s) | Tests answer (s) | Have both (s) | Shortest to longest for both (s) |
| --- | ---: | ---: | ---: | ---: |
| Small board, Koob | .098 | .005 | .098 | .081–.102 |
| Small board, Rust | .079 | .072 | .080 | .050–.104 |
| Small board, Rust numbers file | .016 | .002 | .016 | .006–.021 |
| Five roads, Koob | .167 | .017 | .167 | .148–.203 |
| Five roads, Rust | .095 | .100 | .100 | .082–.161 |
| Five roads, Rust numbers file | .016 | .004 | .016 | .006–.020 |

Medians over 50 saves per language and game, or 25 for the five numbers
in a file. For just those numbers edited in code, the wait for both was
.092 and .080 seconds on the small board and .168 and .102 on five roads
(Koob then Rust). Each tenth save failed a test. Repairs are extra saves.

All 36,000 paired tick hashes matched. For each game this covers the start,
the ten code edits and the repair, plus the start and five data changes,
with 1,000 ticks per version. Every edit changed at least one tick. These
are comparisons from fresh starts using native code. The live pages check
rule pixels and clock continuity. They do not compare every live field.

## How much work

The inherited hardware counter includes the driver, browser and both builds.
Median millions of user instructions per save were 371 for Koob, 436 for
Rust and 13 for the data file on the small board. On five roads they were
1,008, 683 and 15. Less total work can still take longer. Koob runs tests
before it builds the page. The two Rust builds overlap.

On the small board, Rust pilot medians for replay and restore were .078 and
.080 seconds at level 0 and .105 and .117 at level 1. On five roads they
were .138 and .142 at level 0 and .214 and .212 at level 1. Level 0 with
replay went into both comparisons. The small gap between reload methods
doesn't establish which is faster in general.

## When the match is older

Median milliseconds in the browser to replay or restore and draw, for ten
edits in one additional pass at each age. The clock kept going even when
a new field was added. Replaying applies the new rules to the whole match,
so gold, kills and positions can change at the same tick.

| Game and method | 1 minute | 5 minutes | 10 minutes |
| --- | ---: | ---: | ---: |
| Small board, Koob replay | 3.85 | 14.40 | 26.75 |
| Small board, Rust replay | .80 | 2.30 | 2.65 |
| Small board, Rust restore | .15 | .20 | .10 |
| Five roads, Koob replay | 17.95 | 46.75 | 79.40 |
| Five roads, Rust replay | 7.40 | 17.25 | 30.00 |
| Five roads, Rust restore | .60 | .25 | .30 |

At ten minutes the full wait on five roads was .233 seconds with Koob,
.135 with Rust replay and .109 with Rust restore. Restore copies every
old word and verifies the new charge starts at zero. The layout check
uses size, so an incompatible change of the same size would go undetected.

## What it took

The small rules take 74 Koob and 115 Rust lines. Five roads takes 783
and 983 across five files each, plus 205 and 251 lines for 30 tests.
The shared Koob page, trace and six tests take 38 lines. Rust has 63 lines
for the crate entry, Wasm bridge and trace, 45 for drawing the indicators
and six tests, 113 for the watcher, builds, tests and HTTP server, 68 for
the browser page including replay and restore, and 25 for loading settings.
Counts include blank lines. The benchmark driver is common to both.
The Rust watcher checks the edited rules file and numbers file every
millisecond. Editing another module directly requires restarting this watcher.

See [the measurements](measurements.txt) for each edit including the failure
and repair, with median/minimum/maximum in each column. Ages are in minutes.
A zero age means a warm match starting near one second. The final column
includes drawing, even for a data change. The machine had 32 logical CPUs,
Linux x86-64, Rust 1.100.0 and Koob from c835265. One-minute load ranged
from 39.6 to 44.0 on the small board and 43.1 to 48.3 on five roads.
These are observations under shared load, with no claim about other
hardware, human inputs, physical display latency or very long matches.
