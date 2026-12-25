# Changes

## Since 0.1.0

- **Fixed: wrong results without an error.** The optimizer could take a variable for unchanged that a loop had changed (from `014eb92` until `1a0b718`), and a direct write to a list inside of a list could also change a copy made with `slice` or given back through `ref` (from `014eb92` until `796293a`). If you use Koob from git, run `cargo update -p koob`, or set `rev` to `796293a` or later if you name one.
- **New: `koob::cases!`** makes an enum in Rust whose cases need the names that the code has. With a `Case`, only the number counts, so two cases that change places go unnoticed.
- If a type has a field that Rust doesn't know, or the other way round, the error names it.
