// Plays a game in a real browser while its code changes, and checks that the same moment comes
// back each time.
//
// usage: node play.cjs KOOB FOLDER     (a copy of examples/squeeze, which this changes)
const { chromium } = require(process.env.PLAYWRIGHT || "playwright");
const { execFileSync, spawn } = require("node:child_process");
const { mkdirSync, readdirSync, readFileSync, unlinkSync, writeFileSync } = require("node:fs");
const assert = require("node:assert");

const [koob, folder] = process.argv.slice(2);
const server = spawn(koob, ["play", folder]);
const address = new Promise((resolve, reject) => {
  const timer = setTimeout(() => reject(new Error("no address from play")), 20000);
  server.stdout.on("data", d => {
    const m = /http:\S+/.exec(d);
    if (m) { clearTimeout(timer); resolve(m[0]); }
  });
});
const next = async (query, end = Date.now() + 20000) => {
  const url = await address + "/next?after=" + query;
  return (await fetch(url, { signal: AbortSignal.timeout(Math.max(1, end - Date.now())) })).json();
};
(async () => {
  const browser = await chromium.launch({ executablePath: process.env.BROWSER });
  const page = await browser.newPage({ viewport: { width: 420, height: 700 } });
  page.on("pageerror", e => { throw e; });
  const file = folder + "/" + readdirSync(folder).find(f => f.startsWith("squeeze.")), original = readFileSync(file, "utf8");
  const edit = async (from, to, until) => {
    assert(original.includes(from), from);
    const t = performance.now(), old = await page.evaluate(() => version);
    writeFileSync(file, original.replace(from, to));
    await page.waitForFunction(`version > ${old} && (${until})()`, null, { polling: 5, timeout: 20000 });
    console.log(`  saved to seen in ${(performance.now() - t).toFixed(0)} ms`);
  };
  const state = () => page.evaluate(() => [now, log.length, String(wasm.state_hash())]);
  const same = async (to, want) => { await page.evaluate(n => seek(n), to); assert.deepEqual(await state(), want); };

  await page.goto(await address);
  await page.waitForFunction(() => wasm && now > 5);
  await page.mouse.click(200, 300);
  for (let i = 0; i < 8; i++) {
    await page.mouse.move(30, 200 + i % 3 * 60);
    await page.mouse.down();
    await page.mouse.move(370, 260 + i % 3 * 60, { steps: 12 });
    await page.mouse.up();
    await page.waitForTimeout(300);
  }
  await page.keyboard.press("Escape");
  const end = await state();
  assert(end[0] > 120 && end[0] === end[1]);
  // The script for `drive` comes to the same state without a browser.
  writeFileSync(folder + "/script.txt", await page.evaluate(() => script()) + `expect hash(world) == ${end[2]}\n`);
  const driven = execFileSync(koob, ["drive", folder, folder + "/script.txt"], { encoding: "utf8" });
  console.log("  without a browser: " + driven.trim().split("\n").pop());

  // Back in time and forward again.
  await same(60, [60, end[1], (await page.evaluate(() => (seek(60), String(wasm.state_hash()))))]);
  await same(end[0], end);
  await page.evaluate(() => seek(0));
  await same(end[0], end);

  // Passing and failing tests update the message without replaying input.
  // A new tab and a tab that missed a save must still get the game.
  const firstGame = await page.evaluate(() => (window.originalGame = wasm, shown));
  const assertion = "expect(a != saved)";
  await edit(assertion, "expect(false)", () => problem.includes("going back and replaying"));
  assert(await page.evaluate(() => wasm === window.originalGame));
  await edit(assertion, assertion, () => !problem);
  assert(await page.evaluate(() => wasm === window.originalGame));
  assert.deepEqual(await state(), end);
  const news = id => page.evaluate(async id => (await (await fetch("/next?after=0&game=" + id, { signal: AbortSignal.timeout(20000) })).json()).game, id);
  assert.equal(await news(firstGame), null);
  assert((await news("")).wasm);
  assert((await news("another")).wasm);

  // A new picture shows up without a change to the code.
  for (const size of [7, 9]) {
    writeFileSync(folder + "/dot.svg", `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="5"/>`);
    await page.waitForFunction(n => pictures.get("dot.svg")?.image.width === n, size, { polling: 5, timeout: 20000 });
  }
  assert.deepEqual(await state(), end);
  assert((await news(firstGame)).pictures["dot.svg"]);
  // A new name changes nothing in the game's state.
  await edit('TITLE = "Squeeze"', 'TITLE = "Other"', () => document.title === "Other");
  assert.deepEqual(await state(), end);
  // Other rules make another game from the same input.
  await edit("GRAVITY = 620", "GRAVITY = 500", () => document.title === "Squeeze");
  const other = await state();
  assert.equal(other[0], end[0]);
  assert.notEqual(other[2], end[2]);
  // Code that doesn't compile leaves the game as it is.
  await edit("GRAVITY = 620", "GRAVITY = ", () => !document.getElementById("said").hidden);
  assert.deepEqual(await state(), other);

  await edit("GRAVITY = 620", "GRAVITY = 620", () => document.getElementById("said").hidden);
  assert.deepEqual(await state(), end);

  // A game that fails goes on from there once it's fixed.
  await page.keyboard.press("Escape");
  const head = "function update(world: World, input: Input, seconds: number): World {";
  await edit(head, head + "\n  if (input.up) world.score = [1][world.fruits.length + 1]", () => !problem);
  await page.keyboard.down("ArrowUp");
  await page.waitForFunction(() => failure);
  await page.keyboard.up("ArrowUp");
  console.log("  " + await page.evaluate(() => failure.replace("\n", " ")));
  const [at, length] = await state();
  assert.equal(length, at + 1);

  await edit(head, head, () => !problem && !failure);
  await page.waitForFunction(n => now > n + 20, at);

  // An hour of play.
  console.log("  " + await page.evaluate(() => {
    playing = false;
    const n = log.length, t = performance.now();
    while (log.length < 216000) log.push(log[log.length % n]);
    go(log.length);
    const u = performance.now(), h = String(wasm.state_hash());
    go(100000);
    const v = performance.now();
    go(log.length);
    if (h !== String(wasm.state_hash())) throw new Error("another state");
    return `an hour again in ${(u - t).toFixed(0)} ms, back to the middle in ${(v - u).toFixed(1)} ms, ${saved.length} copies of ${(wasm.memory.buffer.byteLength / 1e6).toFixed(1)} MB`;
  }));
  // Going on from an earlier moment forgets the copies after it too.
  await page.evaluate(() => { seek(30); toggle(); });
  assert(await page.evaluate(() => saved.every(s => s.at <= 30)));
  // A Space tap fits entirely between two steps. Score it only on the fired edge.
  await edit(head, head + "\n  if (input.fired && !input.fire) world.score++", () => !problem);
  const tap = await page.evaluate(() => {
    again();
    playing = false;
    dispatchEvent(new KeyboardEvent("keydown", { code: "Space" }));
    dispatchEvent(new KeyboardEvent("keyup", { code: "Space" }));
    step();
    return script() + `expect world.score == 1\nexpect hash(world) == ${wasm.state_hash()}\n`;
  });
  writeFileSync(folder + "/script.txt", tap);
  execFileSync(koob, ["drive", folder, folder + "/script.txt"], { timeout: 15000 });

  // What goes down while the game stands still, and is still down when it goes on.
  const kept = await page.evaluate(() => {
    again();
    toggle();
    dispatchEvent(new KeyboardEvent("keydown", { code: "Space" }));
    for (const f of [first, second]) Object.assign(f, { x: 30, y: 40, touching: true, tapped: true, id: 1 });
    toggle();
    step();
    step();
    dispatchEvent(new KeyboardEvent("keyup", { code: "Space" }));
    for (const f of [first, second]) Object.assign(f, { touching: false, id: null });
    return script() + `expect hash(world) == ${wasm.state_hash()}\n`;
  });
  assert(kept.includes("hold Space") && kept.includes(" touch 30 40") && kept.includes("second touch 30 40"), kept);
  writeFileSync(folder + "/script.txt", kept);
  execFileSync(koob, ["drive", folder, folder + "/script.txt"], { timeout: 15000 });

  // A script of a game that failed has the step that failed.
  await edit(head, head + "\n  expect(!input.down)", () => !problem);
  const failing = await page.evaluate(() => {
    again();
    playing = false;
    step();
    dispatchEvent(new KeyboardEvent("keydown", { code: "ArrowDown" }));
    attempt(step);
    dispatchEvent(new KeyboardEvent("keyup", { code: "ArrowDown" }));
    return script();
  });
  writeFileSync(folder + "/script.txt", failing);
  assert.throws(() => execFileSync(koob, ["drive", folder, folder + "/script.txt"], { timeout: 15000, stdio: "pipe" }), e => /this expectation is false/.test(e.stdout));
  await edit(head, head, () => !problem && !failure);

  // Changing only a replay updates the tests on the page.
  mkdirSync(folder + "/replays", { recursive: true });
  const replay = folder + "/replays/check.play";
  writeFileSync(replay, "expect true\n");
  await edit('TITLE = "Squeeze"', 'TITLE = "With rules"\nnever("nothing", (w: World) => false)', () => document.title === "With rules" && !problem);
  writeFileSync(replay, "expect false\n");
  await page.waitForFunction(() => problem.includes("check.play"), null, { timeout: 20000 });
  writeFileSync(replay, "expect true\n");
  await page.waitForFunction(() => !problem, null, { timeout: 20000 });

  // Nobody else can read the code.
  const { request } = require("node:http");
  const url = await address;
  const status = await new Promise((resolve, reject) => request(url, {
    headers: { host: "evil.example:8000" }, signal: AbortSignal.timeout(20000)
  }, x => resolve(x.statusCode)).on("error", reject).end());
  assert.equal(status, 403);
  // An HTML page keeps its DOM on a test-only save, including when a
  // failure clears. A style edit still has to replace the page.
  const [beforeApp, gameShown] = await page.evaluate(() => [version, shown]);
  unlinkSync(replay);
  const app = `type App = { n: int }
function start(): App { return { n: 1 } }
function view(app: App): Html { return <main>{app.n}</main> }
test("extra", () => { expect(true) })`;
  writeFileSync(file, app);
  let after = beforeApp;
  for (const end = Date.now() + 20000;;) {
    assert(Date.now() < end, "no update for the new page");
    // The save can be read while the file is still empty. Who shows nothing then gets the last good game, which is the old one.
    const update = await next(`${after}&game=${gameShown}`, end);
    if (!update) continue;
    if (update.game) break;
    after = update.version;
  }
  // The tab of the game shows the page now.
  await page.waitForFunction(() => document.querySelector("main")?.textContent === "1", null, { timeout: 20000 });
  await page.close();
  const tab = await browser.newPage();
  await tab.goto(await address);
  await tab.waitForSelector("main");
  await tab.evaluate(() => window.kept = document.querySelector("main"));
  writeFileSync(file, app.replace("expect(true)", "expect(false)"));
  await tab.waitForFunction(() => document.getElementById("error").textContent.includes("extra"));
  writeFileSync(file, app);
  await tab.waitForFunction(() => document.getElementById("error").hidden);
  assert(await tab.evaluate(() => window.kept === document.querySelector("main")));
  // The page keeps a title that looks like one of its own marks.
  writeFileSync(file, `const TITLE = "{{GAME}}"\n` + app);
  await tab.waitForFunction(() => document.title === "{{GAME}}" && /^[0-9a-f]{32}$/.test(shown));
  writeFileSync(file, app);
  await tab.waitForFunction(() => document.title !== "{{GAME}}" && document.querySelector("main"));
  // One request that gets lost changes nothing on the page.
  await tab.evaluate(() => window.kept = document.querySelector("main"));
  let lost = 0;
  await tab.route("**/next?after=*", route => { lost++; return route.abort(); }, { times: 1 });
  writeFileSync(file, app.replace("expect(true)", "expect(false)"));
  await tab.waitForFunction(() => document.getElementById("error").textContent.includes("extra"));
  writeFileSync(file, app);
  await tab.waitForFunction(() => document.getElementById("error").hidden);
  assert.equal(lost, 1);
  assert(await tab.evaluate(() => window.kept === document.querySelector("main")));
  // A tab from an earlier server has a smaller number, or a larger one if the clock went back. It gets
  // an answer at once: nothing new if it shows this very page, and else the game.
  const [number, id] = await tab.evaluate(() => [version, shown]);
  assert(number > 1e12);
  for (const other of [1, number - 5000, number + 5000]) for (const [shows, wants] of [[id, false], ["another", true]])
    assert.equal(!!(await next(`${other}&game=${shows}`)).game, wants);
  // A page that stopped works again after any save, also one that changes only a test.
  const stops = app.replace("<main>{app.n}</main>", `<main><p>{app.n}</p>
  <button onClick={() => app.n = [8][app.n]}>stop</button><button onClick={() => app.n = app.n + 1}>up</button></main>`);
  writeFileSync(file, stops);
  await tab.getByText("stop").click();
  await tab.waitForFunction(() => document.getElementById("error").textContent.includes("The page stopped"));
  writeFileSync(file, stops.replace("expect(true)", "expect(2 == 2)"));
  await tab.waitForFunction(() => document.getElementById("error").hidden);
  await tab.getByText("up").click();
  await tab.waitForFunction(() => document.querySelector("p").textContent === "2");
  // Code that doesn't compile leaves the page and its clicks for the repair.
  await tab.getByText("stop").click();
  await tab.waitForFunction(() => document.getElementById("error").textContent.includes("The page stopped"));
  writeFileSync(file, stops + "\nfunction");
  await tab.waitForFunction(() => { const e = document.getElementById("error"); return !e.hidden && !e.textContent.includes("The page stopped"); });
  writeFileSync(file, stops.replace("[8][app.n]", "app.n + 10"));
  await tab.waitForFunction(() => document.querySelector("p").textContent === "12");
  // The same if the page missed the last good code before that.
  writeFileSync(file, stops);
  await tab.waitForFunction(() => document.querySelector("p").textContent === "2");
  await tab.route("**/next?after=*", route => route.abort());
  // This answers the request that is already on its way. The page gets none of the next saves.
  const last = await tab.evaluate(() => version);
  writeFileSync(file, stops.replace("expect(true)", "expect(3 == 3)"));
  await tab.waitForFunction(last => version > last, last);
  const [seen, displayed] = await tab.evaluate(() => [version, shown]);
  await tab.getByText("stop").click();
  await tab.waitForFunction(() => document.getElementById("error").textContent.includes("The page stopped"));
  // Waits for a later save that compiles, or for one that does not. The server answers this at once.
  const saved = async built => {
    for (const end = Date.now() + 20000;; await new Promise(r => setTimeout(r, 20))) {
      const x = await next(0, end);
      if (x?.version > seen && x.built === built && (!built || x.id !== displayed)) return;
      assert(Date.now() < end, "no save that " + (built ? "compiles" : "does not compile"));
    }
  };
  writeFileSync(file, stops.replace(">up<", ">more<"));
  await saved(true);
  writeFileSync(file, stops.replace(">up<", ">more<") + "\nfunction");
  await saved(false);
  await tab.unroute("**/next?after=*");
  await tab.waitForFunction(() => { const e = document.getElementById("error"); return !e.hidden && !e.textContent.includes("The page stopped"); });
  writeFileSync(file, stops.replace(">up<", ">more<").replace("[8][app.n]", "app.n + 10"));
  await tab.waitForFunction(() => document.querySelector("p").textContent === "12");
  // The same if the page comes again with code from before a save that doesn't compile.
  writeFileSync(file, stops);
  await tab.waitForFunction(() => document.querySelector("p").textContent === "2");
  await tab.getByText("stop").click();
  await tab.waitForFunction(() => document.getElementById("error").textContent.includes("The page stopped"));
  let late;
  const held = new Promise(go => late = go);
  // Only the request that waits gets the late answer. The same one again would load the page again and again.
  await tab.route("**/next?after=*", async route => {
    await held;
    const json = late.answer;
    late.answer = null;
    await (json ? route.fulfill({ json }) : route.continue()).catch(() => {});
  });
  const before = await tab.evaluate(() => [version, shown]);
  // The request that is on its way already gets the first of these, and it changes nothing here.
  writeFileSync(file, stops.replace("expect(true)", "expect(4 == 4)") + "\nfunction");
  await tab.waitForFunction(v => version > v, before[0]);
  writeFileSync(file, stops.replace(">up<", ">more<"));
  for (const end = Date.now() + 20000;; await new Promise(r => setTimeout(r, 20))) {
    assert(Date.now() < end, "no answer with the new code");
    const x = await next(`0&game=${before[1]}`, end);
    if (x?.game && x.id !== before[1]) { late.answer = x; break; }
  }
  writeFileSync(file, stops.replace(">up<", ">more<") + "\nfunction");
  for (const end = Date.now() + 20000; (await next(0, end))?.built !== false;) assert(Date.now() < end, "the broken code was not read");
  await tab.evaluate(() => window.before = true);
  late();
  await tab.waitForFunction(() => !window.before && document.querySelector("p"));
  await tab.unroute("**/next?after=*");
  // Another click in the meantime comes after the one that waits, and doesn't take its place.
  await tab.getByText("more").dispatchEvent("click");
  await tab.waitForFunction(() => document.querySelector("p").textContent === "3");
  writeFileSync(file, stops.replace(">up<", ">more<").replace("[8][app.n]", "app.n + 10"));
  await tab.waitForFunction(() => document.querySelector("p").textContent === "13");
  writeFileSync(folder + "/style.css", "main { color: rgb(11, 22, 33) }");
  await tab.waitForFunction(() => document.querySelector("main") && getComputedStyle(document.querySelector("main")).color === "rgb(11, 22, 33)");
  await browser.close();
  server.kill();
  console.log("ok");
})().catch(e => { console.error(e); server.kill(); process.exit(1); });
