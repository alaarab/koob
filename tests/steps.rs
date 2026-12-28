//! A call takes as many steps after its loop was compiled in the background as before.
use koob::{Script, NAME};

/// The smallest limit with which the call gets to its end.
fn least(s: &mut Script) -> i64 {
    let (mut low, mut high) = (0, 1_000_000);
    while low < high {
        s.limit = (low + high) / 2;
        match s.call("steps", [100.into(), 20.into()]) {
            Ok(_) => high = s.limit,
            Err(e) => {
                assert!(e.contains("too long"), "{e}");
                low = s.limit + 1;
            }
        }
    }
    low
}

#[test]
fn hash_in_a_promoted_loop_takes_its_steps() {
    let path = std::env::temp_dir().join(format!("{NAME}-steps-{}.{NAME}", std::process::id()));
    std::fs::write(&path, "function steps(n: int, rounds: int): int {
        let xs: int[] = []
        for (let i = 0; i < n; i++) xs.push(i)
        let s = 0
        for (let i = 0; i < rounds; i++) s ^= hash(xs)
        return s
    }").unwrap();
    let mut s = Script::load(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let cold = least(&mut s);
    assert_eq!(cold, 1 + 101 + 21 + 20 * 101);
    // Those calls asked for the faster code. Nothing says when it is there.
    for _ in 0..30 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(least(&mut s), cold, "steps after a while, and those of the first calls");
    }
}
