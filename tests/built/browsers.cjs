// Runs the browser build in Chromium, Firefox and WebKit, which Safari uses:
// node browsers.cjs FOLDER, which wasm-bindgen --target web made. PLAYWRIGHT is where playwright is.
const { createServer } = require("http");
const { readFileSync } = require("fs");
const path = require("path");
const playwright = require(process.env.PLAYWRIGHT || path.resolve("node_modules/playwright"));

const files = { "/": ["text/html", Buffer.from("<!doctype html><title>Test</title>")] };
for (const [name, kind] of [["built_test.js", "text/javascript"], ["built_test_bg.wasm", "application/wasm"]]) {
  files["/" + name] = [kind, readFileSync(path.join(process.argv[2], name))];
}
const server = createServer((request, answer) => {
  const [kind, body] = files[request.url] || ["text/plain", ""];
  answer.writeHead(body ? 200 : 404, { "content-type": kind }).end(body);
});
server.listen(0, "127.0.0.1", async () => {
  let failed = false;
  for (const name of (process.env.BROWSERS || "chromium firefox webkit").split(" ")) {
    const browser = await playwright[name].launch({ executablePath: process.env.BROWSER });
    const page = await browser.newPage();
    await page.goto(`http://127.0.0.1:${server.address().port}/`);
    const said = await page.evaluate(async () => {
      const code = await import("/built_test.js");
      await code.default();
      return code.check();
    }).catch(e => "FAILED: " + e);
    console.log(`${name} ${browser.version()}: ${said}`);
    failed ||= said.startsWith("FAILED");
    await browser.close();
  }
  process.exit(failed ? 1 : 0);
});
