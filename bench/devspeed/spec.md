# Frost shot

Add one shot to the moving targets game. Keep the supplied controls, board size,
palette, text input and output. Work in the game file. The host already draws
the board and prints it for tests. Use whole numbers throughout.

## Starting game

Each click takes one turn. Columns run from 0 to 9 from the left, rows from
0 to 5 from the top. A click in the bottom strip waits. There is no clock.
Targets start at (1,1), (8,2), (4,4) and (9,5). Each moves one cell right
per turn, wrapping from 9 to 0. No two share a row. The strip below row 5
has ten cells. Keep the last cell as the supplied colour sample.

## Each turn

1. Clear the previous splash. A field click with zero cooldown fires at that
   cell, even if empty. Set cooldown to 2. Otherwise treat the click as a
   wait and reduce cooldown by one, stopping at zero. A shot on turn 1
   permits the next shot on turn 4.
2. Resolve a shot **before** movement. It covers the centre and the four
   cells sharing an edge, clipped to the field. No diagonal or wrapping.
   Remove a target at the centre and add two points. Each neighbouring
   target takes one damage and becomes slow for three turns including
   this one. Targets start with two health. At zero remove it and add
   two points instead of slowing it. Score only kills. Never respawn.
   On the turn immediately after firing, even on a wait, the shot sends
   out one last ring. It covers exactly the cells two horizontal or
   vertical steps away in total (including one of each). Clip as before.
   Each target there takes the same hit as a neighbour. A target can
   move into the ring on the shot turn and be hit on the next turn.
3. Move survivors. A slow target stays put with 3 or 1 turns remaining
   and moves normally with 2. Then subtract one from its slow counter.
   A fresh hit sets the counter to 3 before this step.
4. Show the result. Keep accepting turns even with no targets left.

## Picture and text

Use the existing symbols and colours. On the field show empty dots, then
the current splash (+ for neighbours and * for centre, + alone for
the last ring), then surviving targets at their **new** positions.
Use S if still slow after decrement,
W if wounded but no longer slow, T if healthy. In the strip put one gold
`#` per point from the left, dots up to column 7, then the cooldown digit
(0, 1 or 2) at column 8 and the unchanged sample @ at column 9.

The terminal takes one pair of integers per line, x then y. The only wait
input is -1 -1. Print the initial board and a board after every pair, each
seven lines of ten symbols, no labels or blank lines.

For example, firing at (1,1) on the first turn gives

~~~
.+........
+*+.......
.+.......T
..........
.....T....
T.........
##......2@
~~~

Starting instead at (0,1) leaves S at (1,1) covering the right arm.
Click (2,1) twice during cooldown. The target moves to (2,1) on the
first click and stays there on the second, now W. Firing at (2,0)
then removes it and scores two.

A shot at (4,1) misses (1,1). The target moves to (2,1), where the
ring hits it on the following turn. It stays there as S.
