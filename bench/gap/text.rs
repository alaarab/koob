pub fn run(seed: i64) -> i64 {
    use std::fmt::Write;

    let mut log = String::new();
    let mut draw = seed;
    for tick in 0..2048 {
        draw = draw * 48271 % 2147483647;
        let source = draw % 250;
        let target = 250 + (draw >> 8) % 250;
        let damage = 1 + (draw >> 16) % 100;
        writeln!(log, "[{tick}] #{source} hit #{target} for {damage}").unwrap();
    }
    log.bytes().fold(0, |result, byte| {
        (result * 31 + i64::from(byte)) & 0xffffffff
    })
}
