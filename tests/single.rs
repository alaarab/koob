//! With `const FLOAT_BITS = 32;`, arithmetic gives the same bits as f32 in Rust.
use koob::{Script, NAME};

const CODE: &str = "const FLOAT_BITS = 32
function mix(a: number, b: number, c: number, n: int): number[] {
  let x = a * b + c
  x -= a / b
  return [x, a + b, a - c, b * c, c / a, Math.sqrt(Math.abs(x)), n * a, -b, (a + b) * 0.1 + n, Math.max(a, b), Math.min(b, c)]
}";

#[test]
fn same_bits_as_rust() {
    let file = std::env::temp_dir().join(format!("single-{}.{NAME}", std::process::id()));
    std::fs::write(&file, CODE).unwrap();
    let s = Script::load(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    let mut seed = 1u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for i in 0..60_000 {
        // Any bits at all, or numbers of an everyday size.
        let mut f = || if i % 2 == 0 { f32::from_bits(next() as u32) } else { (next() as i32) as f32 / 3e6 };
        let (a, b, c) = (f(), f(), f());
        let n = next() as i64 >> (next() % 60);
        let mut x = a * b + c;
        x -= a / b;
        let want = [
            x, a + b, a - c, b * c, c / a, x.abs().sqrt(), n as f32 * a, -b, (a + b) * 0.1 + n as f32,
            if a > b { a } else { b }, if b < c { b } else { c },
        ];
        let got = s.call("mix", [a.into(), b.into(), c.into(), n.into()]).unwrap();
        for (k, w) in want.iter().enumerate() {
            let g = got.get(&k.to_string()).unwrap().float();
            // Which side `max` picks when one is NaN, and NaN's own bits, aren't promised.
            if k >= 9 && (a.is_nan() || b.is_nan() || c.is_nan()) || a == b || b == c {
                continue;
            }
            assert!(g as f32 as f64 == g || g.is_nan(), "{g} isn't an f32");
            assert!((g as f32).to_bits() == w.to_bits() || g.is_nan() && w.is_nan(), "{k}: {g:?} {w:?} from {a:?} {b:?} {c:?} {n}");
        }
    }
}

/// Live code has a shorter way for a limit that is a constant, and for a Float that becomes an Int.
#[test]
fn limits_by_a_constant_and_whole_numbers() {
    let limits = ["0.0", "-0.0", "1.0", "-2.5", "0.0 / 0.0", "1.0 / 0.0", "-1.0 / 0.0"];
    let known = [0.0, -0.0, 1.0, -2.5, f64::NAN, f64::INFINITY, f64::NEG_INFINITY];
    for bits in [32, 64] {
        let each = |f: &str| limits.map(|k| format!("Math.{f}(x, {k}), Math.{f}({k}, x)")).join(", ");
        let code = format!("const FLOAT_BITS = {bits}
            function limits(x: number): number[] {{ return [{}, {}] }}
            function whole(x: number): int[] {{ return [int(x), Math.floor(x), Math.ceil(x), Math.trunc(x)] }}", each("min"), each("max"));
        let file = std::env::temp_dir().join(format!("limits-{bits}-{}.{NAME}", std::process::id()));
        std::fs::write(&file, code).unwrap();
        let s = Script::load(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        for x in [0.0, -0.0, 1.0, 1.5, -1.5, -2.5, -3.0, 0.4999, 16777216.0, 1e10, 9.3e18, -9.3e18, 1e30, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let x = if bits == 32 { x as f32 as f64 } else { x };
            let got = s.call("limits", [x.into()]).unwrap();
            for (i, min) in [true, false].into_iter().enumerate() {
                for (j, k) in known.into_iter().enumerate() {
                    let want = if x.is_nan() || k.is_nan() { f64::NAN }
                        else if x == k { if x.is_sign_negative() == min { x } else { k } }
                        else if (x < k) == min { x } else { k };
                    for side in 0..2 {
                        let g = got.get(&(i * 14 + j * 2 + side).to_string()).unwrap().float();
                        assert!(g.to_bits() == want.to_bits() || g.is_nan() && want.is_nan(), "{bits} bits, min {min}: {x:?} and {k:?} gave {g:?}");
                    }
                }
            }
            let got = s.call("whole", [x.into()]).unwrap();
            for (k, want) in [x, x.floor(), x.ceil(), x.trunc()].into_iter().enumerate() {
                assert_eq!(got.get(&k.to_string()).unwrap().int(), want as i64, "{bits} bits, {k}: {x:?}");
            }
        }
    }
}
