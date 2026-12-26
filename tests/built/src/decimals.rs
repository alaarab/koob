// The exact middle and a little to either side, including the steps to zero and infinity.
use koob::Script;

pub fn check(s: Script) -> Result<(), String> {
    let read = s.quick::<String, f64>("decimal")?;
    let mut seed = 7451u64;
    let edges = [0, 1, 0x7fffff, 0x800000, 0x3f800000, 0x7f7fffff];
    for i in 0..34_000 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let bits = edges.get(i).copied().unwrap_or((seed >> 32) as u32 % 0x7f800000);
        let lo = f32::from_bits(bits) as f64;
        let hi = if bits == 0x7f7fffff { 2f64.powi(128) } else { f32::from_bits(bits + 1) as f64 };
        let mid = (lo + hi) / 2.0;
        // Each middle is a multiple of 2^-150, so 150 places after the point are enough.
        let digits = format!("{mid:.150}").replace('.', "");
        let n = digits.trim_end_matches('0');
        let exp = digits.len() as i32 - n.len() as i32 - 150;
        let sign = if seed & 1 == 0 { "-" } else { "+" };
        let (head, last) = n.split_at(n.len() - 1);
        let down = last.parse::<u8>().unwrap() - 1;
        for text in [
            format!("{sign}{n}e{exp}"),
            format!("{sign}{head}{down}.99999999999999999999E{exp:+}"),
            format!("{sign}{n}.00000000000000000001e{exp}"),
        ] {
            let want = text.parse::<f32>().unwrap() as f64;
            let got = read.call(text.clone())?;
            if got.to_bits() != want.to_bits() {
                return Err(format!("{text} gave {got}, expected {want}"));
            }
        }
    }
    s.call("start", [])?;
    Ok(())
}
