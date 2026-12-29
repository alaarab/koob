// Two servers share a cache folder, but each gets its own numbers and game.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { setTimeout as delay } from "node:timers/promises";
import { once } from "node:events";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, renameSync, symlinkSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, parse } from "node:path";

const compiler = process.argv[2], name = parse(compiler).name;
const root = mkdtempSync(join(tmpdir(), "live-")), cache = join(root, "cache");
const servers = [];

// objects::keep appends a BLAKE3 checksum of the name and object.
function splitKept(bytes) {
  return { object: bytes.subarray(0, -32), checksum: bytes.subarray(-32) };
}

function compareKept(file, before, after, rebuilt) {
  // Recompiling changes the COFF timestamp and thus the checksum.
  // A cache hit must preserve both.
  const coff = rebuilt && process.platform === "win32" && Math.min(before.length, after.length) >= 40;
  const a = coff ? splitKept(before).object : before;
  const b = coff ? splitKept(after).object : after;
  const first = [];
  let differences = 0;
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    if (coff && i >= 4 && i < 8) continue;
    if (a[i] === b[i]) continue;
    differences++;
    if (first.length < 10) first.push(`${i}: ${a[i] ?? "missing"} -> ${b[i] ?? "missing"}`);
  }
  if (differences) assert.fail(`${file} (${before.length} and ${after.length} bytes), ${differences} differing bytes at ${first.join(", ")}`);
}

function write(folder, n, scale, extra = "") {
  const tmp = folder + ".tmp";
  writeFileSync(tmp, `function amount(): int { return ${n} }
function scale(): number { return ${scale} }
function start(): int { return amount() - 9007199254740992 }
function update(w: int, input: Input, dt: number): int { return w }
function draw(w: int) uses Canvas { clear(w + Math.trunc(scale() * 10.0)${extra}) }
`);
  renameSync(tmp, join(folder, "main." + name));
}

async function play(id, env = {}) {
  const folder = join(root, id);
  mkdirSync(folder);
  write(folder, "9007199254740993", "1.5");
  const server = spawn(compiler, ["play", folder], { env: { ...process.env, XDG_CACHE_HOME: cache, ...env } });
  servers.push(server);
  const [line] = await once(server.stdout, "data", { signal: AbortSignal.timeout(30000) });
  const url = /http:\S+/.exec(line)[0];
  server.stdout.resume();
  let after = 0;
  return async (color, n, scale, extra) => {
    if (n) write(folder, n, scale, extra);
    const res = await fetch(url + "/next?after=" + after, { signal: AbortSignal.timeout(30000) });
    const news = await res.json();
    if (color === null) {
      assert(!news.ok && news.text.includes("there are no ." + name + " files"), news.text);
      return;
    }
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
  const which = tool => process.env.PATH.split(":").map(dir => join(dir, tool)).find(existsSync);
  let driver, linker, prefix;
  if (process.platform !== "win32" && !process.env.CLANG) {
    driver = which("clang");
    const real = realpathSync(driver);
    const answer = execFileSync(driver, ["--target=wasm32", "-print-prog-name=wasm-ld"], { encoding: "utf8", timeout: 10000 }).trim();
    linker = [answer, join(dirname(driver), "wasm-ld"), join(dirname(real), "wasm-ld"), which("wasm-ld")].find(p => p && existsSync(p));
    assert(linker, "cannot find clang's wasm-ld");
    // A wrapper outside clang's directory loses the nearby linker when clang reports only its name.
    if (answer === "wasm-ld") prefix = dirname(linker);
  }
  if (process.argv.includes("--without-linker")) {
    // Only clang knows where the linker is. Keep native builds working too.
    const tools = join(root, "tools");
    mkdirSync(tools);
    for (const tool of ["as", "ld", "sleep"]) symlinkSync(which(tool), join(tools, tool));
    process.env.DRIVER = driver;
    process.env.LINKERS = dirname(linker);
    driver = join(tools, "clang");
    writeFileSync(driver, '#!/bin/sh\nexec "$DRIVER" -B"$LINKERS/" "$@"\n', { mode: 0o755 });
    process.env.PATH = tools;
  }
  const [a, b] = await Promise.all([play("a", { PIECE: "1" }), play("b")]);
  const first = await a(16);
  assert.equal(await b(16), first);
  const dir = join(cache, name, "objects");
  assert(!existsSync(dir));
  // Damage real objects. Play must leave them alone, and the next build
  // that uses the disk cache must restore them.
  const source = join(root, "main." + name);
  writeFileSync(source, "function main() uses Console { for (let i = 0; i < 10; i++) console.log(i * i) }");
  const app = join(root, process.platform === "win32" ? "app.exe" : "app");
  const build = () => {
    execFileSync(compiler, ["build", source, "-o", app], {
      env: { ...process.env, CLANG: undefined, XDG_CACHE_HOME: cache, PIECE: "1" }, timeout: 30000,
    });
    const output = execFileSync(app, { encoding: "utf8", timeout: 30000 });
    assert.equal(output.replaceAll("\r\n", "\n"), "0\n1\n4\n9\n16\n25\n36\n49\n64\n81\n");
  };
  build();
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
  for (const f of kept) assert.equal(readFileSync(join(dir, f), "utf8"), "broken");
  build();
  const rebuilt = kept.map(f => readFileSync(join(dir, f)));
  assert.deepEqual(files(), kept);
  kept.forEach((f, i) => compareKept(f, objects[i], rebuilt[i], true));
  // A fresh COFF timestamp would reveal a rejected checksum.
  if (process.platform === "win32") await delay(1150);
  build();
  assert.deepEqual(files(), kept);
  kept.forEach((f, i) => compareKept(f, rebuilt[i], readFileSync(join(dir, f)), false));
  // This wrapper changes flags only for actual compilations. Both the
  // driver command and the preprocessed source look exactly the same.
  if (process.platform !== "win32") {
    const wrapper = join(root, "clang");
    writeFileSync(wrapper, `#!/bin/sh
export PATH="$ORIGINAL"
echo called >> "$CALLS"
if test -n "$PREFIX_DIR"; then set -- -B"$PREFIX_DIR/" "$@"; fi
case "$*" in
  *".o"|*".wasm") exec "$REAL" "$@" $OBJFLAGS ;;
  *) exec "$REAL" "$@" ;;
esac
`);
    chmodSync(wrapper, 0o755);
    const env = { ORIGINAL: process.env.PATH, CLANG: wrapper, CALLS: join(root, "calls"), REAL: process.env.CLANG || driver, PREFIX_DIR: prefix, KEEP_NAMES: "1", OBJFLAGS: "" };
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
    const path = { ...env, PIECE: "1", CLANG: undefined, PATH: root + ":" + process.env.PATH };
    const before = await play("before", { ...path, OBJFLAGS: "" });
    assert(!debug(await before(16)));
    const after = await play("after", path);
    assert(debug(await after(16)));
    assert.deepEqual(files(), kept);
  }
  if (process.platform !== "win32" && !process.env.CLANG) {
    // Observe actual compilations, including ones that run after publication.
    // A file in place of the cache directory prevents disk hits even as root.
    const calls = join(root, "commands");
    const bin = join(root, "bin");
    mkdirSync(bin);
    writeFileSync(calls, "");
    for (const tool of ["clang", "wasm-ld"]) {
      const path = join(bin, tool);
      writeFileSync(path, `#!/bin/sh
export PATH="$ORIGINAL"
case "${tool} $*" in
  "clang --target=wasm32 -print-prog-name=wasm-ld") echo "$TEST_LINKER"; exit 0 ;;
  "wasm-ld "*) echo link >> "$LOG"; exec "$REAL_LINKER" "$@" ;;
  *" -c - "*)
    if test -n "$SLOW"; then
      echo $$ >> "$SLOW"
      exec sleep 30
    fi
    echo piece >> "$LOG"
    clang "$@" || exit 1
    echo ready >> "$LOG"
    exit 0 ;;
  *) echo whole >> "$LOG" ;;
esac
exec clang "$@"
`);
      chmodSync(path, 0o755);
    }
    const waitFor = async (condition, message) => {
      for (let i = 0; i < 300; i++) {
        if (condition()) return;
        await delay(50);
      }
      assert.fail("timed out waiting for " + message);
    };
    const log = () => readFileSync(calls, "utf8");
    const options = {
      XDG_CACHE_HOME: calls, ORIGINAL: process.env.PATH,
      PATH: bin + ":" + process.env.PATH, LOG: calls,
      TEST_LINKER: join(bin, "wasm-ld"), REAL_LINKER: linker,
    };
    const adaptive = await play("adaptive", options);
    await adaptive(16);
    assert(log().startsWith("whole\n"));
    // The two number functions inline, leaving start, update, draw and the runtime.
    const pieces = 4;
    await waitFor(() => log().match(/ready\n/g)?.length === pieces, "all live objects");
    const ready = log();
    assert.equal(ready.match(/piece\n/g).length, pieces);
    await adaptive(27, "9007199254740994", "2.5");
    assert.equal(log(), ready);
    await adaptive(30, "9007199254740994", "2.5", " + 3");
    const linked = log();
    assert(linked.slice(ready.length).includes("piece"));
    assert(linked.endsWith("link\n"));
    assert(!linked.slice(ready.length).includes("whole"));
    await adaptive(19, "9007199254740993", "1.5", " + 3");
    assert.equal(log(), linked);
    await adaptive(21, "9007199254740993", "1.5", " + 5");
    assert(log().slice(linked.length).endsWith("link\n"));
    writeFileSync(join(root, "adaptive", "main." + name), `type State = { x: int, y: int }
function start(): State { return { x: 7, y: 4 } }
function update(w: State, input: Input, dt: number): State { return w }
function draw(w: State) uses Canvas { clear(w.x + w.y) }
`);
    await adaptive(11);
    assert(log().slice(linked.length).includes("whole"));
    if (process.platform === "linux") {
      const tmp = join(root, "temps"), slow = join(root, "slow");
      mkdirSync(tmp);
      writeFileSync(slow, "");
      const pids = () => readFileSync(slow, "utf8").trim().split(/\s+/).filter(Boolean);
      const gone = pid => !existsSync("/proc/" + pid);
      const waiting = await play("waiting", { ...options, TMPDIR: tmp, SLOW: slow });
      await waiting(16);
      await waitFor(() => pids().length >= 2, "both background compilers");
      const first = pids();
      assert.equal(first.length, 2);
      for (let i = 0; i < 12; i++) {
        await waiting(27 + i, String(9007199254740994n + BigInt(i)), "2.5");
        assert.deepEqual(pids(), first);
        assert(first.every(pid => !gone(pid)));
      }
      // Changing the state does invalidate both workers.
      writeFileSync(join(root, "waiting", "main." + name), readFileSync(join(root, "adaptive", "main." + name)));
      await waiting(11);
      await waitFor(() => first.every(gone) && pids().length >= 4, "save to cancel the first pair");
      const server = servers.pop();
      const done = once(server, "close", { signal: AbortSignal.timeout(5000) });
      server.kill();
      await done;
      await waitFor(() => pids().every(pid => gone(pid) ||
        /State:\s+Z/.test(readFileSync("/proc/" + pid + "/status", "utf8"))), "compilers to stop");
      assert.deepEqual(readdirSync(tmp), []);
    }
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
  for (let i = 0; i < 1000; i++) {
    await a(17 + i, String(9007199254740994n + BigInt(i)), "1.5");
  }
  rmSync(join(root, "a", "main." + name));
  await a(null);
  console.log("independent games, 1000 replacements, deletion and a damaged cache");
} finally {
  await Promise.all(servers.map(s => {
    const done = once(s, "close", { signal: AbortSignal.timeout(5000) });
    s.kill();
    return done;
  }));
  rmSync(root, { recursive: true });
}
