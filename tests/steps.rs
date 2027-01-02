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

/// The smallest limit with which `name` gets to its end.
fn needs(s: &mut Script, name: &str, args: [koob::Value; 2]) -> i64 {
    let (mut low, mut high) = (0, 400_000_000);
    while low < high {
        s.limit = (low + high) / 2;
        match s.call(name, args.clone()) {
            Ok(_) => high = s.limit,
            Err(e) => {
                assert!(e.contains("too long"), "{name}: {e}");
                low = s.limit + 1;
            }
        }
    }
    low
}

#[test]
fn functions_that_call_each_other_take_the_same_steps_in_every_order() {
    let path = std::env::temp_dir().join(format!("{NAME}-circle-{}.{NAME}", std::process::id()));
    let a = "function a(s: string, n: int): string { return n == 0 ? s : b(s + \"x\", n - 1) }\n";
    let b = "function b(s: string, n: int): string { return n == 0 ? c(s, 0) : a(s + \"y\", n - 1) }\n";
    let c = "function c(s: string, n: int): string { return n == 0 ? s : a(s, n - 1) }\n";
    let others = ["", "function aa(): string { return b(\"\", 5) }\n", "function other(): string { return c(\"\", 5) + b(\"\", 3) }\n"];
    let text = "x".repeat(256);
    let mut found = vec![];
    for other in others {
        for order in [[a, b, c], [b, a, c], [c, b, a], [b, c, a]] {
            for code in [[other, &order.concat()].concat(), [&order.concat(), other].concat()] {
                std::fs::write(&path, &code).unwrap();
                let mut s = Script::load(&path).unwrap();
                found.push((needs(&mut s, "a", [text.as_str().into(), 1.into()]), needs(&mut s, "a", [text.as_str().into(), 40.into()]), code));
            }
        }
    }
    std::fs::remove_file(&path).unwrap();
    for f in &found {
        assert_eq!((f.0, f.1), (found[0].0, found[0].1), "{}", f.2);
    }
}

/// What a long value makes an operation do counts, and equally much for equal values.
#[test]
fn reading_a_long_number_and_moving_many_items_takes_steps() {
    let path = std::env::temp_dir().join(format!("{NAME}-moving-{}.{NAME}", std::process::id()));
    std::fs::write(&path, r#"
        type World = { zeros: string, by: Record<int, int>, names: Record<string, int>, xs: int[], rows: int[][] }
        function world(n: int, dummy: int): World {
            let w: World = { zeros: "", by: {}, names: {}, xs: [], rows: [] }
            for (let i = 0; i < n; i++) { w.zeros += "0"; w.by[i + 10] = i; w.names[`k${i + n}`] = i; w.xs.push(i); w.rows.push([i]) }
            w.zeros += "7"
            return w
        }
        function read(w: World, n: int): int { let k = 0; for (let i = 0; i < n; i++) k += parseInt(w.zeros); return k }
        function asks(w: World, n: int): int { let k = 0; for (let i = 0; i < n; i++) if (isInt(w.zeros)) k++; return k }
        function front(w: World, n: int): int { let m = w.by; for (let i = 0; i < n; i++) { m[1] = i; delete m[1] } return m.length }
        function end(w: World, n: int): int { let m = w.by; for (let i = 0; i < n; i++) { m[1000000] = i; delete m[1000000] } return m.length }
        function first(w: World, n: int): int { let m = w.names; for (let i = 0; i < n; i++) { m["a"] = i; delete m["a"] } return m.length }
        function queue(w: World, n: int): int { let xs = w.xs; for (let i = 0; i < n; i++) { xs.push(i); xs.splice(0, 1) } return xs.length }
        function rows(w: World, n: int): int { let xs = w.rows; for (let i = 0; i < n; i++) { xs.push([i]); xs.splice(0, 1) } return xs.length }
        // Nobody knows how many rounds these have, so they keep the steps in a register. What a round moves or reads still has to count.
        function open(w: World, n: int): int { let xs = w.xs; let end = n; for (let i = 0; i < end; i++) { xs.push(i); xs.splice(0, 1); if (xs.length == 0) end = 0 } return xs.length }
        function down(w: World, n: int): int { let xs = w.xs; let left = n; while (left > 0) { xs.push(left); xs.splice(0, 1); left -= 1 } return xs.length }
        function into(w: World, n: int): int { let m = w.by; let left = n; while (left > 0) { m[1] = left; delete m[1]; left -= 1 } return m.length }
        function long(w: World, n: int): int { let k = 0; let left = n; while (left > 0) { if (isInt(w.zeros)) k++; left -= 1 } return k }
    "#).unwrap();
    let mut s = Script::load(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let n = 32_000_i64;
    let w = s.call("world", [n.into(), 0.into()]).unwrap();
    let back = s.restore(&w.save().unwrap()).unwrap();
    // A call, 11 rounds started and 10 done, and in each what it moves or reads.
    for (name, each) in [("read", (n + 1) / 8), ("asks", (n + 1) / 8), ("front", 4 * (n * 8 / 256)), ("end", 0), ("first", 4 * (n * 8 / 256)),
                         ("queue", n * 8 / 256), ("rows", n * 8 / 256),
                         ("open", n * 8 / 256), ("down", n * 8 / 256), ("into", 4 * (n * 8 / 256)), ("long", (n + 1) / 8)] {
        for w in [&w, &back] {
            assert_eq!(needs(&mut s, name, [w.clone(), 10.into()]), 12 + 10 * each, "{name}");
        }
    }
}

/// Each round copies the whole text once, whichever way two places came to share it.
#[test]
fn a_text_that_is_kept_somewhere_else_costs_its_copy() {
    let path = std::env::temp_dir().join(format!("{NAME}-kept-elsewhere-{}.{NAME}", std::process::id()));
    std::fs::write(&path, r#"
        type Two = { a: string, b: string }
        function swp(ref s: string, ref k: string) { k = s; s += "x" }
        function pushed(t: string, n: int): int {
            let xs = [t]
            let old = xs
            for (let i = 0; i < n; i++) { old = xs; xs.push(""); xs[0] += "x"; xs.pop() }
            return xs[0].length - t.length + old.length - 1
        }
        function twice(t: string, n: int): int {
            let k = 0
            for (let i = 0; i < n; i++) { let ys: string[] = []; ys.push(t); ys.push(t); ys[0] += "x"; k += ys[0].length - t.length }
            return k
        }
        function literal(t: string, n: int): int {
            let k = 0
            for (let i = 0; i < n; i++) { let ys = [t, t]; ys[0] += "x"; k += ys[0].length - t.length }
            return k
        }
        function fields(t: string, n: int): int {
            let k = 0
            for (let i = 0; i < n; i++) { let ys: Two[] = [{ a: t, b: t }]; ys[0].a += "x"; k += ys[0].a.length - t.length }
            return k
        }
        function filtered(t: string, n: int): int {
            const xs = [t]
            let k = 0
            for (let i = 0; i < n; i++) { let ys = xs.filter(x => true); ys[0] += "x"; k += ys[0].length - t.length }
            return k
        }
        function mapped(t: string, n: int): int {
            const xs = [t]
            let k = 0
            for (let i = 0; i < n; i++) { let ys = xs.map(x => x); ys[0] += "x"; k += ys[0].length - t.length }
            return k
        }
        function sliced(t: string, n: int): int {
            const xs = [t, ""]
            let k = 0
            for (let i = 0; i < n; i++) { let ys = xs.slice(0, 1); ys[0] += "x"; k += ys[0].length - t.length }
            return k
        }
        function reversed(t: string, n: int): int {
            const xs = ["", t]
            let k = 0
            for (let i = 0; i < n; i++) { let ys = xs.reverse(); ys[0] += "x"; k += ys[0].length - t.length }
            return k
        }
        function sorted(t: string, n: int): int {
            const xs = ["", t]
            let k = 0
            for (let i = 0; i < n; i++) { let ys = xs.sortBy(x => -x.length); ys[0] += "x"; k += ys[0].length - t.length }
            return k
        }
        function swapped(t: string, n: int): int {
            const u = t + "y"
            let a = t + "x"
            let b = ""
            for (let i = 0; i < n; i++) { swp(a, b); b = u + "x"; a += "x"; a += "x" }
            return a.length + b.length - 2 * t.length - 3 - 2 * n
        }
        function swappedLists(t: string, n: int): int {
            let a = [t]
            let b = [t]
            for (let i = 0; i < n; i++) { b = a; a[0] += "x" }
            return a[0].length - t.length + b.length - 1
        }
    "#).unwrap();
    let mut s = Script::load(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    const SIZE: i64 = 100_000;
    let text: koob::Value = "a".repeat(SIZE as usize).as_str().into();
    let blocks = SIZE / 256;
    for name in ["pushed", "twice", "literal", "fields", "filtered", "mapped", "sliced", "reversed", "sorted", "swapped", "swappedLists"] {
        s.limit = 100_000_000;
        assert_eq!(s.call(name, [text.clone(), 200.into()]).unwrap().int(), 200, "{name}");
        let (one, two) = (needs(&mut s, name, [text.clone(), 200.into()]), needs(&mut s, name, [text.clone(), 400.into()]));
        assert!(two - one >= 200 * blocks, "{name}: 200 more rounds copy {} blocks and took {} steps", 200 * blocks, two - one);
    }
}

/// Where nothing else holds a text, only what is added counts, however deep it is.
#[test]
fn a_nested_text_that_stays_in_place_costs_what_is_added() {
    let path = std::env::temp_dir().join(format!("{NAME}-nested-growth-{}.{NAME}", std::process::id()));
    std::fs::write(&path, r#"
        type Section = { body: string }
        type Doc = { sections: Section[] }
        type State = { docs: Doc[], n: int }
        type Line = { words: string[] }
        function empty(): State { return { docs: [{ sections: [{ body: "" }] }], n: 0 } }
        function grid(n: int): int {
            let g = [["", ""]]
            for (let i = 0; i < n; i++) g[0][1] += "x"
            return g[0][1].length
        }
        function write(ref s: State, line: string) { s.docs[0].sections[0].body += line }
        function docs(n: int): int {
            let s = empty()
            for (let i = 0; i < n; i++) s.docs[0].sections[0].body += "a line of 24 characters\n"
            return Math.floor(s.docs[0].sections[0].body.length / 24)
        }
        function byRef(n: int): int {
            let s = empty()
            for (let i = 0; i < n; i++) write(s, "a line of 24 characters\n")
            return Math.floor(s.docs[0].sections[0].body.length / 24)
        }
        function lines(n: int): int {
            let all = [""]
            for (let i = 0; i < n; i++) {
                if (i % 100 == 0) all.push("")
                all[all.length - 1] += "x"
            }
            return all.map(x => x.length).sum()
        }
        function lastOf(n: int): int {
            let all: string[] = []
            all.push("")
            for (let i = 0; i < n; i++) all[all.length - 1] += "x"
            return all[0].length
        }
        function goOn(s: State, n: int): State {
            for (let i = 0; i < n; i++) s.docs[0].sections[0].body += "a line of 24 characters\n"
            return s
        }
    "#).unwrap();
    let mut s = Script::load(&path).unwrap();
    let other = Script::load(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    for (name, n, bytes) in [("grid", 240_000, 240_000), ("docs", 60_000, 1_440_000), ("byRef", 60_000, 1_440_000), ("lines", 100_000, 100_000), ("lastOf", 100_000, 100_000)] {
        s.limit = 2 * n + bytes / 64 + 2000;
        let got = s.call(name, [n.into()]).unwrap_or_else(|e| panic!("{name}({n}): {e}"));
        assert_eq!(got.int(), n, "{name}");
    }
    // Each call pays once for a text that was there before. A copy, a saved one and one from
    // other code cost the same.
    s.limit = 1_000_000;
    let e = s.call("empty", []).unwrap();
    let state = s.call("goOn", [e, 4000.into()]).unwrap();
    let kept = state.clone();
    let bytes = state.save().unwrap();
    let old = { let e = other.call("empty", []).unwrap(); other.call("goOn", [e, 4000.into()]).unwrap() };
    let cost = needs(&mut s, "goOn", [state.clone(), 100.into()]);
    assert!((100 + 375..=110 + 375 + 10).contains(&cost), "{cost}");
    let (restored, adopted) = (s.restore(&bytes).unwrap(), s.adopt(&old).unwrap());
    for v in [kept, restored, adopted] {
        assert_eq!(needs(&mut s, "goOn", [v, 100.into()]), cost);
    }
    // Without a second holder it is changed in place, and costs the same.
    for limit in [cost - 1, cost] {
        let alone = s.restore(&bytes).unwrap();
        s.limit = limit;
        assert_eq!(s.call("goOn", [alone, 100.into()]).is_ok(), limit == cost);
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

/// Rounds, each way out and the last step that is one too few, with and without the faster code.
#[test]
fn a_loop_that_is_left_early_takes_a_step_for_each_round_it_started() {
    let path = std::env::temp_dir().join(format!("{NAME}-early-steps-{}.{NAME}", std::process::id()));
    std::fs::write(&path, "export function find(from: int, to: int, at: int): int {
        const xs = [0, 1, 2, 3, 4, 5, 6, 7]
        for (let i = from; i < to; i++) if (xs[i] == at) return i
        return -1
    }
    export function stop(from: int, to: int, at: int): int {
        let last = -1
        let seen: int[] = []
        for (let i = from; i < to; i++) {
            if (i % 2 == 1) continue
            if (i == at) break
            seen.push(i)
            last = seen.length
        }
        return last
    }").unwrap();
    let mut s = Script::load(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    for wait in [0, 50, 50, 50] {
        std::thread::sleep(std::time::Duration::from_millis(wait));
        for (from, to) in [(0, 0), (0, 1), (0, 8), (3, 7), (5, 2), (0, 12), (-1, 3)] {
            for at in [0, 2, 4, 6, 7, 20] {
                // How often the loop looks at its limit, and what comes out.
                let (mut looks, mut found, mut out) = (0, -1, Ok(-1));
                for i in from.. {
                    looks += 1;
                    if i >= to { break; }
                    if !(0..8).contains(&i) { out = Err("outside"); break; }
                    if i == at { found = i; break; }
                }
                let out = out.map(|_| found);
                for limit in 0..=looks + 2 {
                    s.limit = limit;
                    match s.call("find", [from.into(), to.into(), at.into()]) {
                        Ok(v) => assert_eq!((true, Ok(v.int())), (limit > looks, out), "{from} to {to} for {at} with {limit}"),
                        Err(e) if e.contains("too long") => assert!(limit <= looks, "{from} to {to} for {at} with {limit}: {e}"),
                        Err(e) => assert!(limit > looks && out.is_err(), "{from} to {to} for {at} with {limit}: {e}"),
                    }
                }
                let left = (from..to).find(|&i| i % 2 == 0 && i == at);
                let looks = left.map_or((to - from).max(0) + 1, |i| i - from + 1);
                let kept = (from..left.unwrap_or(to)).filter(|i| i % 2 != 1).count() as i64;
                for limit in 0..=looks + 2 {
                    s.limit = limit;
                    match s.call("stop", [from.into(), to.into(), at.into()]) {
                        Ok(v) => assert_eq!((true, v.int()), (limit > looks, if kept == 0 { -1 } else { kept }), "{from} to {to} until {at} with {limit}"),
                        Err(e) => assert!(limit <= looks && e.contains("too long"), "{from} to {to} until {at} with {limit}: {e}"),
                    }
                }
            }
        }
    }
}

#[test]
fn record_equality_charges_long_inner_lists_even_when_shared() {
    let path = std::env::temp_dir().join(format!("{NAME}-rows-{}.{NAME}", std::process::id()));
    std::fs::write(&path, "
        type Row = { on: boolean, ids: int[], value: int }
        function same(n: int): boolean {
            const a: Row = { on: true, ids: [n,2,3,4,5,6,7,8], value: 1 }
            return [a, a] == [a, a]
        }
    ").unwrap();
    let mut s = Script::load(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    for _ in 0..24 {
        s.limit = 18;
        assert!(s.call("same", [1.into()]).unwrap_err().contains("too long"));
        s.limit = 19;
        assert!(s.call("same", [1.into()]).unwrap().bool());
    }
}

/// Whichever operation the steps run out in, the line of its call is named, also from another function or a loop.
#[test]
fn an_operation_that_runs_out_of_steps_names_its_line() {
    let path = std::env::temp_dir().join(format!("{NAME}-long-operation-{}.{NAME}", std::process::id()));
    // Each of these is line 4 of its function, and the lines before it take almost nothing.
    let operations = [
        ("formats", "`${xs}`.length"), ("sorts", "xs.sort().length"), ("sortsBy", "xs.sortBy(x => x.length).length"), ("equal", "(xs == ys ? 1 : 0)"),
        ("finds", "text.indexOf(\"no such text\")"), ("appends", "(text + other).length"), ("compares", "(text < other ? 1 : 0)"),
        ("same", "(text == other ? 1 : 0)"), ("reads", "(isInt(digits) ? 1 : 0)"), ("digests", "hash(xs) % 2"),
    ];
    let mut code = String::from("type All = { xs: string[], ys: string[], text: string, other: string, digits: string }\n\
        function all(n: int): All { let xs: string[] = []; for (let i = 0; i < n; i++) xs.push(\"item \" + (n - i)); return { xs: xs, ys: xs, text: \"a\".repeat(n), other: \"a\".repeat(n), digits: \"1\".repeat(n) } }\n");
    let mut lines = vec![];
    for (name, operation) in operations {
        let first = code.lines().count() + 1;
        code += &format!("function {name}(a: All, n: int): int {{\n  const {{ xs, ys, text, other, digits }} = a\n  const few = \"ab\" + n\n  const k = {operation}\n  return k + few.length\n}}\n\
            function {name}Inside(a: All, n: int): int {{\n  return {name}(a, n) + 1\n}}\n");
        lines.push((name, first + 3));
    }
    std::fs::write(&path, &code).unwrap();
    let mut s = Script::load(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    s.limit = 1 << 30;
    let made = s.call("all", [20_000.into()]).unwrap();
    // Nothing is shared in this one, so comparing its lists looks at every item.
    let all = s.restore(&made.save().unwrap()).unwrap();
    for (name, line) in lines {
        for name in [name.to_string(), format!("{name}Inside")] {
            // Its loop over the keys takes a step for each item, and a loop names the start of its function.
            s.limit = if name.starts_with("sortsBy") { 20_100 } else { 60 };
            let why = s.call(&name, [all.clone(), 1.into()]).err().unwrap_or_else(|| panic!("{name} took too few steps"));
            assert!(why.ends_with(&format!(":{line}: took too long")), "{name} should name line {line}: {why}");
        }
    }
}
