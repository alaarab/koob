// Record the same seeded WebAssembly start twice, then play the actual script
// in the native driver. Only the buttons need a stand-in for the browser.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, parse } from "node:path";

const compiler = process.argv[2];
const root = mkdtempSync(join(tmpdir(), "random-start-"));
try {
  const code = join(root, "main." + parse(compiler).name);
  writeFileSync(code, `type World = { die: int, fraction: number, big: int }
function start(): World uses Random {
  return { die: randomInt(6), fraction: Math.random(), big: randomInt(9007199254740997) }
}
function update(w: World, input: Input, seconds: number): World { return w }
function draw(w: World) uses Canvas {}
`);
  execFileSync(compiler, ["web", root, "-o", root]);
  const html = readFileSync(join(root, "index.html"), "utf8");
  const module = Buffer.from(html.match(/load\("([^"]+)"\)/)[1], "base64");
  const live = readFileSync(new URL("../src/live.js", import.meta.url), "utf8");
  const bind = new Function("env", "document", "addEventListener", `
    let wasm, margin, step, frame, begin;
    ${live}
    return (exports, n) => { wasm = exports; seed = n; restart(); return script(); };
  `);
  const env = new Proxy({}, { get: (target, key) => target[key] ?? (() => { throw Error(String(key)); }) });
  const record = bind(env, { body: { insertAdjacentHTML() {} }, getElementById: () => ({}) }, () => {});
  const { instance: { exports: game } } = await WebAssembly.instantiate(module, { env });
  const file = join(root, "turn.play"), hashes = new Set();
  for (const n of [0, 1, 0x5bd1e995, 0xffffffff]) {
    const script = record(game, n), hash = game.state_hash();
    assert(script.startsWith(`# recording\nchance ${n}\n`), script);
    assert(script.endsWith("# end recording\n"), script);
    assert.equal(record(game, n), script);
    assert.equal(game.state_hash(), hash);
    hashes.add(hash);
    writeFileSync(file, script + `expect hash(world) == ${hash}\n`);
    execFileSync(compiler, ["drive", root, file]);
  }
  assert.equal(hashes.size, 4);
  console.log("four seeded starts agree in WebAssembly and drive");
} finally {
  rmSync(root, { recursive: true });
}
