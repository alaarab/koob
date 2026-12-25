#!/bin/bash
# Renames the language: ./rename.sh NAME, in lower case. The command, the file extension
# and the cache's name all follow Cargo.toml.
[ -n "${BASH_VERSION:-}" ] || exec bash "$0" "$@"
set -eu
cd "$(dirname "$0")"
new=$1
case $new in '' | *[!a-z0-9]* | [0-9]*) echo "use lower-case letters and digits" >&2; exit 2 ;; esac
old=$(sed -n 's/^name = "\(.*\)"/\1/p' Cargo.toml | head -1)
title=$(printf %s "$new" | cut -c1 | tr a-z A-Z)$(printf %s "$new" | cut -c2-)
upper=$(printf %s "$new" | tr a-z A-Z)
old_title=$(printf %s "$old" | cut -c1 | tr a-z A-Z)$(printf %s "$old" | cut -c2-)
old_upper=$(printf %s "$old" | tr a-z A-Z)
# BSD sed and GNU sed spell word boundaries and in-place edits differently.
if [[ $(printf x | sed 's/\bx\b/y/') == y ]]; then
  left='\b' right='\b'
  edit=(-i)
else
  left='[[:<:]]' right='[[:>:]]'
  edit=(-i '')
fi
rename="s/$left$old$right/$new/g"

# Check the entire plan before changing even the contents of a file.
files=() sources=() targets=()
while IFS= read -r -d '' f; do
  [[ $f != rename.sh ]] || continue
  files+=("$f")
  [[ $f == *"$old"* ]] || continue
  to=$(printf '%s/' "$f" | sed "$rename")
  to=${to%/}
  [[ $to != "$f" ]] || continue
  if [[ -e $to || -L $to ]]; then
    echo "$to already exists" >&2
    exit 1
  fi
  parent=$to
  while [[ $parent == */* ]]; do
    parent=${parent%/*}
    [[ ! -d $parent ]] || break
    if [[ -e $parent || -L $parent ]]; then
      echo "$parent is not a directory" >&2
      exit 1
    fi
  done
  for other in "${targets[@]-}"; do
    if [[ $other == "$to" || $other == "$to/"* || $to == "$other/"* ]]; then
      echo "conflicting destinations $other and $to" >&2
      exit 1
    fi
  done
  sources+=("$f")
  targets+=("$to")
done < <(git ls-files -z)

for f in "${files[@]}"; do
  grep -qI . "./$f" || continue
  sed "${edit[@]}" "$rename; s/$left$old_title$right/$title/g; s/$left$old_upper$right/$upper/g" "./$f"
done
for i in "${!sources[@]}"; do
  to=${targets[i]}
  mkdir -p "$(dirname "./$to")"
  mv -n "./${sources[i]}" "./$to"
done
