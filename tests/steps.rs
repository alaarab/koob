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

#[test]
fn equal_values_cost_the_same_after_copying_or_restoring() {
    let path = std::env::temp_dir().join(format!("{NAME}-shared-steps-{}.{NAME}", std::process::id()));
    std::fs::write(&path, r#"
        type World = { map: int[], shown: int[], a: string, b: string, x: int[][], y: int[][] }
        function world(t: string): World {
            let m: int[] = []
            for (let i = 0; i < 4000; i++) m.push(i)
            const x = [m, m]
            return { map: m, shown: m, a: t, b: t, x, y: x }
        }
        function copy(w: World): World { return w }
        function separate(w: World): World {
            const m = w.map
            return { ...w, shown: m.slice(0), b: w.a.slice(0), y: [m.map(i => i), m.filter(i => true)] }
        }
        enum Boxed { Held(World) }
        function throughRef(ref w: World) {
            const by: Record<string, int[]> = { one: w.map, two: w.map }
            w.y = Object.values(by)
            w.shown = w.y.reduce((a, b) => b, by["one"])
            w.b = w.a
        }
        function throughList(w: World): World {
            const m = [...w.map].reverse().sortBy(i => i)
            let xs = [m]
            for (const a of xs) xs.push(a)
            xs.splice(0, 1)
            xs.push(w.map.sort((a, b) => a - b))
            return match (Boxed.Held(w)) { Held(v) => ({ ...v, y: xs }) }
        }
        function lists(v: World): boolean { return v.map == v.shown }
        function nested(v: World): boolean { return v.x == v.y }
        function repeated(v: World): boolean { return [v.x, v.x] == [v.y, v.y] }
        function words(v: World): boolean { return [v.a, v.a] == [v.b, v.b] }
        function texts(v: World): boolean { return v.a == v.b }
        function order(v: World): boolean { return v.a <= v.b }
        function append(v: World): string { return (v.a + "a") + "b" }
    "#).unwrap();
    let mut s = Script::load(&path).unwrap();
    let other = Script::load(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let text = "x".repeat(8000);
    let w = s.call("world", [text.as_str().into()]).unwrap();
    let old = other.call("world", [text.as_str().into()]).unwrap();
    let bytes = w.save().unwrap();
    let mut edited = w.clone();
    edited.set("shown.0", 0).unwrap();
    edited.set("b", w.get("a").unwrap()).unwrap();
    let mut written = w.clone();
    written.write("shown", "", (0..4000_i64).collect()).unwrap();
    written.arrange("y", &[Some(1), Some(1)]).unwrap();
    written.set("x.0", w.get("y").unwrap().object().items().pop().unwrap()).unwrap();
    let copies = [
        w.clone(), edited, written, s.call("copy", [w.clone()]).unwrap(),
        s.quick::<&koob::Value, koob::Value>("copy").unwrap().call(&w).unwrap(),
        s.call("separate", [w.clone()]).unwrap(),
        s.call("throughRef", [w.clone()]).unwrap(), s.call("throughList", [w.clone()]).unwrap(),
        s.adopt(&old).unwrap(), s.adopt_into(&old, Some(w.clone())).unwrap(),
        s.restore(&bytes).unwrap(), s.restore_into(&bytes, Some(w.clone())).unwrap(),
    ];
    for (i, copy) in copies.iter().enumerate() {
        assert_eq!(w.hash(), copy.hash());
        for (name, cost) in [
            ("lists", 4001), ("nested", 8003), ("repeated", 16003),
            ("words", 2003), ("texts", 1001), ("order", 1001), ("append", 2001),
        ] {
            s.limit = cost - 1;
            let why = s.call(name, [copy.clone()]).err();
            assert!(why.is_some_and(|e| e.contains("took too long")), "{name}, copy {i} took too few steps");
            s.limit = cost;
            s.call(name, [copy.clone()]).unwrap_or_else(|e| panic!("{name}, copy {i} took too many steps: {e}"));
        }
    }
}
