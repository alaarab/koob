# Tools

## Starting

`koob new` makes a puzzle in `game`, runs its tests and plays the first two moves in your terminal.
Each digit flips a light and its neighbours. At the prompt, press one more digit and Enter to light
all seven. With input or output redirected it finishes automatically. Try your own moves with
`koob run game 14`.
To play with taps and see changes on save, run `koob play game` and open the address it prints.
Use `koob new FOLDER --game` to choose another new or empty folder.

```
target/release/koob test examples/squeeze
target/release/koob watch examples/squeeze
target/release/koob play examples/squeeze             # then open the address it prints
target/release/koob web examples/squeeze -o page      # open page/index.html
target/release/koob run examples/count .
target/release/koob new my-app                       # start a command-line program
target/release/koob build examples/count -o count
cargo run --release --example engine
```

Clang may work 60 seconds on one piece of a program. If it needs more, the build says so and tries again with a simpler optimization, which can make the program slower. `CLANG_SECONDS=600` gives it more time. Windows has no limit.

On x86-64, an executable from `koob build` needs a processor with x86-64-v2, which Intel has had since about 2009 and AMD since 2011.
An older one stops it with "illegal instruction".

## Examples

- `examples/grill` is koobideh over coals. It plays itself until you touch it.
- `examples/squeeze` is a game for touch and mouse. Its tests include a player that plays it.
- `examples/rocks` is a game for two thumbs, or a keyboard and a mouse, with pictures.
- `examples/swarm` has 20,000 bugs on screen that push each other away.
- `examples/todo` is a web page with a list of things to do.
- `examples/count` counts the lines of code in a folder.
- `examples/json` reads a JSON file and shows a part of it, neatly laid out.
- `examples/four`, `examples/warehouse` and `examples/twentyone` are games to play in a browser or with arguments.
- `calendar`, `csv`, `diff`, `index`, `life`, `queue`, `routes`, `runoff`, `schedule`, `split`, `stack` and `wrap`, also in `examples`, are small programs for
  the command line, each with tests.
- `examples/engine` is a program in Rust that runs Koob rules, takes snapshots, goes back in
  time, and takes over new rules while it runs.

## Where the time goes

On Linux and macOS, `koob run --profile PATH [ARGUMENTS]` and `koob test --profile PATH`
print a profile to standard error. The test profile covers the `test` blocks, including
those that passed last time. It leaves out games played by bots. The first
line gives elapsed time and the number of CPU samples. Each percentage is a share of
all samples, across cores. After 100 samples, the first suggestion points to the busiest
known line in your code, counting its direct runtime calls too. Try the change and profile
the same input again. The rows below count those calls separately.
The busiest lines appear beside their function, even if it
was copied into its caller. Work whose line isn't known shows only its function, and
library work shows the calling line only if there is just one. `unknown` is time in
neither, for example while cores wait for each other.
Some systems take only about 100 samples for each second of CPU time, so let it run for
a few seconds.
Waiting for input uses little CPU, and a short run can finish before the first sample.

## In an editor

Start `koob editor` over standard input and output. Open a folder as one program, including
its subfolders. Koob checks your changes while you type, using unsaved edits in place of files on disk.

- Hover over a name for its type or signature. Jump to the definition, list uses, or rename
  across files. Renaming an import alias keeps the exported name. Renaming an export keeps
  existing aliases. Open a folder that includes all callers. For a shared name, the editor
  checks each program that reads a changed file before and after the proposed edits. For a local
  variable, it checks just that program. The same goes for a parameter, unless its function is
  exported and a tag such as `<Card title="Koob" />` in some file could name it. Then it checks each program too.
  A local can have the same name as an unrelated field.
  If a name would refer to a different definition, a caller would break or a link or unreadable
  file prevents a safe check, the editor stops and tells you where. Review callers outside the
  workspace separately.
- Type a dot to see list operations, map members or the fields of a record. For example,
  `names.` on a list of strings offers `join`, and `counts.` on a map offers `keys` and `values`.
  Suggestions work inside `${...}` and while writing a loop condition such as `for (let i = 0; i < names.`
- Use Quick Fix on a marked mistake. Where the compiler can identify the edit, it can fix
  a typo, add an import or a missing effect, change `const` to `let`, or add `ref`.
- Turn on inlay hints to see **passed** or **failed** next to a test. A failure also marks
  the line that failed. Tests that use real effects never run automatically here.

See [editor timings](../bench/editor.md) for the first jump, full check and subsequent edits
in programs of 1,000 to 200,000 lines.

`editors/vscode` is the extension for VS Code. `npm install`, `npm run package` and
`code --install-extension koob.vsix` install it. The setting `koob.path` says where the compiler
is. Any other editor that knows the Language Server Protocol can run `koob editor` for files that
end in `.koob`.

## Checks

`python3 tests/run.py` runs everything in half a minute: the tests, random programs compared
with Python, copies that have to stay copies in checked memory, random edits with and without the cache, saves at random moments under `watch`,
12,000 steps of the game compared between the compiler, an executable and WebAssembly, and, with
PLAYWRIGHT set, a real browser that plays while the code changes.

GitHub runs all of it for each change on Linux, and without the real browser on a Mac with an Apple processor. On Windows checked memory
and `rename.sh` are left out too. On a Mac with an Intel processor only a part runs: the tests that are written in the
language, code that is loaded live and built in, the tests for Rust, and one executable. The random programs don't run there.

`./rename.sh NAME` renames the language.
