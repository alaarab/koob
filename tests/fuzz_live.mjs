// Give two live games the same changes. One must replace bodies in
// WebAssembly, the other must compile the whole program with clang.
// node tests/fuzz_live.mjs COMPILER SEED
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { existsSync, symlinkSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, dirname, join, parse, resolve } from "node:path";
import { replaceFile } from "./replace_file.mjs";
import { createInterface } from "node:readline";

const [compiler, seed] = process.argv.slice(2);
let state = Number(seed);
function pick(n) {
  state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
  return Math.floor(state * n / 4294967296);
}

// The recursive calls return two values into their caller's frame.
// Test fixed lists and lists that can outgrow the frame.
function program(bits, round, fault, term = "0", shape = "") {
  const at = 6 + pick(17), size = 4 + pick(5);
  const shift = [0, 1, 63, 64, 65, -1, 127, 128][round % 8];
  const bad = fault === "item";
  const fixed = bad && round % 3 === 0;
  const index = bad && !fixed ? "xs.length" : "n % xs.length";
  const numerator = fault === "overflow" ? "(-9223372036854775807 - 1)" : "n";
  // Keep ordinary divisors distinct from the alternative 2, even
  // when the seed picks the smallest value.
  const divisor = fault === "overflow" ? -1 : fault === "division" ? 0 : 3 + pick(8);
  return `const FLOAT_BITS = ${bits}
type Pair = { a: int, b: int }
type Game = { t: int, total: int, value: number }
function start(): Game { return { t: 0, total: 0, value: 1.0 } }
function mix(n: int, depth: int): Pair {
  if (depth == 0) return { a: n, b: n ^ ${round + 1} }
  const p = mix(n + ${1 + pick(8)}, depth - 1)
  return { a: p.b << ${shift}, b: (p.a ^ p.b) >> (depth + ${shift}) }
}
function loop(n: int): int {
  const ys = [n, ${round}, n + 1]
  let xs = [n, ${1 + pick(40)}, n ^ ${round + 1}]
  for (let i = 0; i < n * ${8 + pick(12)}; i++) xs.push(i)
  const a = xs[n == ${at} ? ${index} : 1] + ys[n == ${at} ? ${fixed ? -1 : 1} : n % 3]
  let total = 0
  for (let i = 0; i < ${size + 1}; i++) {
    if (i == ${pick(3)}) continue
    if (i == ${size}) break
    if (i == 3 && n % 2 == 0) return total + a
    total += xs[i % xs.length]
  }
  return total - a
}
function divide(n: int, d: int): int { return Math.trunc(${numerator} / d) }
function value(n: int, dt: number): number {
  if (n % 2 == 0) return ${round % 2 ? "-" : ""}0.0 * n
  return (n + ${16777216 + pick(20)}) * dt + ${round}.25
}
function update(ref g: Game, input: Input, dt: number) {
  g.t++
  const p = mix(g.t, ${2 + pick(6)})
  const q = loop(g.t)
  g.total = p.a ^ p.b ^ q ^ divide(g.t, g.t == ${at} ? ${divisor} : 2)
  g.value = value(g.t, dt)
}
function draw(g: Game) uses Canvas {
  clear((g.total ^ ${term}) & 65535)
  rect(g.t, 1, 4, 7, int(1.0 / g.value) & 65535)
  ${shape}
}
`;
}

const host = new Function("wasm", "LOCS", "FILES",
  readFileSync(new URL("../src/host.js", import.meta.url), "utf8") + "\nreturn env");
function trace(game, fault) {
  let w, frame;
  const env = host({ get memory() { return w.memory; } }, game.locs, game.files);
  env.frame = (p, n, color) => frame = [color, Buffer.from(new Uint8Array(w.memory.buffer, p, 48 * n))];
  w = new WebAssembly.Instance(new WebAssembly.Module(Buffer.from(game.wasm, "base64")), { env }).exports;
  w.start();
  const steps = [], input = Array(16).fill(0);
  for (let i = 1; i <= 32; i++) {
    try {
      w.update(...input, 1 / 60);
    } catch (e) {
      assert(fault && !(e instanceof WebAssembly.RuntimeError), e);
      assert.match(e.message, fault === "item" ? /:\d+: there is no item/ : /:\d+: integer overflow/);
      return { steps, error: e.message };
    }
    w.draw();
    steps.push([w.state_hash(), frame]);
  }
  assert(!fault, "missing failure " + fault);
  return { steps };
}

const root = mkdtempSync(join(tmpdir(), "live-")), servers = [];
async function server(direct, initial) {
  const folder = join(root, direct ? "direct" : "ordinary");
  mkdirSync(folder);
  const file = join(folder, "game." + parse(compiler).name);
  writeFileSync(file, initial);
  const env = { ...process.env, KOOB_TEST_PRIORITY: "1", NO_OPEN: "1", KOOB_LIVE_ROUTE: "1", CLANG: direct ? undefined : process.env.CLANG || "clang", KEEP_NAMES: undefined };
  const child = spawn(resolve(compiler), ["play", "."], { cwd: folder, env });
  servers.push(child);
  const routes = [];
  let ready = false, optimized = false;
  createInterface({ input: child.stderr }).on("line", line => {
    if (line === "base: ready") ready = true;
    if (line === "base: optimized") optimized = true;
    if (line.startsWith("route: ")) routes.push(line.slice(7));
  });
  const [line] = await once(child.stdout, "data", { signal: AbortSignal.timeout(30000) });
  const url = /http:\S+/.exec(line)[0];
  child.stdout.resume();
  let after = 0;
  return async (code, first, fault) => {
    if (after && first) ready = false;
    optimized = false;
    if (after) {
      writeFileSync(file + ".tmp", code);
      replaceFile(file + ".tmp", file);
    }
    const signal = AbortSignal.timeout(30000);
    const next = async () => (await fetch(url + "/next?after=" + after, { signal })).json();
    const news = await next() ?? await next();
    assert(news?.ok && news.built && news.version > after, news?.text);
    after = news.version;
    for (let i = 0; !routes.length && i < 200; i++) await new Promise(resolve => setTimeout(resolve, 10));
    const route = routes.shift();
    assert(route, "timed out waiting for compiler route");
    if (direct && !first) {
      assert.equal(route, "direct");
      assert(optimized, "the replacement missed the optimized base");
    } else {
      assert.match(route, /^clang /);
      if (direct) {
        for (let i = 0; !ready && i < 1800; i++) await new Promise(resolve => setTimeout(resolve, 50));
        assert(ready, "timed out waiting for the optimized base");
      }
    }
    return trace(news.game, fault);
  };
}

let round = 0;
try {
  // Both games should use the selected compiler. The direct route
  // looks for clang on PATH and checks its real folder for wasm-ld.
  if (process.env.CLANG) {
    const windows = process.platform === "win32";
    const name = windows && !process.env.CLANG.toLowerCase().endsWith(".exe") ? process.env.CLANG + ".exe" : process.env.CLANG;
    const driver = dirname(name) !== "." || name.includes("/") ? resolve(name)
      : process.env.PATH.split(delimiter).map(dir => join(dir, name)).find(existsSync);
    assert(driver, "cannot find " + name);
    if (!windows) symlinkSync(driver, join(root, "clang"));
    process.env.CLANG = resolve(driver);
    process.env.PATH = (windows ? dirname(driver) : root) + delimiter + process.env.PATH;
  }
  let both;
  for (const bits of [32, 64]) {
    for (let i = 0; i <= 16; i++) {
      const fault = [null, "item", null, "division", null, "overflow", null, null][i % 8];
      const code = program(bits, round++, fault);
      if (!both) both = await Promise.all([server(true, code), server(false, code)]);
      const [direct, ordinary] = await Promise.all(both.map(save => save(code, !i, fault)));
      assert.deepEqual(direct, ordinary);
    }
    // Bring in a new runtime family, then replace calls in that base.
    const factor = 2 + pick(200);
    for (const [i, fn] of ["sin", "cos", "sin"].entries()) {
      const term = `Math.floor(Math.${fn}(g.t) * ${factor})`;
      const shape = i === 1 ? "line(g.t, 1, 4, 7, 2, 42)" : "";
      const code = program(bits, round++, null, term, shape);
      const [direct, ordinary] = await Promise.all(both.map(save => save(code, !i, null)));
      assert.deepEqual(direct, ordinary);
    }
  }
  // Reuse the original texts in a different order. Exercise both
  // signs of zero and NaN in the same min and max calls as clang.
  for (const [i, literal] of ["10", "20", "10"].entries()) {
    const other = literal === "10" ? "20" : "10";
    const test = `String(g.t) == "${literal}" ? 3 : String(g.t) == "${other}" ? 5 : 7`;
    const value = i === 1 ? "0.0 / 0.0" : i === 2 ? "-0.0" : "0.0";
    const term = `((${test}) ^ int(1.0 / Math.min(g.value, ${value})) ^ int(1.0 / Math.max(${value}, g.value)))`;
    const code = program(64, round++, null, term);
    const [direct, ordinary] = await Promise.all(both.map(save => save(code, !i, null)));
    assert.deepEqual(direct, ordinary);
  }
  console.log(`seed ${seed}, 38 direct replacements agree with clang, base: optimized`);
} catch (e) {
  console.error(`seed ${seed}, save ${round}`);
  throw e;
} finally {
  await Promise.all(servers.map(async child => {
    if (child.exitCode !== null || child.signalCode) return;
    const done = once(child, "close", { signal: AbortSignal.timeout(5000) });
    child.kill();
    await done;
  }));
  rmSync(root, { recursive: true, force: true, maxRetries: 20 });
}
