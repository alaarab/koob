// Checks that numbers turn into the same text in an executable and in a browser, where
// JavaScript does it.
//
// usage: node numbers.mjs COMPILER EXTENSION
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const page = readFileSync(new URL("../src/host.js", import.meta.url), "utf8").replaceAll("\r\n", "\n");
const shorten = new Function(page.match(/function shorten[^]*?\n}\n/)[0] + "return shorten")();
for (const x of [NaN, Infinity, -Infinity]) {
  if (String(shorten(x)) !== String(x)) throw new Error(`32 bits: expected ${x}`);
}
const view = new DataView(new ArrayBuffer(8));
const bits = n => { for (let i = 0; i < n; i++) view.setUint8(i, Math.random() * 256); };
const doubles = [], singles = [];
// Reading 7.038531e-26 as a double puts it on the middle. It belongs just below.
singles.push(7.038531308148791e-26, -7.038531308148791e-26, 7.038530691851209e-26);
// Powers of two are where the shortest digits are hardest to find.
for (let e = -1070; e < 1024; e++) doubles.push(2 ** e, -(2 ** e), 2 ** e * (1 + 2 ** -52), 2 ** e * (1 - 2 ** -53));
for (let e = -148; e < 128; e++) singles.push(2 ** e, -(2 ** e));
for (let i = 0; i < 40000; i++) {
  bits(8);
  doubles.push(view.getFloat64(0), Math.random(), Math.round(Math.random() * 1e6) / 1000, Math.round(Math.random() * 1e17));
  singles.push(view.getFloat32(0), Math.fround(Math.random()), Math.round(Math.random() * 2 ** 24) * 2 ** (i % 9));
}
const d = mkdtempSync(join(tmpdir(), "numbers-"));
for (const [size, all, show] of [[64, doubles, String], [32, singles, x => String(shorten(x))]]) {
  const xs = all.filter(x => Number.isFinite(x) && x !== 0);
  const file = join(d, "numbers.txt");
  writeFileSync(file, xs.join("\n"));
  writeFileSync(join(d, "main." + process.argv[3]), `const FLOAT_BITS = ${size}
function main() uses Files, Console { for (const l of readFile(${JSON.stringify(file)}).lines()) console.log(parseFloat(l)) }`);
  const got = execFileSync(process.argv[2], ["run", d], { maxBuffer: 1e9 }).toString().trim().split(/\r?\n/);
  xs.forEach((x, i) => {
    const want = show(x);
    if (want !== got[i]) throw new Error(`${size} bits: ${want} in the browser, ${got[i]} here`);
  });
}
rmSync(d, { recursive: true });
console.log(`${doubles.length + singles.length} numbers have the same text`);
