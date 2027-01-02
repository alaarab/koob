// Two servers share a cache folder, but each gets its own numbers and game.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { setTimeout as delay } from "node:timers/promises";
import { once } from "node:events";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, symlinkSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, parse } from "node:path";
import { replaceFile } from "./replace_file.mjs";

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
  replaceFile(tmp, join(folder, "main." + name));
}

async function play(id, env = {}, initial) {
  const folder = join(root, id);
  mkdirSync(folder);
  if (initial) writeFileSync(join(folder, "main." + name), initial);
  else write(folder, "9007199254740993", "1.5");
  const server = spawn(compiler, ["play", folder], { env: { ...process.env, KOOB_TEST_PRIORITY: "1", XDG_CACHE_HOME: cache, ...env } });
  servers.push(server);
  const [line] = await once(server.stdout, "data", { signal: AbortSignal.timeout(30000) });
  const url = /http:\S+/.exec(line)[0];
  server.stdout.resume();
  let after = 0;
  return async (color, n, scale, extra) => {
    if (n) write(folder, n, scale, extra);
    const next = async () => (await fetch(url + "/next?after=" + after, { signal: AbortSignal.timeout(30000) })).json();
    const news = await next() ?? await next();
    if (color === null) {
      assert(!news.ok && news.text.includes("there are no ." + name + " files"), news.text);
      return;
    }
    assert(news.ok, news.text);
    after = news.version;
    if (typeof color === "function") return color(news.game);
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
  if (process.platform !== "win32") {
    const clang = process.env.CLANG || "clang";
    driver = clang.includes("/") ? clang : which(clang);
    const real = realpathSync(driver);
    const answer = execFileSync(driver, ["--target=wasm32", "-print-prog-name=wasm-ld"], { encoding: "utf8", timeout: 10000 }).trim();
    linker = [answer.includes("/") && answer, join(dirname(driver), "wasm-ld"), join(dirname(real), "wasm-ld"), which("wasm-ld")].find(p => p && existsSync(p));
    assert(linker, "cannot find clang's wasm-ld");
    // A wrapper outside clang's directory loses the nearby linker when clang reports only its name.
    if (answer === "wasm-ld") prefix = dirname(linker);
  }
  if (process.argv.includes("--without-linker")) {
    // Only clang knows where the linker is. Keep native builds working too.
    const tools = join(root, "tools");
    mkdirSync(tools);
    for (const tool of ["as", "ld", "sleep", "seq"]) symlinkSync(which(tool), join(tools, tool));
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
  "wasm-ld "*--whole-archive*)
    echo linking >> "$LOG"
    if test -n "$NO_PIPE"; then exit 1; fi
    if test -n "$HOLD"; then
      for i in $(seq 1 1200); do
        test -f "$HOLD" && break
        sleep 0.05
      done
      test -f "$HOLD" || { echo timeout >> "$LOG"; exit 1; }
    fi
    exec "$REAL_LINKER" "$@" ;;
  "wasm-ld "*) echo link >> "$LOG"; exec "$REAL_LINKER" "$@" ;;
  "clang "*--export=__stack_pointer*)
    if test -n "$INTERRUPT" && ! test -e "$INTERRUPT"; then
      : > "$INTERRUPT"
      kill -TERM $$
    fi
    echo whole >> "$LOG" ;;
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
if test -n "$REFUSE"; then set -- -fuse-ld="$TEST_LINKER" "$@"; fi
exec clang "$@"
`);
      chmodSync(path, 0o755);
    }
    const waitFor = async (condition, message) => {
      for (let i = 0; i < 1800; i++) {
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
    const small = op => `function score(x: int): int { return x ${op} 2 }
function start(): int { return score(10) }
function update(w: int, input: Input, dt: number): int { return w }
function draw(w: int) uses Canvas { clear(w) }
`;
    const saveSmall = (id, op) => {
      const file = join(root, id, "main." + name);
      writeFileSync(file + ".tmp", small(op));
      replaceFile(file + ".tmp", file);
    };
    // This driver can build a whole game but never tells us which
    // linker it uses. Keep ordinary inlining and omit the stack export.
    const hidden = join(root, "hidden");
    mkdirSync(hidden);
    writeFileSync(join(hidden, "clang"), `#!/bin/sh
case "$*" in
  *-print-prog-name=wasm-ld*) exit 1 ;;
  *--export=__stack_pointer*) echo unexpected >> "$LOG" ;;
esac
export PATH="$ORIGINAL"
exec "$REAL" "$@"
`, { mode: 0o755 });
    // Homebrew's clang finds its linker in PATH, so it can call our wrapper here.
    const plainLog = join(root, "plain-log");
    writeFileSync(plainLog, "");
    const plain = await play("plain-rule", { ...options, CLANG: driver, LOG: plainLog }, small("+"));
    const unknown = await play("unknown", { ...options, PATH: hidden, REAL: driver }, small("+"));
    assert.equal(await unknown(12), await plain(12));
    saveSmall("unknown", "-");
    saveSmall("plain-rule", "-");
    assert.equal(await unknown(8), await plain(8));
    assert.equal(log(), "");
    // At most one ordinary link for each build, and no compiled pieces.
    assert.match(readFileSync(plainLog, "utf8"), /^(link\nlink\n)?$/);
    // A compiler interrupted on the first build can try again on the next save.
    const interrupted = join(root, "interrupted");
    const retry = await play("interrupted-game", {
      ...options, LOG: join(root, "interrupted-log"), INTERRUPT: interrupted, KOOB_LIVE_ROUTE: "1",
    }, small("+"));
    let retries = "";
    servers.at(-1).stderr.on("data", chunk => retries += chunk);
    await retry(12);
    assert(existsSync(interrupted));
    saveSmall("interrupted-game", "-");
    await retry(8);
    await waitFor(() => retries.includes("base: ready"), "new build after interruption");
    saveSmall("interrupted-game", "+");
    await retry(12);
    await waitFor(() => retries.includes("route: direct"), "direct after interruption");
    const refused = join(root, "refused");
    const tools = join(root, "rejecting"), replacement = join(tools, "wasm-ld");
    mkdirSync(tools);
    writeFileSync(replacement, `#!/bin/sh
case "$*" in
  *--export=__stack_pointer*)
    echo rejected >> "$REFUSE"
    echo "unsupported stack export" >&2
    exit 1 ;;
esac
exec "$REAL_LINKER" "$@"
`, { mode: 0o755 });
    const ordinary = await play("ordinary", {
      ...options, LOG: join(root, "ordinary-log"), REFUSE: refused,
      TEST_LINKER: replacement, KOOB_LIVE_ROUTE: "1",
    }, small("+"));
    let errors = "";
    servers.at(-1).stderr.on("data", chunk => errors += chunk);
    await ordinary(12);
    saveSmall("ordinary", "-");
    await ordinary(8);
    assert.equal(readFileSync(refused, "utf8"), "rejected\n");
    assert(!errors.includes("unsupported stack export"));
    // Replacing a tool invalidates the remembered failure.
    writeFileSync(replacement + ".new", '#!/bin/sh\nexec "$REAL_LINKER" "$@"\n', { mode: 0o755 });
    replaceFile(replacement + ".new", replacement);
    saveSmall("ordinary", "+");
    await ordinary(12);
    await waitFor(() => errors.includes("base: ready"), "replacement linker");
    saveSmall("ordinary", "-");
    await ordinary(8);
    await waitFor(() => errors.includes("route: direct"), "direct after linker replacement");
    assert.equal(readFileSync(refused, "utf8"), "rejected\n");
    for (const id of ["files", "retry"]) {
      let events = "";
      const game = await play(id, {
        ...options, LOG: join(root, id + "-log"), KOOB_LIVE_ROUTE: "1",
        ...(id === "files" ? { KOOB_LIVE_FILES: "1" } : { NO_PIPE: "1" }),
      }, small("+"));
      servers.at(-1).stderr.on("data", chunk => events += chunk);
      await game(12);
      await waitFor(() => events.includes("base: ready"), id);
      assert(events.includes("base: linking through files"), events);
      assert.equal(events.includes("pipe link failed"), id === "retry");
      saveSmall(id, "-");
      await game(8);
      await waitFor(() => events.includes("base: optimized") && events.includes("route: direct"), id + " edit");
    }
    // A switch between sine and cosine needs neither a new runtime
    // nor a new object, even after the optimized link has finished.
    const wave = fn => small("+").replace("x + 2", `10 + int(Math.${fn}(x) * 10)`);
    const waveLog = join(root, "wave-log");
    const waveGame = await play("wave", { ...options, LOG: waveLog, KOOB_LIVE_ROUTE: "1" }, wave("sin"));
    let waveEvents = "";
    servers.at(-1).stderr.on("data", chunk => waveEvents += chunk);
    await waveGame(5);
    await waitFor(() => waveEvents.includes("base: ready"), "sine");
    const sine = readFileSync(waveLog, "utf8");
    const waveFile = join(root, "wave", "main." + name);
    writeFileSync(waveFile + ".tmp", wave("cos"));
    replaceFile(waveFile + ".tmp", waveFile);
    await waveGame(2);
    await waitFor(() => waveEvents.includes("base: optimized") && waveEvents.includes("route: direct"), "cosine");
    assert.equal(readFileSync(waveLog, "utf8"), sine);
    // A new small rule has no slot. Change it with two calls, then
    // remove it. Both calls must be updated on each save.
    for (const [n, expected] of [[1, 12], [2, 14], [0, 2]]) {
      const next = n ? small("+").replace("x + 2", "extra(x) + extra(0)") +
        `function extra(n: int): int { return n + ${n} }\n` : wave("cos");
      writeFileSync(waveFile + ".tmp", next);
      replaceFile(waveFile + ".tmp", waveFile);
      await waveGame(expected);
      assert.equal(readFileSync(waveLog, "utf8"), sine);
    }
    const base = `function start(): int { return 10 }
function update(w: int, input: Input, dt: number): int { return w }
function draw(w: int) uses Canvas { clear(a(w) + b(w)) }
function a(x: int): int { return x + 1 }
function b(x: int): int { return x * 2 }
`;
    const fact = base.replace("a(w) + b(w)", "fact(5)") +
      "function fact(n: int): int { return n < 2 ? 1 : n * fact(n - 1) }\n";
    const insert = (rule, call) => base.replace("function b", rule + "\nfunction b")
      .replace("a(w) + b(w)", "a(w) + b(w) + " + call);
    for (const [id, code, color] of [
      ["recursive", fact, 120],
      ["middle", insert("function n(x: int): int { return x - 3 }", "n(w)"), 38],
      ["signature", insert("function n(x: number): number { return x / 4.0 }", "int(n(w))"), 33],
    ]) {
      const game = await play(id, { ...options, LOG: join(root, id + "-log"), KOOB_LIVE_ROUTE: "1" }, base);
      let events = "";
      servers.at(-1).stderr.on("data", chunk => events += chunk);
      await game(31);
      const file = join(root, id, "main." + name);
      const edit = async (source, route) => {
        await waitFor(() => events.includes("base: ready"), id);
        events = "";
        writeFileSync(file + ".tmp", source);
        replaceFile(file + ".tmp", file);
        await game(color);
        await waitFor(() => events.includes("route: "), id);
        assert.match(events, route);
      };
      await edit(code, id === "middle" ? /route: (direct|clang)/ : /route: clang/);
      if (id === "recursive") await edit(fact + "// unchanged\n", /route: same/);
    }
    const adaptive = await play("adaptive", { ...options, KOOB_LIVE_ROUTE: "1" });
    let events = "";
    servers.at(-1).stderr.on("data", chunk => events += chunk);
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
      const ended = pid => {
        try { return gone(pid) || /State:\s+Z/.test(readFileSync("/proc/" + pid + "/status", "utf8")); } catch (e) {
          // It can go between the two looks.
          if (e.code === "ENOENT" || e.code === "ESRCH") return true;
          throw e;
        }
      };
      await waitFor(() => pids().every(ended), "compilers to stop");
      assert.deepEqual(readdirSync(tmp), []);
    }
    // Make a constant and its caller share an optimized object. Hold
    // the first link across edits to two bodies and a setting.
    if (process.platform === "linux") {
      const hold = join(root, "finish"), file = join(root, "held", "main." + name);
      const held = await play("held", { ...options, HOLD: hold, KOOB_LIVE_ROUTE: "1" });
      let routes = "";
      servers.at(-1).stderr.on("data", chunk => routes += chunk);
      await held(16);
      const edit = async (value, extra, amount, expected) => {
        const steps = Array.from({length:24}, (_, i) =>
          `function step${i}(x: int): int { return ${i ? "step" + (i - 1) : "caller"}(x) }`).join("\n");
        writeFileSync(file + ".tmp", `function fixed(x: int): int { return ${value} }
function caller(x: int): int { return fixed(x) + 1 }
${steps}
function bonus(): int { return ${amount} }
function other(x: int): int { return x + ${extra} }
function start(): int { return other(step23(10)) + bonus() }
function update(w: int, input: Input, dt: number): int { return w }
function draw(w: int) uses Canvas { clear(w) }
`);
        replaceFile(file + ".tmp", file);
        await held(expected);
      };
      const before = log().length;
      await edit(4, 2, 1, 8);
      await waitFor(() => log().slice(before).includes("linking"), "background link");
      const started = log();
      await edit(5, 2, 1, 9);
      await edit(5, 3, 1, 10);
      await edit(5, 3, 2, 11);
      assert(!routes.includes("base: optimized"));
      writeFileSync(hold, "");
      await waitFor(() => routes.includes("base: ready"), "optimized game");
      await edit(5, 3, 3, 12);
      await edit("x", 3, 3, 17);
      await waitFor(() => routes.split("base: optimized").length === 3, "both optimized saves");
      assert.equal(log(), started);
      // A change that needs clang leaves a quick object in the cache.
      // That group too should finish optimizing while the game runs.
      await edit("int(Math.sin(x))", 3, 3, 7);
      await waitFor(() => routes.split("base: ready").length === 3, "optimized fallback");
      const full = log();
      await edit("int(Math.min(Math.sin(x), 0.0))", 3, 3, 7);
      assert(!log().slice(full.length).includes("whole"));
      assert(log().slice(full.length).includes("link\n"));
      await waitFor(() => routes.split("base: ready").length === 4, "optimized changed group");
      const rebuilt = log();
      await edit("int(Math.min(Math.sin(x), 0.0))", 4, 3, 8);
      await waitFor(() => routes.split("base: optimized").length === 4, "save after fallback");
      assert.equal(log(), rebuilt);
    }
    // Two callers of a small rule must both see its replacement. Even
    // after changing the code's size, settings still have their own slot.
    const rule = async (op, n, expected, blank = "") => {
      const source = join(root, "adaptive", "main." + name);
      writeFileSync(source + ".tmp", `function amount(): int { return ${n} }
${blank}function score(x: int): int { return x ${op} amount() }
function start(): int { return score(10) }
function update(w: int, input: Input, dt: number): int { return w }
function draw(w: int) uses Canvas { clear(score(w)) }
`);
      replaceFile(source + ".tmp", source);
      const bytes = await adaptive(expected);
      if (typeof expected === "function") return;
      const mod = new WebAssembly.Module(Buffer.from(bytes, "base64"));
      assert(!WebAssembly.Module.exports(mod).some(e => e.name.startsWith("rule")));
    };
    const readyAfter = start => waitFor(() => events.slice(start).includes("base: ready"), "optimized link");
    const beforeRule = events.length;
    await rule("+", 2, 14);
    await readyAfter(beforeRule);
    const builtRule = log();
    await rule("-", 2, 6);
    await rule("-", 3, 4);
    // Overflow in a new body, followed by an edit that moves only lines.
    const overflow = line => async game => {
      const failure = new Error("stop");
      const env = new Proxy({
        fail(code, loc) {
          assert.equal(code, 2);
          assert.equal(game.locs[loc][1], line);
          throw failure;
        }
      }, { get: (t, k) => t[k] ?? (() => { throw Error(String(k)); }) });
      const { instance } = await WebAssembly.instantiate(Buffer.from(game.wasm, "base64"), { env });
      assert.throws(() => instance.exports.start(), e => e === failure);
    };
    await rule("+", "9223372036854775807", overflow(2));
    await rule("+", "9223372036854775807", overflow(4), "\n\n");
    await rule("+", 3, 16);
    assert.equal(log(), builtRule);
    // An integer converted to f32 needs a different instruction from a
    // double rounded to f32. Check finite values and NaN in the same game.
    const decimal = async (expression, expected) => {
      const source = join(root, "adaptive", "main." + name);
      writeFileSync(source + ".tmp", `const FLOAT_BITS = 32
function score(x: int): int { return x + 1 }
function start(): int { return score(10) }
function update(w: int, input: Input, dt: number): int { return w }
function draw(w: int) uses Canvas { clear(int(${expression})) }
`);
      replaceFile(source + ".tmp", source);
      await adaptive(expected);
    };
    const beforeDecimal = events.length;
    await decimal("w / 2", 5);
    await readyAfter(beforeDecimal);
    const builtDecimal = log();
    await decimal("(w - w) / (w - w)", 0);
    await decimal("w / 3", 3);
    assert.equal(log(), builtDecimal);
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
  rmSync(root, { recursive: true, maxRetries: 20 });
}
