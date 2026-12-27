// What compiled code calls in a browser, for games and pages.
let audio, muted = false;
const bytes = (p, n) => new Uint8Array(wasm.memory.buffer, p, n);
// Without `ignoreBOM`, a U+FEFF at the start would be left out.
const read = (p, n) => new TextDecoder("utf-8", { ignoreBOM: true }).decode(bytes(p, n).slice());
const REASONS = { 1: "this expectation is false", 2: "integer overflow, or division by zero", 6: "ran out of memory", 7: "this string isn't a whole number", 8: "files can't be used in a browser", 9: "there is no such key in the map", 11: "this string isn't a number" };
// The shortest digits that give the same 32-bit number.
function shorten(x) {
  if (!Number.isFinite(x)) return x;
  const all = x.toExponential(100).replace("-", "").replace(".", "");
  // Nine significant digits suffice to round-trip a finite 32-bit number.
  for (let n = 0; n <= 8; n++) {
    let near = x.toExponential(n);
    // The executable rounds a tie to the even digit, and JavaScript rounds it up.
    if (/[13579]e/.test(near) && /^50*e/.test(all.slice(n + 1))) near = near.replace(/\d(?=e)/, d => d - 1);
    // Right above a power of two, the next digits can work where the nearest ones don't.
    const up = near.replace(/[0-8](?=e)/, d => +d + 1);
    for (const s of [near, up]) {
      const y = +s, f = Math.fround(y), other = 2 * y - f;
      // If y is a middle, compare the digits exactly. Every middle times 2^150 is an integer.
      if (y !== f && Number.isFinite(f) && Math.fround(other) === other) {
        const [digits, e] = s.split("e"), power = BigInt(+e - n);
        const a = BigInt(digits.replace(".", "")) << 150n, b = BigInt(y * 2 ** 150);
        const diff = power < 0n ? a - b * 10n ** -power : a * 10n ** power - b;
        if ((diff < 0n ? Math.min(f, other) : diff > 0n ? Math.max(f, other) : f) === x) return y;
      } else if (f === x) return y;
    }
  }
  return x;
}
const env = {
  fail(code, loc, a, b) {
    const at = LOCS[loc], why = code === 13 ? `there is no item ${a} in an array of ${b}` : code === 3 ? `there is no item ${a} in a list or string of ${b}` : REASONS[code] || "unknown failure";
    throw new Error((at ? `${FILES[at[0]]}:${at[1]}: ` : "") + why);
  },
  float_text(x, out, single) {
    const b = new TextEncoder().encode(String(single ? shorten(x) : x));
    bytes(out, b.length).set(b);
    return b.length;
  },
  parse_float: (p, n) => Number(read(p, n)),
  now: () => Date.now(),
  random: () => Math.random(),
  print: (p, n) => console.log(read(p, n)),
  tone(from, to, seconds, volume) {
    if (!audio || audio.state !== "running" || muted) return;
    const t = audio.currentTime, o = audio.createOscillator(), v = audio.createGain();
    o.type = "triangle";
    o.frequency.setValueAtTime(Math.max(from, 1), t);
    o.frequency.exponentialRampToValueAtTime(Math.max(to, 1), t + seconds);
    v.gain.setValueAtTime(Math.min(Math.max(volume, 0), 1) * 0.4, t);
    v.gain.exponentialRampToValueAtTime(0.0001, t + seconds);
    o.connect(v).connect(audio.destination);
    o.start(t);
    o.stop(t + seconds);
  },
};
