# Writing the same programs in Koob and Rust

## Picking a target

A tower hits the closest enemy. For equal distances it hits the first to arrive.
Sorting a copy gives the enemy but loses its position. The position matters
because the hit changes health in the original list. The hand-written search was

```js
let best = -1
for (let i = 0; i < enemies.length; i++) {
  if (best < 0 || enemies[i].steps < enemies[best].steps) best = i
}
```

With the library change the search is `const best = enemies.minIndexBy(e => e.steps)`.
Check `best >= 0` before the hit. The library compares keys with `<` once it has
the first key, so the first tie wins. It evaluates one key per item in list
order and keeps integer keys as integers, even above 2⁵³. Rust can go straight
from `enemies.iter_mut().min_by_key(|e| e.steps)` to changing that enemy.
