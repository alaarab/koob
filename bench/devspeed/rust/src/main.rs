mod game;
mod ink;
use game::{board, start, turn};

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(target_arch = "wasm32")]
mod page {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static GAME: RefCell<game::Game> = RefCell::new(start());
    }

    #[no_mangle]
    pub fn click(x: i32, y: i32) {
        GAME.with_borrow_mut(|game| turn(game, x, y));
    }

    #[link(wasm_import_module = "env")]
    extern "C" {
        fn paint(index: usize, color: u32);
    }

    #[no_mangle]
    pub fn draw() {
        GAME.with_borrow(|game| {
            for (i, cell) in board(game).into_iter().enumerate() {
                let color = match cell {
                    'T' => 0xff785a,
                    'W' => 0xffbb79,
                    'S' => 0x60dcff,
                    '*' => 0xffffff,
                    '+' => 0x578fbc,
                    '#' => 0xffd451,
                    '0' => 0x57da96,
                    '1' => 0xe49553,
                    '2' => 0xed546a,
                    '@' => ink::sample(&game.ink),
                    _ => 0x223046,
                };
                // The page supplies a synchronous function taking two integers.
                unsafe { paint(i, color) }
            }
        });
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::io::{self, BufRead};
    let mut game = start();
    let show = |game: &game::Game| {
        let _ = ink::sample(&game.ink);
        for row in board(game).chunks(10) {
            println!("{}", row.iter().collect::<String>());
        }
    };
    show(&game);
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let mut pair = line.split_whitespace().map(|s| s.parse().unwrap());
        turn(&mut game, pair.next().unwrap(), pair.next().unwrap());
        show(&game);
    }
}
