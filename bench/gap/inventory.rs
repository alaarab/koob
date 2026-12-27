struct Ingredient {
    item: usize,
    amount: i64,
}

struct Recipe {
    needs: Vec<Ingredient>,
    price: i64,
}

pub fn run(seed: i64) -> i64 {
    let mut stock = vec![0_i64; 64];
    let book: Vec<_> = (0..128)
        .map(|i| Recipe {
            needs: (0..2 + i % 4)
                .map(|j| Ingredient {
                    item: ((i * 13 + j * 23 + seed) % 64) as usize,
                    amount: 1 + (i + j) % 3,
                })
                .collect(),
            price: 10 + i,
        })
        .collect();
    let mut sales = 0;
    let mut draw = seed;
    for _ in 0..256 {
        for _ in 0..16 {
            draw = draw * 48271 % 2147483647;
            stock[draw as usize % 64] += 1 + draw % 5;
        }
        for recipe in &book {
            if recipe.needs.iter().all(|part| stock[part.item] >= part.amount) {
                for part in &recipe.needs {
                    stock[part.item] -= part.amount;
                }
                sales += recipe.price;
            }
        }
    }
    for (i, count) in stock.iter().enumerate() {
        sales += count * (i as i64 + 1);
    }
    sales
}
