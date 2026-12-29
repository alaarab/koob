// Render the same button after each click. The component cache lives across calls to view.
import { readFileSync } from "node:fs";

const page = readFileSync(process.argv[2], "utf8");
const code = Buffer.from(page.match(/atob\("([^"]+)"\)/)[1], "base64");
const host = readFileSync(new URL("../src/host.js", import.meta.url), "utf8");
const env = new Function("wasm", host + "\nreturn env")({ get memory() { return wasm.memory; } });
let text;
env.page = (_, count, p, n) => { text = Buffer.from(wasm.memory.buffer, p, n).toString(); };
const { instance: { exports: wasm } } = await WebAssembly.instantiate(code, { env });
wasm.open();
for (let i = 0; i < 5; i++) {
  if (i) {
    // The button's first part is its click handler.
    new Int32Array(wasm.memory.buffer, wasm.room(4), 1)[0] = 0;
    wasm.event(1, 0, 0, 0, 0, 0);
  }
  wasm.whole();
  console.log(text);
}
