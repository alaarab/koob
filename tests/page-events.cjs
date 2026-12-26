// What a real browser does with the page in tests/page-events, where the tests of the language can't look.
const { chromium } = require(process.env.PLAYWRIGHT);
const assert = require("node:assert");
(async () => {
  const browser = await chromium.launch({ executablePath: process.env.BROWSER });
  const page = await browser.newPage();
  page.on("pageerror", e => { throw e; });
  await page.goto("file://" + process.argv[2]);
  await page.waitForSelector("#page > *");
  const is = async (what, want) => assert.deepEqual(await page.evaluate(what), want);
  const log = () => document.getElementById("log").textContent;
  const chosen = () => { const s = document.querySelector("select:not(#none)"); return [s.value, s.selectedOptions[0].textContent]; };
  const button = name => page.getByRole("button", { name, exact: true });

  // A picture's parts are a picture's too, wherever they were made.
  await is(() => [...document.querySelectorAll("svg *")].map(x => `${x.namespaceURI.slice(-3)} ${x.localName}`).join(),
    "svg circle,svg g,svg g,svg circle,svg foreignObject,tml p,svg circle,svg circle");
  await is(() => [...document.querySelectorAll("circle")].every(x => x.getBoundingClientRect().width > 0), true);
  // A text can begin with any character, and the one after it stays what it is.
  await is(() => [...document.getElementById("mark").childNodes].map(x => x.textContent).filter(Boolean), ["\u{feff}A", "B"]);
  await is(() => [document.getElementById("sign").textContent, document.getElementById("pair").textContent], ["Infinity", "1,0,7"]);
  await is(chosen, ["b", "Second"]);
  // A form whose field has this name looks like that.
  await page.evaluate(() => { top_.root.getElementsByTagName = "a field"; });
  await page.getByTitle("one").fill("first");
  await page.getByTitle("two").fill("second");
  await is(() => [document.getElementById("none").selectedIndex, document.getElementById("count").textContent], [0, "none"]);
  await button("Swap").click();
  await is(() => document.getElementById("count").textContent, "Tea");
  await is(chosen, ["b", "First"]);
  await is(() => document.getElementById("sign").textContent, "-Infinity");
  // The same field moves, with what was typed.
  await is(() => [...document.querySelectorAll("#keys input")].map(x => x.title + " " + x.value), ["two second", "one first"]);
  await is(() => { const b = document.querySelector("[aria-pressed]"); return ["pressed", "busy", "live"].map(n => b.getAttribute("aria-" + n)); }, ["true", "false", "true"]);

  // The same as in the tests that are written in the language.
  await button("Go").click();
  await page.getByTitle("Go on").click();
  await button("Value").click();
  await is(log, "inner false label  value v ");
  await page.getByText("Flag").click();
  await is(() => document.querySelector("[type=checkbox]").checked, true);
  for (const [name, key, more] of [["Name", "a", "Ada a "], ["Mail", "Escape", ""], ["Words", "Enter", ""], ["Mail", "Enter", "sent "]]) {
    const before = await page.evaluate(log);
    await page.getByPlaceholder(name).press(key);
    await is(log, before + more);
  }
  for (const [act, more] of [[() => button("Cancel").click(), "cancel "], [() => button("Cancel").press("Enter"), "cancel "],
    [() => page.getByTitle("Post").click(), "sent "], [() => page.getByTitle("Box").press("a"), "false a "]]) {
    const before = await page.evaluate(log);
    await act();
    await is(log, before + more);
  }
  await browser.close();
  console.log("a browser does the same as the tests");
})().catch(e => { console.error(e); process.exit(1); });
