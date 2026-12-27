#[path = "draws.rs"]
pub mod draws;

pub fn deal(seed: i64) -> i64 {
    let deck: Vec<i64> = (0..52).collect();
    let mut total = 0;
    for table in 0..16 {
        let cards = draws::deal((seed as u32).wrapping_add(table as u32), &deck);
        for (turn, card) in cards.into_iter().enumerate() {
            total += card * (turn as i64 + 1) * (table + 1);
        }
    }
    total
}
