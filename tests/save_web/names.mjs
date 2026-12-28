import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import assert from "node:assert/strict";

async function check(pages) {
  async function game(html) {
    const code = Uint8Array.from(atob(html.match(/load\("([^"]+)"\)/)[1]), c => c.charCodeAt(0));
    const env = new Proxy({ fail: (...args) => { throw Error(args.join(", ")); } }, { get: (o, k) => o[k] ?? (() => {}) });
    const { instance: { exports: wasm } } = await WebAssembly.instantiate(code, { env });
    wasm.start();
    const host = html.slice(html.indexOf("// What compiled code calls"), html.indexOf("// The top byte"));
    const state = new Function("wasm", host + "\nreturn koobState;")(wasm);
    return { wasm, ...state };
  }
  const [plain, added, deep, moved] = await Promise.all(pages.map(game));
  plain.wasm.update();
  const tick = plain.save();
  const rows = [];
  for (const version of [plain, added, plain]) {
    version.restore(rows.at(-1) ?? tick);
    rows.push(version.save());
  }
  if (rows.some(row => row.toString() !== tick.toString())) throw Error("a private namesake changed the saved item");
  function refuse(game, input, message, options) {
    const before = game.save();
    let why = "";
    try { game.restore(input, options); } catch (e) { why = e.message; }
    if (!why.includes(message) || game.save().toString() !== before.toString()) throw Error("expected refusal: " + message + ", got " + why);
  }
  refuse(deep, tick, "World.tree.Expr.Wrap[0].lives");
  const expected = deep.save();
  const warnings = deep.restore(tick, { allowLoss: true });
  if (warnings.length !== 1 || !warnings[0].includes("old int, new <removed>") ||
      deep.save().toString() !== expected.toString()) throw Error("lost a newly boxed value");
  refuse(plain, expected, "World.tree.Expr.Wrap[0].next");
  plain.restore(expected, { allowLoss: true });
  const reset = await game(pages[0]);
  reset.wasm.update();
  // The only change is lives = 0 in the restored payload.
  const flat = plain.save(), again = reset.save();
  if (flat.at(-9) !== 0 || again.at(-9) !== 6 || flat.slice(0, -9).toString() !== again.slice(0, -9).toString())
    throw Error("lost an unboxed value");
  const from = "./main.koob::Item", to = "./items.koob::Entry";
  refuse(moved, tick, "World.item");
  refuse(moved, tick, "match", { moves: [[from, to], [from, to]] });
  refuse(moved, tick, "match", { moves: [[from, "./main.koob::Part"]] });
  const moves = [[from, to], ["./main.koob::Box<" + from + ">", "./main.koob::Box<" + to + ">"]];
  const want = moved.save();
  moved.wasm.update();
  if (moved.restore(tick, { moves }).length || moved.save().toString() !== want.toString()) throw Error("lost a moved type");
  return [...tick];
}

const pages = process.argv.slice(2).map(p => readFileSync(p, "utf8"));
const result = await check(pages);
if (process.env.PLAYWRIGHT) {
  const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT);
  const browser = await chromium.launch({ executablePath: process.env.BROWSER, args: ["--disable-gpu"] });
  try {
    const page = await browser.newPage();
    assert.deepEqual(await page.evaluate(check, pages), result);
  } finally {
    await browser.close();
  }
}
