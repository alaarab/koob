import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

async function game(path) {
  const html = readFileSync(path, "utf8");
  const code = Buffer.from(html.match(/load\("([^"]+)"\)/)[1], "base64");
  const env = new Proxy({ fail: (...args) => { throw Error(args.join(", ")); } }, { get: (o, k) => o[k] ?? (() => {}) });
  const { instance: { exports: wasm } } = await WebAssembly.instantiate(code, { env });
  wasm.start();
  const host = html.slice(html.indexOf("// What compiled code calls"), html.indexOf("// The top byte"));
  const state = new Function("wasm", host + "\nreturn koobState;")(wasm);
  return { wasm, state };
}

const a = await game(process.argv[2]), b = await game(process.argv[3]);
const start = a.state.save(), first = a.wasm.state_hash();
a.wasm.update();
const next = a.state.save();
assert.notEqual(a.wasm.state_hash(), first);
assert.deepEqual(a.state.restore(start), []);
assert.equal(a.wasm.state_hash(), first);
assert.deepEqual(a.state.save(), start);
const original = b.state.save();
assert.throws(() => b.state.restore(next), /World\.log\.keys\[2\]\.Mood\.Gone/);
assert.deepEqual(b.state.save(), original);
const messages = b.state.restore(next, { allowLoss: true });
assert.equal(messages.length, 2);
for (const name of ["World.old", "Mood.Gone"]) assert(messages.some(m => m.includes(name)));
const before = b.wasm.state_hash();
for (let i = 0; i < next.length; i++) {
  const broken = next.slice();
  broken[i] ^= 1;
  assert.throws(() => b.state.restore(broken));
  assert.equal(b.wasm.state_hash(), before);
}
b.wasm.update();
console.log(Buffer.from(start).toString("hex"));

// Deliberately correct checksums. A failed restore leaves all the old state
// live, even after reading lists, text and a recursive case.
function signed(prefix) {
  let h = 0xcbf29ce484222325n;
  for (const b of prefix) h = BigInt.asUintN(64, (h ^ BigInt(b)) * 0x100000001b3n);
  const file = new Uint8Array(prefix.length + 8);
  file.set(prefix);
  new DataView(file.buffer).setBigUint64(prefix.length, h, true);
  return file;
}
for (let n = 7; n < start.length - 8; n++) {
  assert.throws(() => a.state.restore(signed(start.slice(0, n))));
  assert.equal(a.wasm.state_hash(), first);
}
const old = start.slice(0, -8);
assert.equal(old[5], 2);
old[5] = 1;
assert.throws(() => a.state.restore(signed(old)), /another format/);
assert.throws(() => a.state.restore(signed(old), { allowLoss: true }), /version 1, expected 2.*No values were restored/);
assert.deepEqual(a.state.save(), start);
const corrupt = start.slice(0, -8);
corrupt[corrupt.length - 1] = 2;
assert.throws(() => a.state.restore(signed(corrupt)));
assert.deepEqual(a.state.save(), start);
