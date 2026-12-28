// Plays a game's WebAssembly with the same made-up input as browser.txt, and prints the
// state's hash, which has to be the same as in the native program.
//
// usage: node browser.mjs INDEX.HTML STEPS
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

const page = readFileSync(process.argv[2], "utf8");
// Once WebGL succeeds, a 2D context needs a fresh canvas. Test both the
// renderer extension and browsers that hide detailed renderer information.
const select = page.slice(page.indexOf("function hardwareContext()"), page.indexOf("const gl ="));
const choose = new Function("canvas", select + "\nreturn [hardwareContext(), canvas]");
for (const [renderer, software] of [["ANGLE (SwiftShader Device)", true], ["llvmpipe", true],
                                    ["Hardware", false], ["WebGL 2.0", false], [null, false]]) {
  const fresh = {};
  let replaced = false;
  const context = {
    RENDERER: 1,
    getExtension: name => name === "WEBGL_debug_renderer_info" && renderer !== "WebGL 2.0" ? { UNMASKED_RENDERER_WEBGL: 2 } : null,
    getParameter: key => { assert.equal(key, renderer === "WebGL 2.0" ? 1 : 2); return renderer; },
  };
  const original = {
    getContext: (type, options) => {
      assert.equal(type, "webgl2");
      assert.equal(options.failIfMajorPerformanceCaveat, true);
      return renderer && context;
    },
    cloneNode: () => fresh,
    replaceWith: node => { assert.equal(node, fresh); replaced = true; },
  };
  const [gl, canvas] = choose(original);
  assert.equal(gl, renderer && !software ? context : null);
  assert.equal(canvas, software ? fresh : original);
  assert.equal(replaced, software);
}
const code = Buffer.from(page.match(/load\("([^"]+)"\)/)[1], "base64");
const nothing = () => {};
const env = new Proxy({ fail: (...a) => { throw new Error("failed: " + a); } }, { get: (o, k) => o[k] ?? nothing });
const host = readFileSync(new URL("../src/host.js", import.meta.url), "utf8");
const numbers = new Function("wasm", host + "\nreturn env")({ get memory() { return game.memory; } });
env.parse_float = numbers.parse_float;
env.float_text = numbers.float_text;
if (process.argv[3] === "print") env.print = numbers.print;
const { instance } = await WebAssembly.instantiate(code, { env });
const game = instance.exports;
game.start();
if (process.argv[3] === "print") {
  game.draw();
} else {
  for (let i = 0; i < Number(process.argv[3]); i++) {
    game.update((i * 37) % 480, (i * 53) % 720, +(i % 9 < 7), +(i % 9 === 0), 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1 / 60);
    if (i % 600 === 0) {
      game.draw();
      console.log(String(game.state_hash()));
    }
  }
  console.log(String(game.state_hash()));
}
