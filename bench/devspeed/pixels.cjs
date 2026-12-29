// One browser tab for both engines. Each command replies after canvas readback.
const {chromium} = require(process.env.PLAYWRIGHT || "playwright");
const readline = require("node:readline");

async function main() {
  const browser = await chromium.launch({
    executablePath: process.env.CHROMIUM || "/usr/bin/chromium",
    args: ["--disable-gpu", "--disable-webgl"],
    timeout: 15000
  });
  const page = await browser.newPage({viewport: {width: 480, height: 384}});
  page.setDefaultTimeout(10000);
  page.on("pageerror", e => console.error(e.message));
  const lines = readline.createInterface({input: process.stdin});
  try {
    for await (const line of lines) {
      const {url, sample, column, click, hash} = JSON.parse(line);
      if (url === "about:blank") {
        await page.goto(url);
        console.log("closed");
        continue;
      }
      if (url) await page.goto(url, {waitUntil: "domcontentloaded"});
      if (click) await page.mouse.click(24, 312);
      const result = await page.waitForFunction(([expected, col]) => {
        const c = document.querySelector("canvas");
        if (!c || c.width !== 480 || c.height !== 336) return false;
        const ctx = c.getContext("2d");
        function pixel(x, y) {
          const [r,g,b] = ctx.getImageData(x*48+24, y*48+24, 1, 1).data;
          return (r << 16) | (g << 8) | b;
        }
        if (pixel(9,6) !== expected) return false;
        if (col != null && pixel(col,1) !== 0xff785a) return false;
        if (col != null) return "ready";
        return pixel(2,1) === 0xff785a ? "kept" : pixel(1,1) === 0xff785a ? "reset" : false;
      }, [sample, column], {polling: "raf", timeout: 10000});
      let state = await result.jsonValue();
      await result.dispose();
      if (hash) state = await page.evaluate(async () => {
        const ctx = document.querySelector("canvas").getContext("2d");
        const data = ctx.getImageData(0,0,480,336).data;
        const digest = await crypto.subtle.digest("SHA-256", data);
        return Array.from(new Uint8Array(digest), b => b.toString(16).padStart(2,"0")).join("");
      });
      console.log(state);
    }
  } catch (error) {
    console.error(await page.evaluate(() => {
      const c = document.querySelector("canvas");
      return [document.body.innerText.slice(0, 1500), c?.width, c?.height,
        c && Array.from(c.getContext("2d").getImageData(456, 312, 1, 1).data)];
    }));
    throw error;
  } finally {
    lines.close();
    process.stdin.pause();
    await browser.close();
  }
}
main().catch(e => { console.error(e); process.exitCode = 1; });
