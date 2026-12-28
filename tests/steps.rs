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
        function prefix(v: World): string {
            let s = v.a
            for (let i = 0; i < 1; i++) s += "a"
            return s
        }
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
            ("words", 2003), ("texts", 1001), ("order", 1001), ("append", 32), ("prefix", 34),
        ] {
            s.limit = cost - 1;
            let why = s.call(name, [copy.clone()]).err();
            assert!(why.is_some_and(|e| e.contains("took too long")), "{name}, copy {i} took too few steps");
            s.limit = cost;
            s.call(name, [copy.clone()]).unwrap_or_else(|e| panic!("{name}, copy {i} took too many steps: {e}"));
        }
    }
}

#[test]
fn text_growth_is_linear_unless_an_old_copy_is_kept() {
    let path = std::env::temp_dir().join(format!("{NAME}-growth-{}.{NAME}", std::process::id()));
    std::fs::write(&path, r#"
        function append(n: int): int {
            let s = ""
            for (let i = 0; i < n; i++) s += "x"
            return s.length
        }
        function template(n: int): int {
            let s = ""
            for (let i = 0; i < n; i++) s = `${s}x`
            return s.length
        }
        function manyParts(n: int): int {
            let s = ""
            for (let i = 0; i < n; i++) s = `${s}ab${i}`
            return s.length
        }
        function seeded(n: int): int {
            let s = "a"
            for (let i = 0; i < n; i++) s += "x"
            return s.length
        }
        function lines(n: int): int {
            let s = ""
            for (let i = 0; i < n; i++) s += `this is a line ${i}...\n`
            return s.length
        }
        function joined(n: int): int {
            let xs: string[] = []
            for (let i = 0; i < n; i++) xs.push(`this is a line ${i}...\n`)
            return xs.join("").length
        }
        function appendItem(n: int): int {
            let xs = [""]
            for (let i = 0; i < n; i++) xs[0] += "x"
            return xs[0].length
        }
        function extend(ref s: string) { s += "x" }
        function byRef(n: int): int {
            let s = ""
            for (let i = 0; i < n; i++) extend(s)
            return s.length
        }
        function heldList(n: int): int {
            let xs = [""]
            let old = xs
            for (let i = 0; i < n; i++) {
                old = xs
                xs[0] += "x"
                if (old[0].length != i) return -1
            }
            return xs[0].length
        }
        function heldSibling(n: int): int {
            let xs = ["", ""]
            let old = xs
            for (let i = 0; i < n; i++) {
                old = xs
                xs[0] = ""
                xs[1] += "x"
                if (old[1].length != i) return -1
            }
            return xs[1].length
        }
        function heldItems(n: int): int {
            let xs = ["", ""]
            let old = xs
            for (let i = 0; i < n; i++) {
                old = xs
                xs[0] = ""
                for (const x of xs) x += "x"
                if (old[1].length != i) return -1
            }
            return xs[1].length
        }
        function kept(n: int): int {
            let s = ""
            let old = ""
            for (let i = 0; i < n; i++) {
                old = s
                s += "x"
                if (old.length != i) return -1
            }
            return s.length
        }
    "#).unwrap();
    let mut s = Script::load(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    for (name, n, len) in [
        ("append", 20_000, 20_000), ("append", 40_000, 40_000),
        ("append", 100_000, 100_000), ("template", 100_000, 100_000), ("appendItem", 100_000, 100_000),
        ("byRef", 80_000, 80_000), ("seeded", 10_000, 10_001), ("manyParts", 10_000, 58_890),
        ("lines", 5_000, 113_890), ("lines", 10_000, 228_890), ("joined", 10_000, 228_890),
    ] {
        s.limit = if name == "joined" { 2 * n } else { n };
        s.limit += len / 32;
        let got = s.call(name, [n.into()]).unwrap_or_else(|e| panic!("{name}({n}): {e}"));
        assert_eq!(got.int(), len);
    }
    // Each iteration has to preserve a different prefix.
    s.limit = 100_000;
    for name in ["kept", "heldList", "heldSibling", "heldItems"] {
        assert!(s.call(name, [10_000.into()]).unwrap_err().contains("took too long"), "{name}");
    }
}

#[test]
fn passing_text_is_free_and_copying_bytes_counts() {
    let path = std::env::temp_dir().join(format!("{NAME}-passing-{}.{NAME}", std::process::id()));
    std::fs::write(&path, r#"
        type P = { src: string, pos: int }
        function adv(p: P): P { return { ...p, pos: p.pos + 1 } }
        function source(n: int): string {
            let s = ""
            for (let i = 0; i + 12 <= n; i += 12) s += "abc def ghi "
            return s + "abc def ghi ".slice(0, n - s.length)
        }
        function parser(n: int): int {
            let p: P = { src: source(n), pos: 0 }
            while (p.pos < p.src.length) p = adv(p)
            return p.pos
        }
        type W = { log: string, x: int }
        function ticks(n: int): int {
            let w: W = { log: source(80000), x: 0 }
            for (let i = 0; i < n; i++) w = { ...w, x: w.x + 1 }
            return w.x
        }
        function grid(n: int): int {
            let g = [["", ""]]
            for (let i = 0; i < n; i++) g[0][1] += "x"
            return g[0][1].length
        }
        function temp(n: int): int {
            let s = ""
            for (let i = 0; i < n; i++) {
                const t = s + "x"
                s = t
            }
            return s.length
        }
        function entries(n: int): int {
            let m: Record<string, string> = {}
            for (let i = 0; i < n; i++) m["a"] = (m["a"] ?? "") + "x"
            return m["a"].length
        }
        type Word = { p: P, word: string }
        function readWord(p: P): Word {
            const start = p.pos
            while (p.pos < p.src.length && p.src.charAt(p.pos) != " ") p = adv(p)
            const word = p.src.slice(start, p.pos)
            return { p: adv(p), word }
        }
        function words(n: int): int {
            let p: P = { src: source(n), pos: 0 }
            let total = 0
            while (p.pos < p.src.length) {
                const next = readWord(p)
                total += next.word.length + 1
                p = next.p
            }
            return total
        }
        function front(n: int): int {
            let s = ""
            for (let i = 0; i < n; i++) s = "x" + s
            return s.length
        }
        function add(s: string): string { return s + "x" }
        function returned(n: int): int {
            let s = ""
            for (let i = 0; i < n; i++) s = add(s)
            return s.length
        }
        function item(n: int): int {
            let xs = [""]
            for (let i = 0; i < n; i++) xs[0] = xs[0] + "x"
            return xs[0].length
        }
        type Buffer = { out: string }
        function grow(b: Buffer): Buffer { return { ...b, out: b.out + "x" } }
        function record(n: int): int {
            let b: Buffer = { out: "" }
            for (let i = 0; i < n; i++) b = grow(b)
            return b.out.length
        }
    "#).unwrap();
    let mut s = Script::load(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    for (name, n, limit) in [
        ("parser", 80_000, 90_000), ("ticks", 100_000, 110_000),
        ("grid", 120_000, 100_000_000), ("temp", 80_000, 100_000_000),
        ("entries", 120_000, 100_000_000), ("words", 400_000, 100_000_000),
    ] {
        s.limit = limit;
        let got = s.call(name, [n.into()]).unwrap_or_else(|e| panic!("{name}({n}): {e}"));
        assert_eq!(got.int(), n);
    }
    for name in ["front", "returned", "item", "record"] {
        for n in [20_000_i64, 80_000] {
            // The prefix grows by one byte each time. Count complete blocks only.
            let cost = 2 + n + (1..=n).map(|len| len / 256).sum::<i64>();
            s.limit = cost - 1;
            assert!(s.call(name, [n.into()]).unwrap_err().contains("too long"), "{name}");
            s.limit = cost;
            let got = s.call(name, [n.into()]).unwrap_or_else(|e| panic!("{name}({n}): {e}"));
            assert_eq!(got.int(), n);
        }
    }
}

#[test]
fn a_choice_without_checks_takes_the_same_steps() {
    let path = std::env::temp_dir().join(format!("{NAME}-choice-steps-{}.{NAME}", std::process::id()));
    let code = |odd: &str| format!("function steps(n: int, rounds: int): int {{
        let last = 0
        for (let r = 0; r < rounds; r++) {{
            let x = n + r
            for (let i = 0; i < 100; i++) x = x % 2 == 0 ? Math.trunc(x / 2) : {odd}
            last += x
        }}
        return last
    }}");
    let rust = |odd: fn(i64) -> i64| (0..20).map(|r| (0..100).fold(100 + r, |x: i64, _| if x % 2 == 0 { x / 2 } else { odd(x) })).sum::<i64>();
    std::fs::write(&path, code("3 * x + 1")).unwrap();
    let mut s = Script::load(&path).unwrap();
    let cost = 1 + 21 + 20 * 101;
    let edits: [(&str, fn(i64) -> i64); 4] = [("3 * x + 1", |x| 3 * x + 1), ("x + 1", |x| x + 1), ("3 * x + 5", |x| 3 * x + 5), ("3 * x + 1", |x| 3 * x + 1)];
    // `x + 1` has only one check, so nothing guards it. The same script goes on with each edit.
    for (odd, same) in edits {
        std::fs::write(&path, code(odd)).unwrap();
        s.reload().unwrap();
        assert_eq!(least(&mut s), cost, "with {odd}");
        s.limit = cost;
        assert_eq!(s.call("steps", [100.into(), 20.into()]).unwrap().int(), rust(same), "{odd}");
        // This number is outside of the range, and the loop stops where the check fails.
        let why = s.call("steps", [i64::MAX.into(), 20.into()]).unwrap_err();
        assert!(why.contains(":5: integer overflow"), "{why}");
    }
    std::fs::remove_file(&path).unwrap();
}
