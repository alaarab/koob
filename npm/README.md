# Koob

A small typed language for games, web pages and tools, written like TypeScript. Tests rerun within
milliseconds of a save, and the same program runs at once, as an optimized executable, or as a web page.

```
npm install -g koob
koob new
```

This makes a puzzle in `game`, runs its tests and plays the first two moves in the terminal.
Type the last digit and press Enter to light all seven. Try your own moves with `koob run game 14`
or use `koob play game` for the browser.

To start a command-line program instead, give `new` a folder name.

```
koob new my-app
koob test my-app
echo Ann | koob run my-app
```

```js
function greet(name: string): string { return `Hello, ${name}!` }

function main() uses Console {
  for (const line of readInput().lines()) console.log(greet(line))
}

test("greet", () => {
  expect(greet("Ann")).toBe("Hello, Ann!")
})
```

`koob guide` prints the whole language and its library on one page, for you or for an AI agent. This package has
the command for Linux (with glibc 2.35 or newer), macOS and Windows, on x64, and on arm64 for Linux and macOS.
`koob build`, `koob web` and `koob play` also need clang, and the last two need lld.

The language is young, and new versions can change it. It comes from @REPOSITORY@.
