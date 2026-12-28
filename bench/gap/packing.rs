#[derive(PartialEq)]
struct Piece {
    kind: u32,
    x: i64,
    y: i64,
    alive: bool,
    tags: Vec<u64>,
}

fn put(bytes: &mut Vec<u8>, mut value: u64) {
    while value > 127 {
        bytes.push(value as u8 | 128);
        value >>= 7;
    }
    bytes.push(value as u8);
}

fn take(bytes: &mut impl Iterator<Item = u8>) -> u64 {
    let (mut value, mut shift) = (0, 0);
    loop {
        let byte = bytes.next().expect("a complete number");
        value |= u64::from(byte & 127) << shift;
        if byte < 128 {
            return value;
        }
        shift += 7;
    }
}

fn fold(v: i64) -> u64 {
    (v << 1 ^ v >> 63) as u64
}

fn unfold(v: u64) -> i64 {
    (v >> 1) as i64 ^ -((v & 1) as i64)
}

fn pack(pieces: &[Piece]) -> Vec<u8> {
    let mut bytes = Vec::new();
    put(&mut bytes, pieces.len() as u64);
    for p in pieces {
        put(&mut bytes, p.kind.into());
        put(&mut bytes, fold(p.x));
        put(&mut bytes, fold(p.y));
        put(&mut bytes, p.alive.into());
        put(&mut bytes, p.tags.len() as u64);
        for &t in &p.tags {
            put(&mut bytes, t);
        }
    }
    bytes
}

fn unpack(bytes: &[u8]) -> Vec<Piece> {
    let mut from = bytes.iter().copied();
    let count = take(&mut from);
    (0..count)
        .map(|_| {
            let (kind, x, y) = (take(&mut from) as u32, unfold(take(&mut from)), unfold(take(&mut from)));
            let alive = take(&mut from) == 1;
            let tags = take(&mut from);
            Piece { kind, x, y, alive, tags: (0..tags).map(|_| take(&mut from)).collect() }
        })
        .collect()
}

pub fn run(seed: i64) -> i64 {
    let mut rng = seed;
    let mut pieces: Vec<Piece> = (0..500)
        .map(|_| {
            rng = (rng * 48271) % 2147483647;
            let tags = (0..rng % 4).map(|t| (rng >> (t * 6)) as u64).collect();
            Piece {
                kind: (rng % 90) as u32,
                x: rng % 40000 - 20000,
                y: (rng >> 8) % 3000,
                alive: rng % 3 != 0,
                tags,
            }
        })
        .collect();
    let mut result = 0;
    for _ in 0..6 {
        let bytes = pack(&pieces);
        if unpack(&bytes) != pieces {
            return -1;
        }
        let sum: i64 = bytes.iter().map(|&b| i64::from(b)).sum();
        result = (result * 31 + bytes.len() as i64 + sum) % 1000000007;
        for p in &mut pieces {
            p.x += i64::from(p.kind) - 45;
        }
    }
    result
}
