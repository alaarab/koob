// Run one generated page through its own loader and input handling. Advance one
// frame explicitly so both runtimes draw the same state even on a busy system.
const { chromium } = require(process.env.PLAYWRIGHT);
const { pathToFileURL } = require("node:url");

(async () => {
  const browser = await chromium.launch({ executablePath: process.env.BROWSER, args: ["--disable-gpu"] });
  try {
    const page = await browser.newPage();
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    page.on("console", m => {
      if (m.type() === "log") console.log(m.text());
      if (m.type() === "error") errors.push(m.text());
    });
    await page.addInitScript(() => { window.requestAnimationFrame = () => 0; });
    await page.goto(pathToFileURL(process.argv[2]).href);
    await page.waitForFunction(() => wasm || stopped, null, { polling: 10, timeout: 10000 });
    const hash = await page.evaluate(() => {
      if (stopped) throw new Error(document.getElementById("error").textContent);
      step();
      wasm.draw();
      return String(wasm.state_hash());
    });
    if (errors.length) throw new Error(errors.join("\n"));
    console.log(hash);
  } finally {
    await browser.close();
  }
})();
