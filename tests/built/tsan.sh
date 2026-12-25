#!/bin/sh
# Runs threads.rs under the thread sanitizer: tests/built/tsan.sh [SEED] [JOBS]
# As a C compiler, which it also is, it only checks what becomes a part of the program, since what
# runs while that is built can't be linked with the sanitizer.
set -e
target=$(rustc -vV | sed -n 's/^host: //p')
if [ -n "$CHECKED" ]; then
  case "$*" in *"/$target/release/"*) exec clang -fsanitize=thread -g "$@" ;; esac
  exec clang "$@"
fi
cd "$(dirname "$0")"
# Rust's own locks have to be checked, too, where they aren't those of the system.
[ "$(uname)" = Linux ] && std=-Zbuild-std=std,panic_unwind,panic_abort
export CHECKED=1 CC="$PWD/tsan.sh" RUSTC_BOOTSTRAP=1 RUSTFLAGS="-Zsanitizer=thread -Cunsafe-allow-abi-mismatch=sanitizer -g"
cargo build --release $std --target "$target" --target-dir target/tsan --bin threads
TSAN_OPTIONS="halt_on_error=1 $TSAN_OPTIONS" "target/tsan/$target/release/threads" "$@"
