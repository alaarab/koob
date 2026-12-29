
#[cfg(test)]
fn setting(i: usize) -> i32 {
    static VALUES: std::sync::OnceLock<Vec<i32>> = std::sync::OnceLock::new();
    VALUES.get_or_init(|| {
        std::fs::read_to_string("numbers").unwrap()
            .split_whitespace().map(|s| s.parse().unwrap()).collect()
    })[i]
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static VALUES: std::cell::Cell<[i32; 5]> = const { std::cell::Cell::new([0; 5]) };
}

#[cfg(target_arch = "wasm32")]
fn setting(i: usize) -> i32 {
    VALUES.get()[i]
}

#[cfg(target_arch = "wasm32")]
#[no_mangle]
pub extern "C" fn configure(d: i32, s: i32, c: i32, r: i32, w: i32) {
    VALUES.set([d, s, c, r, w]);
}
