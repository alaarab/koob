struct Card {
    suit: i64,
    points: i64,
}

fn best(cards: &[Card], taken: i64, suit: i64, depth: i64, mut alpha: i64, beta: i64) -> i64 {
    if depth == 0 {
        return 0;
    }
    let mut score = -1000;
    for (i, card) in cards.iter().enumerate() {
        let bit = 1 << i;
        if taken & bit != 0 {
            continue;
        }
        let gain = if card.suit == suit { 2 * card.points } else { card.points };
        let reply = best(cards, taken | bit, card.suit, depth - 1, gain - beta, gain - alpha);
        score = score.max(gain - reply);
        if score >= beta {
            break;
        }
        alpha = alpha.max(score);
    }
    score
}

pub fn run(seed: i64) -> i64 {
    let mut total = 0;
    let mut draw = seed;
    for _ in 0..3 {
        let cards: Vec<_> = (0..10)
            .map(|_| {
                draw = draw * 48271 % 2147483647;
                Card { suit: draw % 4, points: 1 + draw % 13 }
            })
            .collect();
        total = total * 100 + best(&cards, 0, -1, 7, -1000, 1000);
    }
    total
}
