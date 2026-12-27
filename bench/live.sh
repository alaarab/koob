#!/usr/bin/env bash
# Run from the root after cargo build --release.
set -eu
out=${CARGO_TARGET_DIR:-target}/release
deps=()
# Cargo can store dependencies together or in per-package directories.
for dir in "$out"/deps "$out"/build/*/*/out; do
    if [[ -d $dir ]]; then deps+=(-L "dependency=$dir"); fi
done
cpu=()
if [[ $(uname -m) == x86_64 ]]; then cpu=(-Ctarget-cpu=x86-64-v2); fi
extra=()
# The optional paired lobby example imports ../../examples/parts/lobby.
if [[ -f ${PARTS_ROOT:-.}/bench/parts/lobby.rs ]]; then
    export PARTS_ROOT=$(cd "${PARTS_ROOT:-.}" && pwd)
    extra+=(--cfg lobby)
fi
rustc "${extra[@]}" --edition=2021 -O -Cpanic=abort "${cpu[@]}" "${deps[@]}" --extern "koob=$out/libkoob.rlib" bench/live.rs -o "$out/live"
exec "$out/live" "$@"
