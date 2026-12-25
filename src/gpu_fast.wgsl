// The card's own arithmetic, wherever that is sure to be right. given[0] is 0, which the card's compiler can't
// know, so it can't join two operations into one that rounds differently.
fn mul(a: u32, b: u32) -> u32 {
    let r = bitcast<u32>(bitcast<f32>(a) * bitcast<f32>(b)) ^ given[0];
    if ((r & 0x7f800000u) - 0x00800000u >= 0x7f000000u) { return sure_mul(a, b); }
    return r;
}
fn add(a: u32, b: u32) -> u32 {
    let r = bitcast<u32>(bitcast<f32>(a) + bitcast<f32>(b)) ^ given[0];
    if ((r & 0x7f800000u) - 0x10000000u >= 0x6f800000u) { return sure_add(a, b); }
    return r;
}
