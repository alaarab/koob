pub fn run(seed: i64) -> i64 {
    let mut draw = seed;
    let mut receipts = 0;
    for shopper in 0..96 {
        let mut pool: Vec<i64> = (0..96).collect();
        let mut coins = 0;
        for _ in 0..32 {
            coins += 3;
            let mut best = None;
            let mut value = -1;
            for i in 0..5 {
                draw = draw * 48271 % 2147483647;
                let j = i + draw as usize % (pool.len() - i);
                pool.swap(i, j);
                let card = pool[i];
                let power = (card * 13 + shopper) % 31;
                if 1 + card % 6 <= coins && power > value {
                    best = Some(i);
                    value = power;
                }
            }
            if let Some(index) = best {
                let bought = pool.swap_remove(index);
                coins -= 1 + bought % 6;
                receipts = (receipts * 31 + bought * 100 + coins) & 0xffffffff;
            }
        }
    }
    receipts
}
