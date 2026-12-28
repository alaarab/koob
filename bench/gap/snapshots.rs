#[derive(Clone, Copy)]
struct Unit {
    x: i64,
    y: i64,
    hp: i64,
}

// Match rt_hash_int and hash the list length followed by fields in declaration order.
fn mix(h: u64, value: u64) -> u64 {
    let z = (h ^ value).wrapping_add(0x9e3779b97f4a7c15);
    let z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}

fn digest_units(units: &[Unit]) -> u64 {
    let mut h = mix(0, units.len() as u64);
    for u in units {
        h = mix(h, u.x as u64);
        h = mix(h, u.y as u64);
        h = mix(h, u.hp as u64);
    }
    h
}

pub fn run(seed: i64) -> i64 {
    let mut units: Vec<_> = (0..256)
        .map(|i| Unit {
            x: (i * 17 + seed) & 1023,
            y: (i * 37 + seed) & 1023,
            hp: 100,
        })
        .collect();
    let mut history = Vec::with_capacity(8);
    let mut digest = 0;
    for tick in 0..64 {
        if tick < 8 {
            history.push(units.clone());
        } else {
            history[tick % 8].clone_from(&units);
        }
        for u in &mut units {
            u.x = (u.x + 1 + (u.y & 3)) & 1023;
            u.y = (u.y + (u.x & 7)) & 1023;
            if u.x < 128 {
                u.hp -= 1;
            }
        }
        digest ^= digest_units(&units);
    }
    ((digest ^ digest_units(&history[seed as usize % 8])) & 0x7fffffff) as i64
}
