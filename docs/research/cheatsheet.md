# Writing six programs with the short guide

Three rounds used the same six descriptions. Each round started with a fresh participant.
First came six independent files without a reference. Each had to contain reusable functions
and a test. After seeing the compiler diagnostics, the participant had one chance to repair
the files. Then the same participant wrote all six again from scratch with the
[short guide](../cheatsheet.md) as the only reference. There was no access to other
documentation, examples, the repository or the results of the first repairs.

Each file ran separately with `koob test FILE --no-cache`. A compile failure counts once per
file, even if it has several diagnostics. Wrong results count only programs that ran.
After repair includes unchanged passes. Every first attempt with the page passed, so none
needed a repair.

| Round and page revision | Reference | Compile failures out of 6 | Wrong results | Compile failures after repair | Wrong results after repair |
| --- | --- | ---: | ---: | ---: | ---: |
| 1 · be3cc40 | None | 6 | None ran | 6 | None ran |
| 1 · be3cc40 | Page | 0 | 0/6 | 0 | 0/6 |
| 2 · b462417 | None | 6 | None ran | 6 | None ran |
| 2 · b462417 | Page | 0 | 0/6 | 0 | 0/6 |
| 3 · b3df86d | None | 6 | None ran | 6 | None ran |
| 3 · b3df86d | Page | 0 | 0/6 | 0 | 0/6 |

The unaided attempts produced 18 diagnostics, then 19 after repair. The first round's
parser had both an integer type mismatch and an unknown assertion function after repair.
The order matters. Seeing the tasks twice and reading diagnostics could help the second
attempt. These are three paired observations. They cannot isolate the effect of the page
or predict results for another model or a human reader.

## The six checks

1. Alternate players after taking one to three stones, rejecting illegal moves. From five,
   player zero takes three. Another three leaves two stones and player one to move.
2. Buy the first matching card if affordable. With five coins and cards a and b costing
   three and four, buying a then trying b leaves two coins and b.
3. Generate six enemies from consecutive seeds starting at seven, each with one to six
   hit points. Deal two damage and discard the dead. Repeating the wave gives the same
   survivors with one to four hit points. The list `[1,2,5]` becomes `[3]`.
4. Keep the greatest sequence per sender. A sends 5 "hi", B sends 1 "yo", then A sends
   4 "old" and 5 "dup". Keep "hi" and "yo".
5. Sum positive decimal integers in comma-separated text. Trim fields and ignore invalid
   or overflowing entries. The input `" 4,2x,, -3, 7,9223372036854775808"` gives 11.
6. Render an HTML page with a reusable button. Type "Kai" into "Who" and click "Show".
   Only the click should change the greeting to "Hello Kai". Test without a browser.

A separate check per passing file also passed in all 18 cases. These tried a zero take
and taking the last stones, a missing ID and an exact-price purchase among duplicate IDs,
an empty wave and damage to `[2,3,6]`, a newer message, a different mix of decimal fields,
and changing the text between clicks.

## Changes after each round

1. Five files used `test "name" { ... }`. The page now shows a whole test call beside
   the first example.
2. All six files started actions at file scope. After repair all six used the same invalid
   test form as in round one. The page now spells out where statements go. The parser
   now gives a working test call for that form. Rechecking those eleven files confirmed
   the new message. The table preserves the original results.
3. All six started function declarations with `fn`. Replacing that exposed file-scope
   statements. The page now lists declaration keywords and shows a typed function
   and callback together. This last edit passed the guide suite but had no fourth writing round.

The page at `32ac8ae` measured about 2,400 tokens using the local byte-pair
vocabulary and merges with ASCII pretokenization. This was a length estimate only.
All three writing trials used the same hosted model. Local writing performance remains unmeasured.
