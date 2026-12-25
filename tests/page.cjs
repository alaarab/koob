// Clicks and types on a page at random, and checks after each step that the page, which only
// changed where it had to, is the same as one that is made from nothing.
const { chromium } = require(process.env.PLAYWRIGHT);
// Fewer say too little, also on a busy computer.
const LEAST = 500;
(async () => {
  const [, , file, seconds] = process.argv;
  const browser = await chromium.launch({ executablePath: process.env.BROWSER });
  const page = await browser.newPage();
  const problems = [];
  page.on("pageerror", e => problems.push(e.stack));
  page.on("console", m => m.type() === "error" && problems.push(m.text()));
  await page.goto("file://" + file);
  await page.waitForSelector("#page > *");
  const result = await page.evaluate(async ([seconds, least]) => {
    let seed = Date.now() % 2147483647;
    const roll = n => (seed = seed * 48271 % 2147483647) % n;
    // The order of an element's attributes means nothing.
    const html = n => n.nodeType === 3 ? n.data.replaceAll("<", "&lt;") : `<${n.localName} ${[...n.attributes].map(a => a.name + "=" + JSON.stringify(a.value)).sort().join(" ")}>${[...n.childNodes].map(html).join("|")}</>`;
    const look = root => html(root) + [...root.querySelectorAll("input, select")].map(x => `${x.value} ${x.checked}`);
    const fresh = () => {
      const old = top_, replace = host.replaceChildren;
      let made;
      host.replaceChildren = x => { made = x; };
      wasm.whole();
      host.replaceChildren = replace;
      top_ = old;
      return made;
    };
    const first = seed, end = performance.now() + seconds * 1000;
    let steps = 0;
    const done = [];
    while (performance.now() < end || steps < least) {
      const items = new Map([...host.querySelectorAll("li[data-id]")].map(x => [x.dataset.id, x]));
      const all = [...host.querySelectorAll("button, input, select, i")], x = all[roll(all.length)];
      // Many elements would make the steps slow, and few would leave little to compare.
      if (items.size > 40) [...all].find(b => b.textContent === "thin").click();
      if (x.localName === "input" && x.type !== "checkbox") {
        x.value += "aé🍐 <"[roll(5)];
        x.dispatchEvent(new InputEvent("input", { bubbles: true }));
      } else if (x.localName === "select") {
        x.value = roll(4);
        x.dispatchEvent(new InputEvent("input", { bubbles: true }));
      } else if (x.textContent !== "clear" || roll(4) === 0) x.click();
      done.push(x.textContent || x.localName);
      steps++;
      const made = fresh();
      document.createElement("div").append(made);
      if (look(host.firstChild) !== look(made)) return { first, steps, last: done.slice(-3), is: look(host.firstChild), should: look(made) };
      for (const x of host.querySelectorAll("li[data-id]")) if (items.has(x.dataset.id) && items.get(x.dataset.id) !== x) return { first, steps, last: done.slice(-3), is: "another element for item " + x.dataset.id };
      if (stopped) return { first, steps, last: done.slice(-3), is: "stopped" };
      if (steps % 100 === 0) await new Promise(r => setTimeout(r));
    }
    return { steps };
  }, [+seconds, LEAST]);
  await browser.close();
  if (result.is || problems.length) {
    console.log(result, problems.slice(0, 3));
    process.exit(1);
  }
  console.log(`the page was the same as a new one after each of ${result.steps} random steps (at least ${LEAST})`);
})();
