// Turns the numbers that the compiled code writes into changes to the page. `runtime.c` says
// what they mean.
const SVG = "http://www.w3.org/2000/svg";
const NOTHING = 0, WORDS = 1, DIGITS = 2, SWITCH = 3, NODES = 4, ON = 5, CHANGED_NODES = 6;
const MOVED = 1 << 30;
let ops, at, texts, letter;

// ---- Templates ----

// Those in the page, and those inside of an `svg`, where the same names are other elements.
const templates = [new Map(), new Map()];
const draws = node => node.namespaceURI === SVG && node.localName !== "foreignObject";
const plain = s => s.replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, '"').replace(/&#123;/g, "{").replace(/&amp;/g, "&");

// A template, from its text in the program's memory. `parts` says for each part of the page that can
// change how to get to its element, and which attribute or event it is. No name means that it is
// between the element's children.
function template(p, within) {
  const view = new DataView(wasm.memory.buffer);
  const s = read(p + 32, Number(view.getBigInt64(p + 8, true)));
  const parts = [], path = [];
  let i = 0, node = null, root;
  const events = [];
  const put = n => { if (node) { node.appendChild(n); path.push(node.childNodes.length - 1); } else root = n; node = n; };
  while (i < s.length) {
    if (s.startsWith("</>", i)) {
      node = node.parentNode;
      path.pop();
      i += 3;
    } else if (s[i] === "<") {
      const end = i + s.slice(i).search(/[ >]/), tag = s.slice(i + 1, end);
      const svg = tag === "svg" || (node ? draws(node) : within);
      // A picture has no `div`, which is what a component's children are in.
      put(svg ? document.createElementNS(SVG, tag === "div" ? "g" : tag) : document.createElement(tag));
      i = end;
      while (s[i] === " ") {
        if (s[i + 1] === "{") {
          const end = s.indexOf("}", i), name = s.slice(i + 2, end);
          const event = EVENTS.includes(name);
          if (event) events.push({ name, path: path.slice(), part: parts.length });
          parts.push({ path: path.slice(), name, event, again: false });
          i = end + 1;
        } else {
          const equals = s.indexOf("=", i), end = s.indexOf('"', equals + 2);
          const name = s.slice(i + 1, equals), value = plain(s.slice(equals + 2, end));
          node.setAttribute(name, name === "src" ? PICTURES[value] ?? value : value);
          i = end + 1;
        }
      }
      i++;
    } else if (s[i] === "{") {
      node.appendChild(document.createTextNode(""));
      parts.push({ path: [...path, node.childNodes.length - 1], name: null, event: false, again: false });
      i += 2;
    } else {
      const end = i + s.slice(i).search(/[<{]/);
      node.appendChild(document.createTextNode(plain(s.slice(i, end))));
      i = end;
    }
  }
  // Two attributes of one element only need one walk to it.
  let last = null;
  for (const q of parts) {
    if (q.event) continue;
    q.again = last !== null && last.join() === q.path.join();
    last = q.path;
  }
  const t = { root, parts, events, lists: parts.some(q => q.name === null) };
  templates[+within].set(p, t);
  return t;
}
function walk(node, path) {
  for (let i = 0; i < path.length; i++) {
    node = node.firstChild;
    for (let k = path[i]; k > 0; k--) node = node.nextSibling;
  }
  return node;
}

// ---- Making and changing ----

// An element of the page that came from a template: `nodes` has the place of each part, and `lists`
// the elements in there. `up` is the one around it, and `slot` the number of its part there.
class Piece {
  constructor(t, root, nodes, lists, up, slot) {
    this.t = t;
    this.root = root;
    this.nodes = nodes;
    this.lists = lists;
    this.up = up;
    this.slot = slot;
  }
}
let later = [];

const word = () => { const n = ops[at++]; return texts.substring(letter, letter += n); };
const digits = () => {
  const low = ops[at++] >>> 0, high = ops[at++];
  return String(high === 0 ? low : Math.abs(high) < 1 << 20 ? high * 4294967296 + low : (BigInt(high) << 32n) + BigInt(low));
};

// `within` says whether it goes into a picture.
function make(up, slot, within) {
  const p = ops[at++], t = templates[+within].get(p) ?? template(p, within);
  const root = t.root.cloneNode(true), parts = t.parts, n = parts.length;
  const nodes = n ? new Array(n) : null;
  const piece = new Piece(t, root, nodes, t.lists ? new Array(n).fill(null) : null, up, slot);
  // The places come first, since filling one can add elements in front of another.
  let node = root;
  for (let i = 0; i < n; i++) {
    const q = parts[i];
    if (!q.event && !q.again) node = walk(root, q.path);
    nodes[i] = node;
  }
  root.shownPiece = piece;
  for (let i = 0; i < n; i++) fill(piece, i, ops[at++], true);
  return piece;
}

// Puts a value in its place.
function fill(piece, i, kind, fresh) {
  const q = piece.t.parts[i], node = piece.nodes[i];
  // Whether there is something to do right now.
  if (q.event) return void (piece.nodes[i] = kind === ON);
  if (q.name !== null) return attribute(node, q.name, kind);
  if (!fresh && piece.lists[i]) {
    for (const x of piece.lists[i]) x.root.remove();
    piece.lists[i] = null;
  }
  if (kind === NODES) {
    if (!fresh) node.data = "";
    const n = ops[at++], list = new Array(n), parent = node.parentNode, within = draws(parent);
    for (let k = 0; k < n; k++) {
      const x = list[k] = make(piece, i, within);
      parent.insertBefore(x.root, node);
    }
    piece.lists[i] = list;
  } else {
    const s = kind === WORDS ? word() : kind === DIGITS ? digits() : "";
    if (!fresh || s) node.data = s;
  }
}

function attribute(node, name, kind) {
  const on = kind === SWITCH ? ops[at++] : 0;
  const value = kind === WORDS ? word() : kind === DIGITS ? digits() : null;
  if (name === "value") {
    node.shownValue = value ?? "";
    // A choice has to be there before it can be chosen, so `show` does that.
    if (node.localName !== "select" && node.value !== node.shownValue) node.value = node.shownValue;
  } else if (name === "checked" || name === "selected") {
    node[name] = node[name === "checked" ? "shownChecked" : "shownSelected"] = on === 1;
  } else if (kind === SWITCH && !name.startsWith("aria-")) {
    node.toggleAttribute(name, on === 1);
    if (name === "autofocus" && on) later.push(() => node.focus());
  } else if (kind === NOTHING) {
    node.removeAttribute(name);
  } else {
    const s = kind === SWITCH ? String(on === 1) : value;
    node.setAttribute(name, name === "src" ? PICTURES[s] ?? s : s);
  }
}

function change(piece) {
  for (let i; (i = ops[at++]) !== 0;) {
    const kind = ops[at++];
    if (kind === CHANGED_NODES) changeList(piece, i - 1);
    else fill(piece, i - 1, kind, false);
  }
}

function changeList(piece, slot) {
  const end = piece.nodes[slot], parent = end.parentNode;
  let list = piece.lists[slot];
  if (ops[at++]) {
    const within = draws(parent);
    const start = ops[at++], gone = ops[at++], come = ops[at++];
    // What is in front of the first element that changes, if anything.
    let before = start > 0 ? list[start - 1].root : (list.length ? list[0].root : end).previousSibling;
    const old = list.slice(start, start + gone), fresh = new Array(come);
    const moves = new Uint8Array(come);
    for (let k = 0; k < come; k++) {
      const from = ops[at++];
      if (from < 0) {
        fresh[k] = make(piece, slot, within);
        moves[k] = 1;
      } else {
        const i = from & ~MOVED;
        fresh[k] = old[i];
        old[i] = null;
        moves[k] = from & MOVED ? 1 : 0;
      }
    }
    if (gone === list.length && !before && !end.nextSibling && old.every(x => x)) {
      // Everything goes, which is one step for the browser.
      parent.textContent = "";
      parent.appendChild(end);
    } else {
      for (const x of old) if (x) x.root.remove();
    }
    for (let k = 0; k < come; k++) {
      const root = fresh[k].root;
      if (moves[k]) parent.insertBefore(root, before ? before.nextSibling : parent.firstChild);
      before = root;
    }
    list = piece.lists[slot] = gone === list.length ? fresh : list.slice(0, start).concat(fresh, list.slice(start + gone));
  }
  for (let i; (i = ops[at++]) !== 0;) change(list[i - 1]);
}

// ---- The page ----

const host = document.getElementById("page");
const selects = Element.prototype.getElementsByTagName;
let top_, changing = false;
function show(p, n, text, bytes) {
  if (!n) return;
  // Copies, because a new template can come up in between.
  ops = new Int32Array(wasm.memory.buffer, p, n);
  texts = bytes ? read(text, bytes) : "";
  at = 1;
  letter = 0;
  changing = true;
  if (ops[0] === 1) {
    top_ = make(null, 0, false);
    host.replaceChildren(top_.root);
  } else change(top_);
  // Also if only the choices changed.
  // In a list that shows several, no choice looks like "" too. And a form's fields can have the names of what a form can do.
  for (const x of [top_.root, ...selects.call(top_.root, "select")])
    if (x.localName === "select" && x.shownValue !== undefined && (x.value !== x.shownValue || x.selectedIndex < 0)) x.value = x.shownValue;
  for (const f of later) f();
  later = [];
  changing = false;
}

const EVENTS = ["click", "dblclick", "input", "submit", "keydown", "keyup", "focusin", "focusout", "pointerdown", "pointermove", "pointerup", "contextmenu"];

// The innermost element that listens for the event gets it.
function find(target, type) {
  for (let node = target; node && node !== host; node = node.parentNode) {
    const piece = node.shownPiece;
    if (!piece) continue;
    const all = piece.t.events.filter(e => e.name === type && piece.nodes[e.part]).map(e => ({ ...e, node: walkNow(piece, e.path) }));
    for (let n = target; ; n = n.parentNode) {
      const hit = all.find(e => e.node === n);
      if (hit) return { piece, part: hit.part, node: n };
      if (n === node) break;
    }
  }
  return null;
}
// Follows a template's path when lists have added elements since.
function walkNow(piece, path) {
  let node = piece.root;
  for (const k of path) {
    node = node.firstChild;
    for (let i = k; i > 0 || node.shownPiece; node = node.nextSibling) if (!node.shownPiece) i--;
  }
  return node;
}
function send(e, path, value, checked, key, x, y) {
  const v = new TextEncoder().encode(value), k = new TextEncoder().encode(key);
  const room = wasm.room(path.length * 4 + v.length + k.length);
  new Int32Array(wasm.memory.buffer, room, path.length).set(path);
  bytes(room + path.length * 4, v.length).set(v);
  bytes(room + path.length * 4 + v.length, k.length).set(k);
  wasm.event(path.length, v.length, +checked, k.length, x, y);
}
let sent = send;
function listen(e) {
  if (changing || stopped) return;
  const hit = find(e.target, e.type);
  if (!hit) return;
  if (e.type === "submit" || e.type === "contextmenu" || e.type === "click" && hit.node.localName === "a") e.preventDefault();
  const path = [hit.part];
  for (let p = hit.piece; p.up; p = p.up) path.unshift(p.slot, p.up.lists[p.slot].indexOf(p));
  const t = e.target;
  guarded(() => {
    sent(e, path, t.value === undefined ? "" : String(t.value), !!t.checked, e.key ?? "", e.clientX ?? 0, e.clientY ?? 0);
    // The state has the last word on what a field holds.
    if (t.shownValue !== undefined && t.value !== t.shownValue) t.value = t.shownValue;
    if (t.shownChecked !== undefined && t.checked !== t.shownChecked) t.checked = t.shownChecked;
  });
}
for (const name of EVENTS) host.addEventListener(name, listen);
