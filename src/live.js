// Only in the page of `play`. It keeps everything that the player did. The same code with the
// same input always makes the same game, so new code can play all of it again and get to the
// same moment, and so can a player who goes back in time.
let version = 0, shown = "", log = [], now = 0, playing = true, seed = Date.now() >>> 0, broken = false, busy = false;
// Copies of the game's memory at some steps, for this version of the code only.
let saved = [], every = 600;
const KEEP = 60;

const save = () => saved.push({ at: now, memory: new Uint8Array(wasm.memory.buffer).slice() });
function restart() {
  // Only startup uses the recorded seed. Drawing still gets fresh values.
  starting = true;
  wasm.starting(1, seed);
  try { wasm.start(); } finally { wasm.starting(0, 0); starting = false; }
  now = 0;
  saved = [];
  every = 600;
  save();
}
let starting = false;
const clock = env.now, tone = env.tone;
env.now = () => starting ? seed : clock();
env.tone = (...a) => { if (!busy) tone(...a); };

function advance() {
  const i = log[now];
  // If the code fails, this step is the one to try again.
  broken = true;
  // Spreading before STEP builds another argument array on every replayed tick.
  wasm.update(i[0], i[1], i[2], i[3], i[4], i[5], i[6], i[7], i[8], i[9],
    i[10], i[11], i[12], i[13], i[14], i[15], STEP);
  broken = false;
  now++;
  if (now % every === 0 && saved[saved.length - 1].at < now) {
    save();
    if (saved.length > KEEP) { saved = saved.filter((_, k) => k % 2 === 0); every *= 2; }
  }
}
// Brings the game to a step, by starting from the nearest copy before it.
function go(to) {
  busy = true;
  try {
    if (!saved.length) restart();
    const from = saved.findLast(s => s.at <= to);
    if (broken || to < now || from.at > now) {
      const m = new Uint8Array(wasm.memory.buffer);
      m.set(from.memory);
      m.fill(0, from.memory.length);
      now = from.at;
      broken = false;
    }
    while (now < to) advance();
  } finally { busy = false; }
}

margin = 48;
document.body.insertAdjacentHTML("beforeend", `
<style>
  body { place-items: start center; }
  #bar { position: fixed; inset: auto 0 0; height: 48px; box-sizing: border-box; padding: 0 12px; display: flex; gap: 12px; align-items: center; background: #161a22; color: #cfd6e4; font: 13px/1 ui-monospace, monospace; }
  #bar button { font: inherit; color: inherit; background: #262c38; border: 0; border-radius: 6px; padding: 8px 10px; cursor: pointer; }
  #bar input { flex: 1; min-width: 60px; }
  #bar .bad { background: #8a2433; color: #fff; }
  #said { position: fixed; inset: auto 12px 60px; max-height: 50%; overflow: auto; margin: 0; padding: 12px; background: #5a1420; color: #fff; font: 13px/1.5 ui-monospace, monospace; border-radius: 8px; white-space: pre-wrap; }
  #error { display: none; }
</style>
<pre id="said" role="alert" hidden></pre>
<div id="bar">
  <button id="toggle" title="Escape">Pause</button>
  <input id="time" type="range" min="0" value="0" aria-label="Time">
  <span id="clock"></span>
  <button id="again" title="Backspace">Restart</button>
  <button id="copy" title="What you did up to here, for the drive command">Copy script</button>
  <span id="tests"></span>
</div>`);
const $ = id => document.getElementById(id);
let failure = "", problem = "";
function show() {
  $("toggle").textContent = playing ? "Pause" : "Play";
  $("time").max = log.length;
  $("time").value = now;
  $("clock").textContent = (now / 60).toFixed(1) + " s";
  const text = [failure, problem].filter(Boolean).join("\n\n");
  if ($("said").textContent !== text) $("said").textContent = text;
  $("said").hidden = !text;
}
// Runs something that the game's code can make fail. The game then waits for new code.
function attempt(f) {
  failure = "";
  try { f(); wasm.draw(); } catch (e) {
    failure = `The game stopped after ${(now / 60).toFixed(1)} s. ${e.message}\nIt goes on from here when you save a fix.`;
  }
  show();
}
function toggle() {
  if (failure) return;
  playing = !playing;
  first.tapped = second.tapped = fired = false;
  // What came after this moment is forgotten once the player goes on from here.
  if (playing) {
    log.length = now;
    saved = saved.filter(s => s.at <= now);
  }
  show();
}
function again() {
  seed = Date.now() >>> 0;
  log = [];
  playing = true;
  attempt(restart);
}
// What the player did up to this moment, as a script that plays it again without a window.
function script() {
  const out = ["# recording", `chance ${seed}`], held = new Set();
  const spots = [{ x: 0, y: 0, down: 0 }, { x: 0, y: 0, down: 0 }];
  // With the step that failed, if one did.
  const end = now + (broken ? 1 : 0);
  for (let step = 0; step < end; step++) {
    const i = log[step], say = text => out.push(`${(step / 60).toFixed(3)} ${text}`);
    const keys = [];
    for (let k = 0; k < 26; k++) if (i[14] >> k & 1) keys.push(String.fromCharCode(65 + k));
    for (let k = 0; k < 10; k++) if (i[15] >> k & 1) keys.push(String(k));
    for (const [at, name, letter] of [[4, "Left", "A"], [5, "Right", "D"], [6, "Up", "W"], [7, "Down", "S"], [8, "Space"]])
      if (i[at] && !keys.includes(letter)) keys.push(name);
    // Space can go up and down again, or down and up, between two steps.
    if (i[9]) {
      if (held.has("Space")) say("release Space");
      say("hold Space");
      held.add("Space");
    }
    const up = [...held].filter(k => !keys.includes(k)), down = keys.filter(k => !held.has(k));
    if (up.length) say("release " + up.join(" "));
    if (down.length) say("hold " + down.join(" "));
    up.forEach(k => held.delete(k));
    down.forEach(k => held.add(k));
    for (const [at, spot, word] of [[0, spots[0], ""], [10, spots[1], "second "]]) {
      const [x, y, touching, tapped] = i.slice(at, at + 4), place = `${x} ${y}`;
      if (tapped) say(`${word}touch ${place}`);
      else if (x !== spot.x || y !== spot.y) say(`${word}move ${place}`);
      if (!touching && (spot.down || tapped)) say(word + "lift");
      Object.assign(spot, { x, y, down: touching });
    }
  }
  return out.concat(`${(end / 60).toFixed(3)} show world`, "# end recording", "").join("\n");
}
const seek = to => { playing = false; attempt(() => go(Math.min(Math.max(to, 0), log.length))); };
$("toggle").onclick = e => { toggle(); e.target.blur(); };
$("again").onclick = e => { again(); e.target.blur(); };
$("copy").onclick = async e => {
  const button = e.target;
  button.blur();
  await navigator.clipboard.writeText(script());
  button.textContent = "Copied";
  setTimeout(() => button.textContent = "Copy script", 1500);
};
$("time").oninput = e => seek(+e.target.value);
$("time").onchange = e => e.target.blur();
addEventListener("keydown", e => {
  if (e.ctrlKey || e.metaKey || e.altKey) return;
  if (e.code === "Escape" && !e.repeat) toggle();
  if (e.code === "Backspace" && !e.repeat) again();
  if (e.code === "BracketLeft") seek(now - 1);
  if (e.code === "BracketRight") seek(now + 1);
});

step = () => {
  const i = input(), old = log[now - 1] ?? [];
  // What went down while the game stood still goes down now. A script can't say it in another way.
  for (const [down, just] of [[8, 9], [2, 3], [12, 13]]) if (i[down] && !old[down]) i[just] = 1;
  log.push(i);
  advance();
};
frame = t => {
  owed = Math.min(owed + (t - last) / 1000, 0.1);
  last = t;
  if (playing && !failure && wasm) attempt(() => { while (owed >= STEP) { owed -= STEP; step(); } });
  else owed = 0;
  requestAnimationFrame(frame);
};

async function change(game) {
  // Decode the whole module at once in browsers that support it.
  const next = Uint8Array.fromBase64
    ? (await WebAssembly.instantiate(Uint8Array.fromBase64(game.wasm), { env })).instance.exports
    : await load(game.wasm);
  await get(game.pictures);
  wasm = next;
  ({ width: WIDTH, height: HEIGHT, locs: LOCS, files: FILES } = game);
  document.title = game.title;
  resize();
  const to = playing ? log.length : now + (broken ? 1 : 0), start = performance.now();
  attempt(() => {
    busy = true;
    try { restart(); } finally { busy = false; }
    broken = false;
    go(to);
  });
  console.log(`new code played ${now} steps again in ${(performance.now() - start).toFixed(1)} ms`);
}
begin = async () => {
  requestAnimationFrame(t => { last = t; frame(t); });
  for (;;) {
    let news;
    try { news = await (await fetch("/next?after=" + version + "&game=" + shown)).json(); } catch {
      $("tests").textContent = "not connected";
      $("tests").className = "bad";
      await new Promise(r => setTimeout(r, 1000));
      version = 0;
      continue;
    }
    if (!news) continue;
    // Another kind of page can't take over in this one.
    if (news.game?.app) return location.reload();
    if (news.game) await change(news.game), shown = news.id;
    const n = news.text.match(/(\d+) failed, (\d+) passed, (\d+) cached/);
    problem = news.ok ? "" : news.text;
    $("tests").textContent = n ? (+n[1] ? `${n[1]} failed` : `${+n[2] + +n[3]} tests pass`) : "error";
    $("tests").className = news.ok ? "" : "bad";
    version = news.version;
    show();
  }
};
