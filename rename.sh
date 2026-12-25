#!/bin/sh
# Renames the language: ./rename.sh NAME, in lower case. The command, the file extension
# and the cache's name all follow Cargo.toml.
set -eu
cd "$(dirname "$0")"
new=$1
case $new in '' | *[!a-z0-9]* | [0-9]*) echo "use lower-case letters and digits" >&2; exit 2 ;; esac
old=$(sed -n 's/^name = "\(.*\)"/\1/p' Cargo.toml | head -1)
title=$(printf %s "$new" | cut -c1 | tr a-z A-Z)$(printf %s "$new" | cut -c2-)
upper=$(printf %s "$new" | tr a-z A-Z)
old_title=$(printf %s "$old" | cut -c1 | tr a-z A-Z)$(printf %s "$old" | cut -c2-)
old_upper=$(printf %s "$old" | tr a-z A-Z)
# Every file in git, as text and in its name. The version in Cargo.lock belongs to the package.
git ls-files | grep -v '^rename.sh$' | while read -r f; do
  grep -qI . "$f" || continue
  sed -i "s/\b$old\b/$new/g; s/\b$old_title\b/$title/g; s/\b$old_upper\b/$upper/g" "$f"
done
git ls-files | grep "\b$old\b" | while read -r f; do
  to=$(printf %s "$f" | sed "s/\b$old\b/$new/g")
  mkdir -p "$(dirname "$to")"
  mv "$f" "$to"
done
