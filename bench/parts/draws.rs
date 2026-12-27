struct Bag<T> {
    state: u32,
    items: Vec<T>,
}

impl<T> Bag<T> {
    fn next_word(&mut self) -> u32 {
        self.state = self.state.wrapping_add(0x9e3779b9);
        let x = (self.state ^ (self.state >> 16)).wrapping_mul(0x85ebca6b);
        let x = (x ^ (x >> 13)).wrapping_mul(0xc2b2ae35);
        x ^ (x >> 16)
    }

    fn draw(&mut self) -> Option<T> {
        let size = self.items.len() as u64;
        if size == 0 {
            return None;
        }
        let range = 1_u64 << 32;
        assert!(size <= range);
        let limit = range - range % size;
        loop {
            let word = self.next_word() as u64;
            if word < limit {
                return Some(self.items.swap_remove((word % size) as usize));
            }
        }
    }
}

pub fn draws(seed: i64) -> i64 {
    let deck: Vec<i64> = (0..52).collect();
    let mut total = 0;
    for table in 0..16 {
        let mut cards = Bag {
            state: (seed as u32).wrapping_add(table as u32),
            items: deck.clone(),
        };
        for turn in 1..=52 {
            let card = cards.draw().unwrap_or(-1);
            total += card * turn * (table + 1);
        }
    }
    total
}
