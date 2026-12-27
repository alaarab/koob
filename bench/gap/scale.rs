fn run(seed: i64) -> i64 {
    let n = 4096 + seed % 7;
    let mut light: Vec<_> = (0..n).map(|i| ((seed + i * 37) % 256) as f64 / 256.0).collect();
    for tick in 0..192 {
        let glow = ((seed + tick) % 32) as f64 / 2048.0;
        for x in &mut light {
            *x = *x * 0.984375 + glow;
        }
    }
    light.iter().map(|x| (x * 1048576.0) as i64).sum()
}
