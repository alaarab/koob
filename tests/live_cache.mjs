// Two servers share objects, but each gets its own numbers and game.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, parse } from "node:path";

const compiler = process.argv[2], name = parse(compiler).name;
const root = mkdtempSync(join(tmpdir(), "live-")), cache = join(root, "cache");
const servers = [];

function write(folder, n, scale) {
  writeFileSync(join(folder, "main." + name), `function amount(): int { return ${n} }
function scale(): number { return ${scale} }
function start(): int { return amount() - 9007199254740992 }
function update(w: int, input: Input, dt: number): int { return w }
function draw(w: int) uses Canvas { clear(w + Math.trunc(scale() * 10.0)) }
`);
}

async function play(id, env = {}) {
  const folder = join(root, id);
  mkdirSync(folder);
  write(folder, "9007199254740993", "1.5");
  const server = spawn(compiler, ["play", folder], { env: { ...process.env, XDG_CACHE_HOME: cache, PIECE: "1", ...env } });
  servers.push(server);
  const [line] = await once(server.stdout, "data", { signal: AbortSignal.timeout(30000) });
  const url = /http:\S+/.exec(line)[0];
  let after = 0;
  return async (color, n, scale) => {
    if (n) write(folder, n, scale);
    const res = await fetch(url + "/next?after=" + after, { signal: AbortSignal.timeout(30000) });
    const news = await res.json();
    assert(news.ok, news.text);
    after = news.version;
    let seen;
    const env = new Proxy({ frame: (_, count, c) => seen = c }, { get: (t, k) => t[k] ?? (() => { throw Error(String(k)); }) });
    const { instance } = await WebAssembly.instantiate(Buffer.from(news.game.wasm, "base64"), { env });
    instance.exports.start();
    instance.exports.draw();
    assert.equal(seen, color);
    return news.game.wasm;
  };
}

try {
  const [a, b] = await Promise.all([play("a"), play("b")]);
  const first = await a(16);
  assert.equal(await b(16), first);
  const dir = join(cache, name, "objects");
  const files = () => readdirSync(dir).filter(f => f.endsWith(".o")).sort();
  const kept = files();
  assert(kept.length >= 2);
  const objects = kept.map(f => readFileSync(join(dir, f)));
  await a(27, "9007199254740994", "2.5");
  assert.equal(await a(16, "9007199254740993", "1.5"), first);
  assert.deepEqual(files(), kept);
  for (const f of kept) writeFileSync(join(dir, f), "broken");
  const c = await play("c");
  assert.equal(await c(16), first);
  assert.deepEqual(kept.map(f => readFileSync(join(dir, f))), objects);
  // This wrapper changes flags only for actual compilations. Both the
  // driver command and the preprocessed source look exactly the same.
  if (process.platform !== "win32") {
    const wrapper = join(root, "cc");
    writeFileSync(wrapper, `#!/bin/sh
echo called >> "$CALLS"
case "$*" in
  *".o") exec "$REAL" "$@" $OBJFLAGS ;;
  *) exec "$REAL" "$@" ;;
esac
`);
    chmodSync(wrapper, 0o755);
    const env = { CLANG: wrapper, CALLS: join(root, "calls"), REAL: process.env.CLANG || "clang", KEEP_NAMES: "1", OBJFLAGS: "" };
    const debug = wasm => Buffer.from(wasm, "base64").includes(".debug_info");
    const plain = await play("plain", env);
    assert(!debug(await plain(16)));
    env.OBJFLAGS = "-g";
    const again = await play("again", env);
    assert(debug(await again(16)));
    const calls = readFileSync(env.CALLS, "utf8");
    assert(debug(await again(27, "9007199254740994", "2.5")));
    assert.equal(readFileSync(env.CALLS, "utf8"), calls);
    const fresh = await play("fresh", { ...env, XDG_CACHE_HOME: join(root, "fresh-cache") });
    assert(debug(await fresh(16)));
    assert.deepEqual(files(), kept);
  }
  const whole = await play("whole", { PIECE: "16000" });
  const original = await whole(16);
  await whole(27, "9007199254740994", "2.5");
  assert.equal(await whole(16, "9007199254740993", "1.5"), original);
  // The next edit needs helpers that the first game could omit.
  writeFileSync(join(root, "whole", "main." + name), `function start(): int { return 2 }
function update(w: int, input: Input, dt: number): int { return w }
function draw(w: int) uses Canvas {
  let scores: Record<int, int> = {}
  scores[w] = Math.trunc(Math.pow(w, w) + Math.sin(w))
  const xs = [w, 1].sort()
  clear(String(xs).includes("2") ? scores[w] + xs[0] : 0)
}
`);
  await whole(5);
  console.log("shared objects, number changes and a damaged cache");
} finally {
  await Promise.all(servers.map(s => {
    const done = once(s, "close", { signal: AbortSignal.timeout(5000) });
    s.kill();
    return done;
  }));
  rmSync(root, { recursive: true });
}
