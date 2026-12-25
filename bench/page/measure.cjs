// Measures the same page made in different ways, in a headless Chrome:
//
//     PLAYWRIGHT=... BROWSER=... node measure.cjs koob=DIR react=DIR ...
//
// Each number is the median, in milliseconds, of a click up to the finished layout, and in
// parentheses the part of that which is code.
const { chromium } = require(process.env.PLAYWRIGHT ?? "playwright");
const http = require("http"), fs = require("fs"), path = require("path"), zlib = require("zlib");
const ROUNDS = +(process.env.ROUNDS ?? 15);
// What to click first, what to measure, and how many rows there are afterwards.
const STEPS = [
  ["Create 1,000 rows", ["clear"], "run", 1000],
  ["Replace 1,000 rows", ["run"], "run", 1000],
  ["Create 10,000 rows", ["clear"], "runlots", 10000],
  ["Append 1,000 to 10,000", ["runlots"], "add", 11000],
  ["Update every 10th of 1,000", ["run"], "update", 1000],
  ["Update every 10th of 10,000", ["runlots"], "update", 10000],
  ["Select one of 1,000", ["run"], ["a", 500], 1000],
  ["Select one of 10,000", ["runlots"], ["a", 5000], 10000],
  ["Swap two of 1,000", ["run"], "swap", 1000],
  ["Remove one of 1,000", ["run"], [".remove a", 400], 999],
  ["Remove one of 10,000", ["runlots"], [".remove a", 400], 9999],
  ["Clear 10,000 rows", ["runlots"], "clear", 0],
];
const only = STEPS.filter(s => s[0].includes(process.env.ONLY ?? ""));
const median = v => v.sort((a, b) => a - b)[v.length >> 1];
(async () => {
  const dirs = process.argv.slice(2).map(a => a.split("="));
  const server = http.createServer((q, r) => {
    const file = path.join("/", decodeURIComponent(q.url.split("?")[0])), [, n] = file.split("/");
    const full = path.join(dirs.find(d => d[0] === n)?.[1] ?? "/nothing", file.slice(n.length + 1));
    fs.readFile(full.endsWith("/") ? full + "index.html" : full, (e, b) => {
      r.writeHead(e ? 404 : 200, { "Content-Type": full.endsWith(".js") ? "text/javascript" : "text/html" });
      r.end(b);
    });
  }).listen(0);
  const base = `http://127.0.0.1:${server.address().port}`;
  const browser = await chromium.launch({ executablePath: process.env.BROWSER, args: ["--js-flags=--expose-gc"] });
  const table = only.map(s => [s[0]]), sizes = ["Download, compressed"], starts = ["Ready after"], memory = ["Memory with 10,000 rows"];
  for (const [name, dir] of dirs) {
    const files = fs.readdirSync(dir, { recursive: true }).map(f => path.join(dir, f)).filter(f => fs.statSync(f).isFile());
    sizes.push((files.reduce((n, f) => n + zlib.gzipSync(fs.readFileSync(f)).length, 0) / 1000).toFixed(0) + " kB");
    const ready = [];
    for (let i = 0; i < ROUNDS; i++) {
      const page = await browser.newPage();
      await page.goto(`${base}/${name}/`);
      await page.waitForSelector("#run");
      ready.push(await page.evaluate(() => new Promise(done => requestAnimationFrame(() => done(performance.getEntriesByName("first-contentful-paint")[0]?.startTime ?? performance.now())))));
      await page.close();
    }
    starts.push(median(ready).toFixed(0) + " ms");
    const page = await browser.newPage();
    page.on("pageerror", e => console.log(name, e.message));
    await page.goto(`${base}/${name}/`);
    await page.waitForSelector("#run");
    for (const [i, [what, before, click, rows]] of only.entries()) {
      const r = await page.evaluate(async ([before, click, rows, rounds]) => {
        const rest = () => new Promise(r => setTimeout(r, 20));
        const press = async c => { (typeof c === "string" ? document.getElementById(c) : document.querySelectorAll("tbody " + c[0])[c[1]]).click(); await null; await null; };
        const all = [];
        for (let i = 0; i < rounds + 3; i++) {
          for (const b of before) await press(b);
          document.body.offsetHeight;
          await rest();
          gc();
          const target = typeof click === "string" ? document.getElementById(click) : document.querySelectorAll("tbody " + click[0])[click[1]];
          const t0 = performance.now();
          target.click();
          await null; await null;
          const t1 = performance.now();
          document.body.offsetHeight;
          const t2 = performance.now();
          if (document.querySelectorAll("tbody tr").length !== rows) throw new Error("the page has the wrong rows");
          if (i >= 3) all.push([t2 - t0, t1 - t0]);
        }
        return all;
      }, [before, click, rows, ROUNDS]);
      table[i].push(`${median(r.map(x => x[0])).toFixed(1)} (${median(r.map(x => x[1])).toFixed(1)})`);
    }
    await page.evaluate(() => document.getElementById("runlots").click());
    memory.push(((await page.evaluate(() => { gc(); return performance.memory.usedJSHeapSize + (typeof wasm === "undefined" ? 0 : wasm.memory.buffer.byteLength); })) / 1e6).toFixed(0) + " MB");
    await page.close();
  }
  const print = r => console.log(r.map((c, i) => i ? c.padStart(16) : c.padEnd(30)).join(""));
  print(["", ...dirs.map(d => d[0])]);
  [...table, sizes, starts, memory].forEach(print);
  await browser.close();
  server.close();
})();
