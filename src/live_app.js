// `play`: after a save the page comes again, and everything that the player did is done again.
const KEPT = "koob events", AGAIN = "koob again";
// Loading the page by hand starts from the beginning.
let done = sessionStorage.getItem(AGAIN) ? JSON.parse(sessionStorage.getItem(KEPT) ?? "[]") : [];
sessionStorage.removeItem(AGAIN);
// What waits for the repair.
let left = [];
sent = (e, ...event) => {
  // It comes after those that wait.
  (left.length ? left : done).push(event);
  sessionStorage.setItem(KEPT, JSON.stringify([...done, ...left]));
  send(e, ...event);
};
function opened() {
  problem({{PROBLEM}});
  const all = done;
  left = [];
  done = [];
  for (const event of all) {
    // What was done before may not fit the new code. Then the page goes on from there.
    try { check(event[0]); send(null, ...event); done.push(event); } catch {
      // While the last save doesn't compile, this is older code. What fails in it waits for the repair.
      if (!{{BUILT}}) left = all.slice(done.length);
      break;
    }
  }
  sessionStorage.setItem(KEPT, JSON.stringify([...done, ...left]));
}
function check(path) {
  let piece = top_;
  for (let i = 0; i + 1 < path.length; i += 2) piece = piece.lists[path[i]][path[i + 1]];
  if (!piece.t.parts[path[path.length - 1]].event) throw 0;
}
let version = {{VERSION}};
const shown = "{{GAME}}";
(async () => {
  for (;;) {
    try {
      const next = await (await fetch("/next?after=" + version + "&game=" + shown)).json();
      if (!next) continue;
      version = next.version;
      // A page that stopped comes again with the next code that compiles, also if only a test changed.
      if (next.game || stopped && next.built) {
        sessionStorage.setItem(AGAIN, 1);
        return location.reload();
      }
      problem(next.ok ? "" : next.text);
    } catch { await new Promise(r => setTimeout(r, 500)); }
  }
})();
