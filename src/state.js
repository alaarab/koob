// Saved state in a standalone page. The compiler supplies the same header
// as Value::save, followed by private layout information for this module.
// Only that trusted layout can supply slot offsets and list descriptors.
const koobState = (() => {
  const max = 64 << 20, utf8 = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
  const check = ok => { if (!ok) throw Error("this saved value is damaged"); };
  const limit = ok => { if (!ok) throw Error("this state is too large"); };
  const memory = () => new DataView(wasm.memory.buffer);
  const length = p => memory().getUint32(p + 8, true);
  function sum(data) {
    let h = 0xcbf29ce484222325n;
    for (const b of data) h = BigInt.asUintN(64, (h ^ BigInt(b)) * 0x100000001b3n);
    return h;
  }
  const space = n => Math.min(max, (1 << 20) + n * 256);
  const block = (n, row) => n ? 2 ** Math.ceil(Math.log2(32 + n * Math.max(1, row.cells.length * 8))) : 0;
  function reader(data, local) {
    let pos = 0, room = local ? max : space(data.length + 8);
    const spend = cost => limit((room -= cost) >= 0);
    function take(n) {
      check(n <= data.length - pos);
      pos += n;
      return data.subarray(pos - n, pos);
    }
    function word() {
      let x = 0n;
      for (let i = 0; i < 10; i++) {
        const b = data[pos++];
        check(b !== undefined && (!i || b !== 0) && (i < 9 || b <= 1));
        x |= BigInt(b & 127) << BigInt(7 * i);
        if (b < 128) return x;
      }
    }
    const number = () => Number(word());
    const flag = () => { const b = data[pos++]; check(b < 2); return b; };
    const count = () => { const n = number(); check(n <= data.length - pos); return n; };
    const text = () => take(count());
    const name = () => utf8.decode(text());
    function many(f) {
      const n = count();
      spend(n * 256);
      return Array.from({ length: n }, f);
    }
    function named(f) {
      const seen = new Set();
      return many(() => {
        const key = name();
        check(!seen.has(key));
        seen.add(key);
        return { name: key, ...f() };
      });
    }
    check(utf8.decode(take(5)) === "state");
    if (data[pos++] !== 2) throw Error("this value was saved in another format");
    const single = flag(), size = count();
    spend(size * 1024);
    const type = () => { const t = number(); check(t < size + 4); return t; };
    const types = [0, 1, 2, 3].map(kind => ({ kind }));
    for (let i = 0; i < size; i++) {
      const kind = number() + 4;
      if (kind === 4) types.push({ kind, name: name(), fields: named(() => ({ type: type() })) });
      else if (kind === 5) types.push({ kind, name: name(), cases: named(() => ({ args: many(() => ({ type: type(), box: flag() })) })) });
      else if (kind === 6) types.push({ kind, items: [type()] });
      else if (kind === 7) types.push({ kind, items: [type(), type()] });
      else check(false);
    }
    const header = data.subarray(0, pos);
    const tableCost = max - room;
    if (local) {
      if (!size) throw Error("save a struct, enum, list or map");
      let id = 0;
      for (const t of types) {
        for (const f of t.fields ?? []) f.at = number();
        for (const c of t.cases ?? []) for (const f of c.args) f.at = number();
        if (t.items) t.layout = t.items.map(() => ({
          id: id++, step: number(), cells: many(() => [number(), number()])
        }));
      }
    }
    return { header, single, types, tableCost, take, word, flag, number, count, text, spend, done: () => pos === data.length };
  }
  const schema = () => reader(bytes(wasm.state_info(), wasm.state_size()).slice(), true);
  // A root uses eight bytes per slot. List items have their own packed layout.
  const cell = (layout, slot) => layout ? layout.cells[slot] : [slot * 8, 8];
  function integer(p, slot, layout, put) {
    const [at, size] = cell(layout, slot), v = memory();
    if (put === undefined) return size === 1 ? BigInt(v.getUint8(p + at)) : v.getBigInt64(p + at, true);
    if (size === 1) v.setUint8(p + at, Number(put));
    else v.setBigInt64(p + at, BigInt(put), true);
  }
  function decimal(p, slot, layout, put) {
    const [at, size] = cell(layout, slot), v = memory();
    if (put === undefined) return size === 4 ? v.getFloat32(p + at, true) : v.getFloat64(p + at, true);
    if (size === 4) v.setFloat32(p + at, put, true);
    else v.setFloat64(p + at, put, true);
  }
  const pointer = (p, slot, layout) => Number(integer(p, slot, layout));
  function save() {
    const { header, types, single, tableCost } = schema();
    let cost = tableCost;
    let out = new Uint8Array(1024), used = 0;
    function add(n) {
      limit(used + n <= max);
      if (used + n > out.length) {
        const next = new Uint8Array(Math.min(max, Math.max(out.length * 2, used + n)));
        next.set(out);
        out = next;
      }
      used += n;
      return used - n;
    }
    function append(data) { const at = add(data.length); out.set(data, at); }
    function byte(x) { const at = add(1); out[at] = x; }
    function word(x) {
      for (x = BigInt(x); x >= 128n; x >>= 7n) byte(Number(x & 127n) | 128);
      byte(Number(x));
    }
    function write(id, p, slot, layout, depth) {
      limit(depth <= 500);
      const t = types[id];
      if (id === 0) {
        const x = integer(p, slot, layout);
        word((x << 1n) ^ (x >> 63n));
      } else if (id === 1) {
        const x = decimal(p, slot, layout), at = add(single ? 4 : 8);
        if (single) new DataView(out.buffer).setFloat32(at, x, true);
        else new DataView(out.buffer).setFloat64(at, x, true);
      } else if (id === 2) byte(Number(integer(p, slot, layout)));
      else if (id === 3) {
        const s = pointer(p, slot, layout), n = length(s);
        cost += 64 + n * 2;
        word(n);
        append(bytes(s + 32, n));
      } else if (t.fields) {
        if (!t.fields.length) byte(0);
        for (const f of t.fields) write(f.type, p, slot + f.at, layout, depth + 1);
      } else if (t.cases) {
        const i = Number(integer(p, slot, layout));
        word(i);
        for (const f of t.cases[i].args) write(f.type, p, slot + f.at, layout, depth + 1);
      } else {
        const n = length(pointer(p, slot, layout));
        word(n);
        if (t.kind === 7) cost += n * Math.max(64, 8 * (1 + t.layout[0].cells.length + t.layout[1].cells.length));
        t.items.forEach((item, k) => {
          const start = pointer(p, slot + k, layout) + 32, row = t.layout[k];
          cost += block(n, row);
          limit(cost <= max);
          for (let i = 0; i < n; i++) write(item, start + i * row.step, 0, row, depth + 1);
        });
      }
    }
    append(header);
    write(4, wasm.state_begin(0), 0, null, 0);
    const end = add(8);
    limit(cost <= space(used));
    new DataView(out.buffer).setBigUint64(end, sum(out.subarray(0, end)), true);
    return out.slice(0, used);
  }
  function restore(input) {
    check(input instanceof Uint8Array && input.length >= 16);
    limit(input.length <= max);
    const file = new Uint8Array(input), data = file.subarray(0, file.length - 8);
    check(sum(data) === new DataView(file.buffer).getBigUint64(data.length, true));
    const src = reader(data, false), old = src.types, { types, single } = schema();
    const changes = new Set();
    function note(s) { if (changes.size < 64) changes.add(s); }
    function same(a, b) {
      if (b === undefined || !old[a]) return false;
      const x = old[a], y = types[b];
      return x.kind === y.kind && x.name === y.name && (!x.items || x.items.every((t, i) => same(t, y.items[i])));
    }
    if (!same(4, 4)) throw Error("the saved type does not match this program");
    // Resolve the old names once. Cycles stop at an already planned pair.
    const plans = new Map(), todo = [];
    function plan(a, b) {
      if (!same(a, b)) b = undefined;
      const key = a + "/" + b;
      if (!plans.has(key)) {
        const pair = { from: old[a], to: types[b] };
        plans.set(key, pair);
        todo.push(pair);
      }
      return plans.get(key);
    }
    const root = plan(4, 4);
    for (const pair of todo) {
      const { from, to } = pair;
      if (from.fields) pair.fields = from.fields.map(f => {
        const dest = to?.fields.find(g => g.name === f.name);
        const part = plan(f.type, dest?.type);
        if (to && !part.to) note("field " + to.name + "." + f.name.slice(0, 128) + (dest ? " changed type" : " was removed or renamed"));
        return { part, at: dest?.at };
      });
      if (from.cases) pair.cases = from.cases.map(c => {
        const i = to?.cases.findIndex(d => d.name === c.name) ?? -1;
        if (to && i < 0) note("case " + to.name + "." + c.name.slice(0, 128) + " was removed or renamed");
        const args = c.args.map((f, k) => {
          const dest = to?.cases[i]?.args[k];
          const part = plan(f.type, dest?.box === f.box ? dest.type : undefined);
          if (i >= 0 && !part.to) note("case " + to.name + "." + c.name.slice(0, 128) + " changed arguments");
          return { part, at: dest?.at };
        });
        return { i, args };
      });
      if (from.items) pair.items = from.items.map((x, k) => plan(x, to?.items[k]));
    }
    // Inline defaults are zero, false, empty text or empty lists. A required
    // recursive child is the exception. Its box must contain exactly one item.
    function complete(t, p, slot, layout) {
      const fields = t.fields ?? t.cases?.[Number(integer(p, slot, layout))].args;
      for (const f of fields ?? []) {
        if (f.box) check(length(pointer(p, slot + f.at, layout)) === 1);
        else complete(types[f.type], p, slot + f.at, layout);
      }
    }
    function list(row, n, p, slot, layout) {
      src.spend(block(n, row));
      const at = wasm.state_list(row.id, n) >>> 0;
      integer(p, slot, layout, at);
      return at + 32;
    }
    function read(pair, p, slot, layout, depth) {
      check(depth <= 500);
      const { from, to } = pair;
      if (!to) p = 0;
      switch (from.kind) {
        case 0: {
          const n = src.word(), x = (n >> 1n) ^ -(n & 1n);
          if (p) integer(p, slot, layout, x);
          return x;
        }
        case 1: {
          const at = src.take(src.single ? 4 : 8).byteOffset;
          const v = new DataView(file.buffer), x = src.single ? v.getFloat32(at, true) : v.getFloat64(at, true);
          if (p) decimal(p, slot, layout, single ? Math.fround(x) : x);
          return;
        }
        case 2: {
          const x = src.flag();
          if (p) integer(p, slot, layout, x);
          return;
        }
        case 3: {
          const b = src.text();
          utf8.decode(b);
          if (p && b.length) {
            src.spend(64 + b.length * 2);
            const s = wasm.state_text(b.length) >>> 0;
            integer(p, slot, layout, s);
            bytes(s + 32, b.length).set(b);
          }
          return b;
        }
        case 4:
          if (!pair.fields.length) check(src.flag() === 0);
          for (const f of pair.fields) read(f.part, p, slot + f.at, layout, depth + 1);
          return;
        case 5: {
          const c = pair.cases[src.number()];
          check(c);
          if (c.i < 0) p = 0;
          if (p) integer(p, slot, layout, c.i);
          for (const f of c.args) read(f.part, p, slot + f.at, layout, depth + 1);
          return;
        }
      }
      const n = src.count();
      if (!p) {
        for (const item of pair.items) for (let i = 0; i < n; i++) read(item, 0, 0, null, depth + 1);
        return;
      }
      let order, kept = n;
      if (from.kind === 7) {
        const key = pair.items[0], row = to.layout[0];
        if (key.cases) {
          // Enum keys can move or disappear. Read them before allocating
          // the two columns, and put each value at its key's new position.
          check(n <= key.cases.length && key.cases.every(c => !c.args.length));
          src.spend(n * 64);
          order = new Int32Array(n).fill(-1);
          const indices = [];
          let last = -1;
          for (let i = 0; i < n; i++) {
            const tag = src.number();
            check(tag > last && tag < key.cases.length);
            last = tag;
            const now = key.cases[tag].i;
            if (now >= 0) indices.push([now, i]);
          }
          indices.sort((a, b) => a[0] - b[0]);
          kept = indices.length;
          const start = list(row, kept, p, slot, layout);
          indices.forEach(([tag, i], j) => {
            integer(start + j * row.step, 0, row, tag);
            order[i] = j;
          });
        } else {
          const start = list(row, n, p, slot, layout);
          let prev;
          for (let i = 0; i < n; i++) {
            const x = read(key, start + i * row.step, 0, row, depth + 1);
            if (i && key.from.kind === 3) {
              let k = 0;
              while (k < prev.length && prev[k] === x[k]) k++;
              check(k === prev.length ? k < x.length : prev[k] < x[k]);
            } else if (i) check(prev < x);
            prev = x;
          }
        }
      }
      const k = pair.items.length - 1, item = pair.items[k], row = to.layout[k];
      const start = list(row, kept, p, slot + k, layout);
      for (let i = 0; i < n; i++) {
        const j = order ? order[i] : i, at = j < 0 ? 0 : start + j * row.step;
        read(item, at, 0, row, depth + 1);
        if (at) complete(item.to, at, 0, row);
      }
    }
    const at = wasm.state_begin(1);
    try {
      read(root, at, 0, null, 0);
      check(src.done());
      complete(root.to, at, 0, null);
    } catch (e) {
      wasm.state_end(0);
      throw e;
    }
    wasm.state_end(1);
    return [...changes];
  }
  return { save, restore };
})();
