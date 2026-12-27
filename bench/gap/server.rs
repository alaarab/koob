struct Client {
    id: i64,
    x: i64,
    y: i64,
    ack: i64,
}

pub fn run(seed: i64) -> i64 {
    let mut draw = seed;
    let mut clients: Vec<_> = (0..200)
        .map(|id| {
            draw = draw * 48271 % 2147483647;
            Client {
                id,
                x: draw & 1023,
                y: (draw >> 10) & 1023,
                ack: draw >> 20,
            }
        })
        .collect();
    for c in &mut clients {
        draw = draw * 48271 % 2147483647;
        c.x = (c.x + draw % 9 - 4).clamp(0, 1023);
        c.y = (c.y + (draw >> 8) % 9 - 4).clamp(0, 1023);
        c.ack += 1;
    }
    let mut result = 0;
    for receiver in &clients {
        let mut packet = vec![receiver.ack];
        for c in &clients {
            let dx = c.x - receiver.x;
            let dy = c.y - receiver.y;
            if c.id != receiver.id && dx * dx + dy * dy <= 192 * 192 {
                packet.push((c.id << 20) | (c.x << 10) | c.y);
            }
        }
        for word in packet {
            result = (result * 31 + word) & 0xffffffff;
        }
    }
    result
}
