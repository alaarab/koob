mod game;
use game::start;

fn mix(h: i32, n: i32) -> i32 {
    ((i64::from(h) * 65599 + i64::from(n) + 1000000) % 1000000007) as i32
}

#[cfg(target_arch = "wasm32")]
fn rect(x: i32, y: i32, w: i32, h: i32, color: i32) {
    #[link(wasm_import_module = "env")]
    extern "C" {
        fn fill(x: i32, y: i32, w: i32, h: i32, color: i32);
    }
    unsafe { fill(x, y, w, h, color) }
}

#[cfg(not(target_arch = "wasm32"))]
fn rect(_: i32, _: i32, _: i32, _: i32, _: i32) {}

#[cfg(target_arch = "wasm32")]
mod page {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static MATCH: RefCell<game::Game> = RefCell::new(start());
    }

    #[no_mangle]
    pub extern "C" fn state() -> *mut game::Game {
        MATCH.with(|g| g.as_ptr())
    }

    #[no_mangle]
    pub extern "C" fn size() -> usize {
        size_of::<game::Game>()
    }

    #[no_mangle]
    pub extern "C" fn advance(ticks: usize) {
        MATCH.with_borrow_mut(|g| {
            for _ in 0..ticks {
                g.step();
            }
        });
    }

    #[no_mangle]
    pub extern "C" fn draw() {
        MATCH.with_borrow(|g| g.draw());
    }
}

#[cfg(test)]
#[test]
#[ignore]
fn trace() {
    let mut g = start();
    for _ in 0..1000 {
        g.step();
        println!("{}", g.digest());
    }
}
