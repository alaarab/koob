const {chromium} = require(process.env.PLAYWRIGHT || "playwright");
const readline = require("node:readline");

async function main() {
  const browser = await chromium.launch({
    executablePath: process.env.CHROMIUM || "chromium",
    args: ["--disable-gpu", "--disable-webgl"], timeout: 15000
  });
  const page = await browser.newPage({viewport: {width:480, height:384}});
  page.setDefaultTimeout(15000);
  page.on("pageerror", e => console.error(e.message));
  await page.addInitScript(() => {
    const write = console.log;
    console.log = (...args) => {
      const m = String(args[0]).match(/played (\d+) steps again in ([\d.]+) ms/);
      if (m) window.reload = [+m[1], +m[2]];
      write(...args);
    };
  });
  const lines = readline.createInterface({input: process.stdin});
  try {
    for await (const line of lines) {
      const {url, pixel, to} = JSON.parse(line);
      if (url) await page.goto(url, {waitUntil:"domcontentloaded"});
      if (url === "about:blank") { console.log("[]"); continue; }
      if (to) await page.evaluate(end => {
        if (typeof advanceTo === "function") advanceTo(end);
        else {
          for (let i = now; i < end; i++) step();
          wasm.draw();
        }
      }, to);
      if (url) {
        const failure = await page.evaluate(() => document.querySelector("pre")?.textContent);
        if (failure) throw Error(failure);
      }
      const seen = await page.waitForFunction(expected => {
        const c = document.querySelector("canvas");
        if (!c || c.width !== 480 || c.height !== 336) return false;
        const ctx = c.getContext("2d");
        function read(x) {
          const [r,g,b] = ctx.getImageData(x,312,1,1).data;
          return (r << 16) | (g << 8) | b;
        }
        if (read(456) !== expected || read(408) < 1) return false;
        return [read(408), ...(window.reload || [0,0])];
      }, pixel, {polling:"raf"});
      console.log(JSON.stringify(await seen.jsonValue()));
      await seen.dispose();
    }
  } finally {
    lines.close();
    process.stdin.pause();
    await browser.close();
  }
}
main().catch(e => {console.error(e); process.exitCode = 1});
