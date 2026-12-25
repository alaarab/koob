#!/usr/bin/env bash
# Run from any directory after cargo build --release.
set -euo pipefail
cd "$(dirname "$0")/.."
koob=target/release/koob
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

check() {
  local name=$1 input=$2 expected=$3
  shift 3
  local dir=field-test/$name
  echo "Checking $name"
  "$koob" test "$dir" --no-cache
  "$koob" build "$dir" -o "$tmp/$name"
  printf '%s' "$input" > "$tmp/input"
  "$koob" run "$dir" "$@" < "$tmp/input" > "$tmp/run"
  "$tmp/$name" "$@" < "$tmp/input" > "$tmp/native"
  diff -u "$tmp/run" "$tmp/native"
  grep -Fq -- "$expected" "$tmp/run" || {
    echo "Expected $expected in output" >&2
    cat "$tmp/run" >&2
    exit 1
  }
}

printf 'a\nb\n' > "$tmp/old"
printf 'a\nc\n' > "$tmp/new"
check calendar '1 tea' '1: tea' 2024 1
check csv '"a,b",c' $'a,b\tc'
check diff '' '+1 -1' "$tmp/old" "$tmp/new"
check four '' 'X wins' 1212121
check index $'cat cat\nCat' $'cat\t3\t1-2'
check life $'...\n###\n...' 'period 2'
check queue $'A 0 5 0\nB 1 2 0' 'B left at 1' 1
check routes $'a b 3\nb c 2' 'a -> b -> c' a c
check runoff $'a\na\nb\nb\nc b' 'winner b'
check schedule $'a 3\nb 2 a' 'finish 5' 2
check split 'a 10 a b' 'b pays a 5 cents'
check stack $'3 4 +\ndup *' '49'
check twentyone '' 'dealer 8426' 12 s
check warehouse '' 'Delivered!' rrrlllddrrr
check wrap '- red blue' '  blue' 6

# Exercise the same timed inputs as the canvas games, without a window.
"$koob" drive field-test/four - <<'GAME'
0 touch 280 300
0.1 lift
0.7 expect world.past.length == 2
0.8 touch 70 690
0.9 lift
1 expect world.past.length == 0
GAME

"$koob" drive field-test/warehouse - <<'GAME'
0 touch 210 294
0.1 lift
0.2 expect world.board.pushes == 1
0.3 touch 160 660
0.4 lift
0.5 expect world.board.pushes == 0
0.6 touch 490 660
0.7 lift
0.8 expect world.room == 1
GAME

"$koob" drive field-test/twentyone - <<'GAME'
0.1 touch 100 660
0.2 lift
0.3 touch 410 662
0.4 lift
0.5 expect world.hands.length == 2
0.6 touch 170 663
0.7 lift
0.8 expect world.stage == "result"
0.9 touch 170 663
1.0 lift
1.1 expect world.stage == "bet"
GAME

if [[ ${1:-} == --web ]]; then
  for game in four warehouse twentyone; do
    "$koob" web "field-test/$game" -o "target/games/$game"
  done
fi
