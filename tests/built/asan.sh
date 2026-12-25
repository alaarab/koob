#!/bin/sh
# Runs copies.rs where no memory can be used after it was given back: tests/built/asan.sh [SEED] [ROUNDS]
# As a C compiler, which it also is, it only checks what becomes a part of the program, as in tsan.sh.
set -e
target=$(rustc -vV | sed -n 's/^host: //p')
if [ -n "$CHECKED" ]; then
  case "$*" in *"/$target/release/"*) exec clang -fsanitize=address -mllvm -asan-guard-against-version-mismatch=0 -DCHECK_MEMORY -g "$@" ;; esac
  exec clang "$@"
fi
cd "$(dirname "$0")"
export CHECKED=1 CC="$PWD/asan.sh" RUSTC_BOOTSTRAP=1 RUSTFLAGS="-Zsanitizer=address -g"
cargo build --release --features live --target "$target" --target-dir target/asan --bin copies
"target/asan/$target/release/copies" "$@"
