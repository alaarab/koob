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

    fn index(&mut self, size: usize) -> usize {
        let size = size as u64;
        let range = 1_u64 << 32;
        assert!(size <= range);
        loop {
            let word = self.next_word() as u64;
            let index = word % size;
            if word - index <= range - size {
                return index as usize;
            }
        }
    }

    fn draw(&mut self) -> Option<T> {
        if self.items.is_empty() {
            return None;
        }
        let i = self.index(self.items.len());
        Some(self.items.swap_remove(i))
    }
}

pub fn deal<T: Copy>(seed: u32, deck: &[T]) -> Vec<T> {
    let mut bag = Bag {
        state: seed,
        items: deck.to_vec(),
    };
    (1..=deck.len())
        .rev()
        .map(|left| {
            let i = bag.index(left);
            let pick = bag.items[i];
            bag.items[i] = bag.items[left - 1];
            pick
        })
        .collect()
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
