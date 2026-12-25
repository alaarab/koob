// What the shader of a loop starts with. A decimal is a u32 that holds the bits of an f32, and an int is an
// i32. Cards may round a little differently, join a * b + c, or turn tiny numbers into 0, which no two of them
// have to do alike. Integers are exact everywhere, so they do what a card gets wrong. A loop whose result isn't
// certain sets the top bit of `bad`. Then nothing it did counts, and the processor does the loop.
@group(0) @binding(0) var<storage, read> given: array<u32>;
@group(0) @binding(1) var<storage, read_write> failed: atomic<u32>;
var<private> bad: i32 = 0;
var<private> rounds: u32 = 0u;
const STOP: i32 = -2147483647 - 1;
const SIGN: u32 = 0x80000000u;
const REST: u32 = 0x7fffffffu;

fn stop() { bad = STOP; }
fn stop_if(c: bool) { bad |= select(0, STOP, c); }

// ---- Ints ----

fn int_add(a: i32, b: i32) -> i32 { let r = a + b; bad |= (a ^ r) & (b ^ r); return r; }
fn int_sub(a: i32, b: i32) -> i32 { let r = a - b; bad |= (a ^ b) & (a ^ r); return r; }
fn int_mul(a: i32, b: i32) -> i32 { stop_if(abs(f32(a) * f32(b)) > 2147000000.0); return a * b; }
fn int_div(a: i32, b: i32) -> i32 {
    if (b == 0 || b == -1 && a == STOP) { stop(); return 0; }
    return a / b;
}
fn int_rem(a: i32, b: i32) -> i32 {
    if (b == 0 || b == -1) { stop_if(b == 0); return 0; }
    return a - a / b * b;
}
fn int_left(a: i32, n: i32) -> i32 {
    if (n > 31) { stop_if(a != 0); return 0; }
    let r = a << u32(n);
    stop_if((r >> u32(n)) != a);
    return r;
}
fn int_right(a: i32, n: i32) -> i32 { return a >> u32(min(n, 31)); }
fn wide(low: u32, high: u32) -> i32 { let r = i32(low); stop_if(i32(high) != (r >> 31u)); return r; }
fn item(i: i32, len: u32, size: u32) -> u32 {
    if (u32(i) >= len) { stop(); return 0u; }
    return u32(i) * size;
}

// ---- Decimals, with integers only ----

// m has 24 bits, `rest` is what comes after them, and e is the exponent as it is stored.
fn pack(sign: u32, e: i32, m: u32, rest: u32) -> u32 {
    if (e <= 0) {
        let by = u32(1 - e);
        if (by > 25u) { return sign; }
        let low = m & ((1u << by) - 1u);
        let half = 1u << (by - 1u);
        let r = m >> by;
        return sign | (r + select(0u, 1u, low > half || low == half && (rest != 0u || (r & 1u) == 1u)));
    }
    let up = select(0u, 1u, rest > SIGN || rest == SIGN && (m & 1u) == 1u);
    if (e >= 255) { stop(); return 0u; }
    let r = (u32(e - 1) << 23u) + m + up;
    stop_if(r >= 0x7f800000u);
    return sign | r;
}
fn exponent(a: u32) -> i32 { return i32((a >> 23u) & 255u); }
// The digits with the first at bit 23, and the exponent that goes with them. Not for 0.
fn digits(a: u32) -> vec2<i32> {
    let e = exponent(a);
    let m = a & 0x7fffffu;
    if (e != 0) { return vec2(i32(m | 0x800000u), e); }
    let by = countLeadingZeros(m) - 8u;
    return vec2(i32(m << by), 1 - i32(by));
}
fn odd(a: u32) -> bool { return (a & 0x7f800000u) == 0x7f800000u; }
fn sure_mul(a: u32, b: u32) -> u32 {
    let sign = (a ^ b) & SIGN;
    if (odd(a) || odd(b)) { stop(); return 0u; }
    if ((a & REST) == 0u || (b & REST) == 0u) { return sign; }
    let x = digits(a);
    let y = digits(b);
    let al = u32(x.x) & 0xfffu;
    let ah = u32(x.x) >> 12u;
    let bl = u32(y.x) & 0xfffu;
    let bh = u32(y.x) >> 12u;
    let middle = al * bh + ah * bl;
    let t = al * bl + ((middle & 0xfffu) << 12u);
    let high = ah * bh + (middle >> 12u) + (t >> 24u);
    let low = t << 8u;
    if (high >= 0x800000u) { return pack(sign, x.y + y.y - 126, high, low); }
    return pack(sign, x.y + y.y - 127, high << 1u | low >> 31u, low << 1u);
}
fn sure_add(a: u32, b: u32) -> u32 {
    if (odd(a) || odd(b)) { stop(); return 0u; }
    if ((a & REST) == 0u) { return select(b, a & b, (b & REST) == 0u); }
    if ((b & REST) == 0u) { return a; }
    let swap = (a & REST) < (b & REST);
    let x = select(a, b, swap);
    let y = select(b, a, swap);
    let ex = max(exponent(x), 1);
    let ey = max(exponent(y), 1);
    let mx = ((x & 0x7fffffu) | select(0u, 0x800000u, exponent(x) != 0)) << 6u;
    var my = ((y & 0x7fffffu) | select(0u, 0x800000u, exponent(y) != 0)) << 6u;
    let by = u32(min(ex - ey, 31));
    my = my >> by | select(0u, 1u, (my & ((1u << by) - 1u)) != 0u);
    let m = select(mx - my, mx + my, ((x ^ y) & SIGN) == 0u);
    if (m == 0u) { return 0u; }
    let zeros = countLeadingZeros(m);
    let all = m << zeros;
    return pack(x & SIGN, ex + 2 - i32(zeros), all >> 8u, all << 24u);
}
// The card's own division only gives a first guess, and what is left over says how to correct it.
fn div(a: u32, b: u32) -> u32 {
    let sign = (a ^ b) & SIGN;
    if (odd(a) || odd(b) || (b & REST) == 0u) { stop(); return 0u; }
    if ((a & REST) == 0u) { return sign; }
    let x = digits(a);
    let y = digits(b);
    let less = x.x < y.x;
    let ma = select(x.x, x.x * 2, less);
    let e = x.y - y.y + select(127, 126, less);
    var q = i32(f32(ma) / f32(y.x) * 8388608.0);
    var left = i32((u32(ma) << 23u) - u32(q) * u32(y.x));
    for (var k = 0; k < 8 && left < 0; k++) { q--; left += y.x; }
    for (var k = 0; k < 8 && left >= y.x; k++) { q++; left -= y.x; }
    stop_if(left < 0 || left >= y.x);
    let twice = left * 2;
    return pack(sign, e, u32(q), select(select(select(0xc0000000u, SIGN, twice == y.x), 1u, twice < y.x), 0u, left == 0));
}
fn root(a: u32) -> u32 {
    if ((a & REST) == 0u) { return a; }
    if (odd(a) || a >= SIGN) { stop(); return 0u; }
    let x = digits(a);
    let even = (x.y & 1) == 0;
    let m = select(x.x, x.x * 2, even);
    let p = select(x.y, x.y - 1, even) - 150;
    var q = i32(sqrt(f32(m)) * 2896.3093757);
    var left = i32((u32(m) << 23u) - u32(q) * u32(q));
    for (var k = 0; k < 16 && left < 0; k++) { q--; left += 2 * q + 1; }
    for (var k = 0; k < 16 && left > 2 * q; k++) { left -= 2 * q + 1; q++; }
    stop_if(left < 0 || left > 2 * q);
    return pack(0u, (p - 23) / 2 + 150, u32(q), select(select(1u, 0xc0000000u, left > q), 0u, left == 0));
}
fn round_down(a: u32) -> u32 {
    let e = exponent(a);
    if (e >= 150) { return a; }
    if (e < 127) { return select(a & SIGN, 0xbf800000u, a > SIGN); }
    let one = 1u << u32(150 - e);
    if ((a & (one - 1u)) == 0u) { return a; }
    return (a & ~(one - 1u)) + select(0u, one, a >= SIGN);
}
fn round_up(a: u32) -> u32 { return round_down(a ^ SIGN) ^ SIGN; }
fn to_int(a: u32) -> i32 {
    let e = exponent(a);
    if (e < 127) { return 0; }
    if (e >= 158) { stop(); return 0; }
    let m = i32((a & 0x7fffffu) | 0x800000u);
    let r = select(m >> u32(max(150 - e, 0)), m << u32(max(e - 150, 0)), e > 150);
    return select(r, -r, a >= SIGN);
}
fn from_int(n: i32) -> u32 {
    if (n == 0) { return 0u; }
    let a = select(u32(n), 0u - u32(n), n < 0);
    let zeros = countLeadingZeros(a);
    let m = a << zeros;
    return pack(u32(n) & SIGN, 158 - i32(zeros), m >> 8u, m << 24u);
}
// Puts decimals in order. Both zeros are the same.
fn key(a: u32) -> i32 { let m = i32(a & REST); return select(m, -m, a >= SIGN); }
fn part(a: u32) -> u32 { stop_if(odd(a)); return a; }

// ---- Chance ----

fn mul_wide(a: vec2<u32>, b: vec2<u32>) -> vec2<u32> {
    let al = a.x & 0xffffu;
    let ah = a.x >> 16u;
    let bl = b.x & 0xffffu;
    let bh = b.x >> 16u;
    let t = ah * bl + ((al * bl) >> 16u);
    let u = al * bh + (t & 0xffffu);
    return vec2(a.x * b.x, ah * bh + (t >> 16u) + (u >> 16u) + a.x * b.y + a.y * b.x);
}
fn mix_wide(a: vec2<u32>, by: u32) -> vec2<u32> {
    return a ^ vec2(a.x >> by | a.y << (32u - by), a.y >> by);
}
fn noise(n: i32) -> u32 {
    let low = u32(n) + 0x7f4a7c15u;
    var z = vec2(low, u32(n >> 31u) + 0x9e3779b9u + select(0u, 1u, low < 0x7f4a7c15u));
    z = mul_wide(mix_wide(z, 30u), vec2(0x1ce4e5b9u, 0xbf58476du));
    z = mul_wide(mix_wide(z, 27u), vec2(0x133111ebu, 0x94d049bbu));
    let k = mix_wide(z, 31u).y >> 8u;
    return select(from_int(i32(k)) - (24u << 23u), 0u, k == 0u);
}

// ---- Decimals ----
