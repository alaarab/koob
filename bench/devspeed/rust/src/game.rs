use crate::ink::{ink, Ink};

struct Target {
    x: i32,
    y: i32,
}

pub struct Game {
    targets: Vec<Target>,
    pub ink: Ink,
}

pub fn start() -> Game {
    Game {
        targets: [(1, 1), (8, 2), (4, 4), (9, 5)]
            .map(|(x, y)| Target { x, y })
            .into(),
        ink: ink(),
    }
}

pub fn turn(game: &mut Game, _x: i32, _y: i32) {
    for t in &mut game.targets {
        t.x = (t.x + 1) % 10;
    }
}

pub fn board(game: &Game) -> [char; 70] {
    let mut cells = ['.'; 70];
    for t in &game.targets {
        cells[(t.y * 10 + t.x) as usize] = 'T';
    }
    cells[68] = '0';
    cells[69] = '@';
    cells
}
