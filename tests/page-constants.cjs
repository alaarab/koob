const { chromium } = require(process.env.PLAYWRIGHT);
const assert = require("node:assert/strict");
const { pathToFileURL } = require("node:url");

(async () => {
  const browser = await chromium.launch({ executablePath: process.env.BROWSER });
  try {
    const page = await browser.newPage();
    page.setDefaultTimeout(10000);
    page.on("pageerror", e => { throw e; });
    for (const [i, file] of process.argv.slice(2).entries()) {
      await page.goto(pathToFileURL(file).href);
      await page.getByRole("button").click();
      assert.equal(await page.locator("#page p").textContent(), i % 2 ? "More!" : "Add!");
    }
  } finally {
    await browser.close();
  }
})();
