# From Rust

Use `Script::load` and `Script::load_with` only for trusted code. Rules can read and write files, wait for
input or sleep with the permissions of the host program. The step limit cannot interrupt those operations.
`Script::load_restricted` rejects rules that declare effects, including in imports and on reload.
It still compiles native code, follows imports and shares the host's memory. Run untrusted rules in a
separate process with its own file permissions and resource limits.

`Script` in `src/script.rs` loads a file or folder, calls its functions, and reads and changes
their values by path. A `Vec` becomes a list. `reload` compiles again after a save, and `adopt` carries the running
state over to the new code. After a mistake each `reload` compiles again, so ask a few times each second, not for every picture.
In a path, `keys` and `values` are the lists of a map, which can only be read, so Rust can't reach entries with these two names. `limit` stops a script that never returns, after the same number of
steps on every machine. `save` turns a value into bytes for a file or another computer, and `Script::restore` reads them, also
after the code has changed. Each `Script` has memory of its own, so a server can run one for each match, all
at once on several threads.

Calls and loop rounds count against `limit`. Some long operations count too, including formatting,
text search, text concatenation, list comparison and sorting. Comparing equal lists or texts costs the
same after a save and restore. Parsing an integer, moving map entries and copying a shared list on
a write can still take time without using steps. A call that runs out of steps reports `took too long`.
The next call starts with the full budget.

Passing, returning or storing a text costs no extra steps. An append makes a text. Appending to that one again
in the same call, while nothing else holds it, costs one step for every 256 bytes added, also deep in a state, as in
`s.docs[0].sections[0].body += line`. Every other append counts both parts and rounds down to whole blocks of 256 bytes.
So the first append in each call pays for the whole text once. That includes a text that `slice`, `join` or
another function just made, and one that another variable, list or older state holds too. Putting a piece in front, returning `s + x`
from a function, writing `xs[0] = xs[0] + x` and returning `{ ...b, out: b.out + x }` from a
function all copy the growing text. In a long loop, use `s += x` or gather the pieces and join once.

A shared tree can have many more paths than nodes. Adoption copies each shared list once.
Formatting writes each occurrence and counts eight steps per 64 bytes of output.
Hashing visits every path, and each item of a list counts as a step of `limit`, as does each
eight bytes of a text in one. In Rust,
`value.try_hash(limit)` returns `None` if the budget runs out. `value.hash()` has no limit.

`declare function raycast(from: Vec3, length: number): number { return -1 }` is a function that the
program around the code can put its own in place of, with `Engine::give` and `Script::load_with`. Calling it
`uses Engine`. Tests use what is written there. `Value::read` and `Value::write` copy whole lists, or one field
of all their items. With `""` as the path, that is the value itself, such as a list that a function returned.
`Script::quick` compares types once. A [scalar increment](research/inside-rust.md) took less than 0.1 microseconds per call. A slice in `quick::<(&[Item], i64), i64>("pick")` becomes a list the rule can keep
or change. Each call copies those items.

For a read-only decision per unit, [borrow Rust rows and replay a wave](research/borrowed-rows.md).
`RowRule::<Unit>::load_for::<12>` and `built_rows!("pick", Unit)` read the same structs in place.
One batch takes the units, a window of neighbour indices for each decision and a slice for the answers.
The companion derive supplies the type declaration and field offsets. Edit the rule with the headless
[example](../bench/inside/examples/targets.rs) running to see the first decision that changes.

A state with lists inside of lists goes in and out as a `Value`, without a copy, and a `Vec` takes a list that comes back:
`quick::<(Value, &[Event]), (Vec<Hit>, Value)>("step")` for `function step(ref world: World, events: Event[]): Hit[]`. What the function
returns comes first, and then its `ref` parameters. To keep an older state, pass a clone. A call that fails takes the state it got with it.
These go by the order of fields. With a struct from `koob::fields!` in Rust the names have to be the same too, so fields that
change places are an error and not a wrong number. An enum in Rust comes from `koob::cases!`, and has to have the cases of the one
in the code. Only a `koob::UncheckedCase` takes the number of a case, and notices nothing if two of them change places.
A rule that is called often should get a small `limit` of its own: a call
that never ends takes about 0.2 seconds with the usual one, and microseconds with 10,000.

To find out whether the compiler or a rule is wrong, set `SKIP_OPTIMIZER=1` for the build of the program, or when it runs if it loads
its rules live. The code then does the same without the optimizer, only slower. Play a recorded match both ways and
compare the `hash` of the state after each tick. Raise `limit` for that, since such code takes more steps.

## In browsers and on phones

There a program can't load code, so its build script makes the code a part of it:

```toml
[build-dependencies]
koob = { git = "https://github.com/alaarab/koob", default-features = false, features = ["build"] }
[dependencies]
koob = { git = "https://github.com/alaarab/koob", default-features = false }
```

```rust
// build.rs
koob::build::folder("rules", "rules").unwrap_or_else(|e| koob::build::stop(&e));
// the program
let rules = Script::built(koob::built!("rules"), Engine::default())?;
```

The rest of `Script` is the same, except that `reload` finds nothing new. A mistake in the code still comes back as
an error with the file and line, and `limit` stops at the same step. Every `declare function` needs one from
the program. With the feature `compiler`, which is on unless you turn it off, a program on a computer can load code
too, so a game can load its rules while you write it and build them in when it ships.

`tests/built` runs the same code live and built in and compares all results, down to the last bit. GitHub runs it for
each change on:

| System | What runs it |
| --- | --- |
| Linux | x86-64 and ARM |
| macOS | Apple and Intel processors |
| Windows | x86-64 |
| Browsers | Chromium, Firefox and WebKit |
| Android | the emulator, x86-64. For ARM phones it is only built. |
| iOS | the simulator, x86-64. For real iPhones it is only built. |
