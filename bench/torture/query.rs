// Sum the positions inside a moving interval. The positions are sorted.
fn inside(xs: &[i64], lo: i64, hi: i64) -> i64 {
    if xs.is_empty() {
        return 0;
    }
    let mid = xs.len() / 2;
    let x = xs[mid];
    let mut total = if (lo..=hi).contains(&x) { x } else { 0 };
    if lo < x {
        total += inside(&xs[..mid], lo, hi);
    }
    if x < hi {
        total += inside(&xs[mid + 1..], lo, hi);
    }
    total
}

fn main() {
    let rounds: i64 = std::env::args().nth(1).unwrap().parse().unwrap();
    let xs: Vec<i64> = (0..4095).map(|i| 5 * i + i % 3).collect();
    let mut answer = 0;
    for i in 0..rounds {
        let center = i * 101 % 20480;
        answer += inside(&xs, center - 29, center + 29);
    }
    println!("{answer}");
}
