//! Loops as in checksums, hashes and random numbers: arithmetic that wraps, shifts with a mask, tables, ranges, and loops in
//! each other whose number of rounds nobody knows. Random functions are worked out here too, to the step and the line of a failure.
use koob::{Script, NAME};
use std::fmt::Write;

const PRIME: i64 = 0x100000001b3;
const TABLE: [i64; 9] = [1, PRIME, 77, -5, i64::MIN, i64::MAX, 0, 255, -256];
const LINES: usize = 9;

struct Random(u64);
impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize { (self.next() >> 11) as usize % n }
    fn of<T: Copy>(&mut self, all: &[T]) -> T { all[self.below(all.len())] }
}

/// The variables: the hash, what is left of the word, a number that counts down, and what every `while` uses up.
const NAMES: [&str; 4] = ["h", "rest", "left", "fuel"];

#[derive(Clone, Copy)]
enum Test {
    /// Between two limits, written in one of six ways.
    Within(usize, i64, usize),
    NotZero(usize),
    Bit(usize, i64),
}
impl Test {
    fn new(r: &mut Random) -> Test {
        match r.below(6) {
            0 => Test::NotZero(1),
            1 => Test::Bit(r.below(3), r.below(3) as i64),
            _ => Test::Within(r.below(3), r.of(&[255, 255, 0, 1, 7, 4095, i64::MAX, i64::MAX - 1, -1, -300]), r.below(6)),
        }
    }
    fn text(self) -> String {
        match self {
            Test::Within(x, k, way) => {
                let x = NAMES[x];
                match way {
                    0 => format!("{x} >= 0 && {x} <= {k}"),
                    1 => format!("{x} >= 0 && {x} < {k}"),
                    2 => format!("{x} < 0 || {x} > {k}"),
                    3 => format!("{x} < 0 || {x} >= {k}"),
                    4 => format!("!({x} >= 0 && {x} <= {k})"),
                    // Two different variables, or limits the wrong way round, are no range.
                    _ => format!("{x} >= 0 && left <= {k}"),
                }
            }
            Test::NotZero(x) => format!("{} != 0", NAMES[x]),
            Test::Bit(x, k) => format!("({} >> {k} & 1) == 1", NAMES[x]),
        }
    }
    fn holds(self, v: &[i64; 4]) -> bool {
        match self {
            Test::Within(x, k, way) => {
                let n = v[x];
                match way {
                    0 => n >= 0 && n <= k,
                    1 => n >= 0 && n < k,
                    2 => n < 0 || n > k,
                    3 => n < 0 || n >= k,
                    4 => !(n >= 0 && n <= k),
                    _ => n >= 0 && v[2] <= k,
                }
            }
            Test::NotZero(x) => v[x] != 0,
            Test::Bit(x, k) => v[x] >> k & 1 == 1,
        }
    }
}

enum Do {
    Mix(i64),
    Multiply(usize),
    Shift(usize, u32, i64),
    Add(i64),
    Down(i64),
    Look(usize),
    If(Test, Vec<Line>, Vec<Line>),
    While(Test, Vec<Line>),
    /// Up to a number, or up to `left`.
    Count(Option<i64>, Vec<Line>),
    Each(Vec<Line>),
    Break,
    Continue,
    Return,
}
struct Line { at: usize, what: Do }

#[derive(PartialEq, Debug, Clone, Copy)]
enum Stop { TooLong, At(usize), Return(i64), Break, Continue }

struct Work { code: Vec<Line>, count: usize }
impl Work {
    fn new(r: &mut Random) -> Work {
        let mut w = Work { code: vec![], count: 0 };
        w.code = w.block(r, 0, false);
        w
    }
    fn block(&mut self, r: &mut Random, depth: usize, looped: bool) -> Vec<Line> {
        (0..r.below(4) + 1 + (depth == 0) as usize * 2).map(|_| {
            self.count += 1;
            let inner = depth < 4;
            let what = match r.below(18) {
                0 | 1 => Do::Mix(r.of(&[255, 0xffff, 0xffff_ffff, -1])),
                2 => Do::Multiply(r.below(3)),
                3..=6 => {
                    let k = r.of(&[8, 8, 1, 33, 63, 0]);
                    // The mask that belongs to the shift, one bit less, one bit more, and others.
                    let all = (u64::MAX >> k) as i64;
                    let more = (u64::MAX >> k.max(1) - 1) as i64;
                    Do::Shift(r.below(2), k, r.of(&[all, all, all, all >> 1 & i64::MAX >> 1, more, 255, 0xffff_ffff]))
                }
                7 => Do::Add(r.of(&[1, 255, -1, i64::MAX])),
                8 => Do::Down(r.of(&[1, 1, 2, -3])),
                9 => Do::Look(r.below(4)),
                10 | 11 if inner => {
                    let test = Test::new(r);
                    let yes = self.block(r, depth + 1, looped);
                    Do::If(test, yes, if r.below(2) == 0 { self.block(r, depth + 1, looped) } else { vec![] })
                }
                12 | 13 if inner => Do::While(Test::new(r), self.block(r, depth + 1, true)),
                14 if inner => Do::Count(r.of(&[None, Some(0), Some(3), Some(9)]), self.block(r, depth + 1, true)),
                15 if inner => Do::Each(self.block(r, depth + 1, true)),
                16 if looped => {
                    self.count += 1;
                    let way = r.below(5);
                    let what = if way < 2 { Do::Break } else if way < 4 { Do::Continue } else { Do::Return };
                    Do::If(Test::new(r), vec![Line { at: 0, what }], vec![])
                }
                _ => Do::Mix(255),
            };
            Line { at: 0, what }
        }).collect()
    }
    /// Its text, which also tells each line where it is.
    fn text(&mut self, name: &str, first: usize) -> String {
        let mut out = format!("function {name}(word: int, n: int, xs: int[]): int {{\n  let h = 5\n  let rest = word\n  let left = n\n  let fuel = 40\n");
        let mut at = first + 5;
        let mut code = std::mem::take(&mut self.code);
        write(&mut code, &mut out, &mut at, 1);
        self.code = code;
        out.push_str("  return h ^ rest ^ left ^ fuel\n}\n");
        out
    }
    fn run(&self, word: i64, n: i64, xs: &[i64], limit: i64) -> (Result<i64, Stop>, i64) {
        let (mut left, mut v) = (limit, [5, word, n, 40]);
        let r = step(&mut left).and_then(|_| block(&self.code, &mut v, xs, &mut left));
        let r = match r {
            Ok(()) => Ok(v[0] ^ v[1] ^ v[2] ^ v[3]),
            Err(Stop::Return(x)) => Ok(x),
            Err(e) => Err(e),
        };
        (r, limit - left)
    }
    /// Two calls in a loop, with what the first one left. A function that is copied into its caller takes no step for the call.
    fn twice(&self, word: i64, n: i64, xs: &[i64], limit: i64, copied: bool) -> (Result<i64, Stop>, i64) {
        let (mut left, mut sum) = (limit, 0i64);
        let mut go = || {
            step(&mut left)?;
            for w in [word, word >> 8] {
                step(&mut left)?;
                left += copied as i64;
                let (x, took) = self.run(w, n, xs, left);
                left -= took;
                sum = sum.wrapping_mul(3).wrapping_add(x?);
            }
            step(&mut left)
        };
        let r = go();
        (r.map(|_| sum), limit - left)
    }
}
fn write(code: &mut [Line], out: &mut String, at: &mut usize, depth: usize) {
    for l in code {
        l.at = *at;
        *at += 1;
        let gap = "  ".repeat(depth);
        let k = l.at;
        let mut inside = |head: String, more: &str, body: &mut Vec<Line>, end: &str| {
            writeln!(out, "{head}{more}").unwrap();
            *at += head.matches('\n').count();
            write(body, out, at, depth + 1);
            write!(out, "{gap}{end}").unwrap();
            *at += 1;
        };
        match &mut l.what {
            Do::Mix(m) => writeln!(out, "{gap}h = (h ^ (rest & {m})) *% {PRIME}").unwrap(),
            Do::Multiply(x) => writeln!(out, "{gap}h = h *% {} +% 3", NAMES[*x]).unwrap(),
            Do::Shift(x, by, m) => writeln!(out, "{gap}{0} = {0} >> {by} & {m}", NAMES[*x]).unwrap(),
            Do::Add(n) => writeln!(out, "{gap}h = h +% {n}").unwrap(),
            Do::Down(n) => writeln!(out, "{gap}left -= {n}").unwrap(),
            Do::Look(x) => writeln!(out, "{gap}h = h ^ TABLE[{}]", NAMES[*x]).unwrap(),
            Do::If(c, yes, no) => {
                inside(format!("{gap}if ({}) {{", c.text()), "", yes, if no.is_empty() { "}\n" } else { "} else {\n" });
                if !no.is_empty() {
                    write(no, out, at, depth + 1);
                    writeln!(out, "{gap}}}").unwrap();
                    *at += 1;
                }
            }
            Do::While(c, body) => {
                inside(format!("{gap}while (({}) && fuel > 0) {{\n", c.text()), &format!("{gap}  fuel--"), body, "}\n");
            }
            Do::Count(n, body) => {
                let end = n.map_or("left".into(), |n| n.to_string());
                inside(format!("{gap}for (let i{k} = 0; i{k} < {end} && fuel > 0; i{k}++) {{\n"), &format!("{gap}  fuel--"), body, "}\n");
            }
            Do::Each(body) => {
                inside(format!("{gap}for (const x{k} of xs) {{\n"), &format!("{gap}  h = h +% x{k}"), body, "}\n");
            }
            Do::Break => writeln!(out, "{gap}break").unwrap(),
            Do::Continue => writeln!(out, "{gap}continue").unwrap(),
            Do::Return => writeln!(out, "{gap}return h").unwrap(),
        }
    }
}
fn step(left: &mut i64) -> Result<(), Stop> {
    *left -= 1;
    if *left < 0 { Err(Stop::TooLong) } else { Ok(()) }
}
fn block(code: &[Line], v: &mut [i64; 4], xs: &[i64], left: &mut i64) -> Result<(), Stop> {
    for l in code {
        let fails = Stop::At(l.at);
        match &l.what {
            Do::Mix(m) => v[0] = (v[0] ^ (v[1] & m)).wrapping_mul(PRIME),
            Do::Multiply(x) => v[0] = v[0].wrapping_mul(v[*x]).wrapping_add(3),
            Do::Shift(x, by, m) => v[*x] = v[*x] >> by & m,
            Do::Add(n) => v[0] = v[0].wrapping_add(*n),
            Do::Down(n) => v[2] = v[2].checked_sub(*n).ok_or(fails)?,
            Do::Look(x) => v[0] ^= usize::try_from(v[*x]).ok().and_then(|i| TABLE.get(i)).ok_or(fails)?,
            Do::If(c, yes, no) => block(if c.holds(v) { yes } else { no }, v, xs, left)?,
            Do::While(..) | Do::Count(..) | Do::Each(..) => {
                let mut i = 0;
                loop {
                    step(left)?;
                    let body = match &l.what {
                        Do::While(c, body) => if c.holds(v) && v[3] > 0 { v[3] -= 1; body } else { break },
                        Do::Count(n, body) => if i < n.unwrap_or(v[2]) && v[3] > 0 { v[3] -= 1; body } else { break },
                        Do::Each(body) => match xs.get(i as usize) { Some(x) => { v[0] = v[0].wrapping_add(*x); body } None => break },
                        _ => unreachable!(),
                    };
                    match block(body, v, xs, left) {
                        Ok(()) | Err(Stop::Continue) => i += 1,
                        Err(Stop::Break) => break,
                        Err(e) => return Err(e),
                    }
                }
            }
            Do::Break => return Err(Stop::Break),
            Do::Continue => return Err(Stop::Continue),
            Do::Return => return Err(Stop::Return(v[0])),
        }
    }
    Ok(())
}

#[test]
fn hashes_take_the_same_steps_and_fail_on_the_same_line() {
    let number = |name: &str, other: u64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(other);
    let (seed, programs) = (number("LOOPS_SEED", 1), number("LOOPS", 12));
    let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let file = std::env::temp_dir().join(format!("{NAME}-hashes-{}.{NAME}", std::process::id()));
    let (mut calls, mut early, mut failed, mut long) = (0, 0, 0, 0);
    for program in 0..programs {
        let table = TABLE.map(|n| if n == i64::MIN { "-9223372036854775807 - 1".into() } else { n.to_string() }).join(", ");
        let mut text = format!("const TABLE = [{table}]\n");
        let mut works: Vec<Work> = (0..12).map(|_| Work::new(&mut r)).collect();
        for (k, w) in works.iter_mut().enumerate() {
            let first = text.lines().count() + 1;
            text += &w.text(&format!("f{k}"), first);
            // The steps that a function took also count for the one that called it, however it came back.
            write!(text, "function twice{k}(word: int, n: int, xs: int[]): int {{\n  let sum = 0\n  for (const w of [word, word >> 8]) sum = sum *% 3 +% f{k}(w, n, xs)\n  return sum\n}}\n").unwrap();
        }
        std::fs::write(&file, &text).unwrap();
        let mut s = Script::load(&file).unwrap();
        let mut copied = vec![None; works.len()];
        // First the code that is there at once, then what the background compiler made of it.
        for pass in 0..3 {
            for (k, w) in works.iter().enumerate() {
                for _ in 0..LINES {
                    let any = r.next() as i64;
                    let word = r.of(&[0, 1, 255, 256, 0x4c454e54, -1, -256, i64::MIN, i64::MAX, any, any >> 40]);
                    let n = r.of(&[0, 1, 3, 8, 9, 20, -1, i64::MIN, i64::MIN + 2]);
                    let xs: Vec<i64> = (0..r.of(&[0, 1, 5])).map(|_| r.next() as i64 >> 50).collect();
                    let mut twice = r.below(3) == 0;
                    if twice && copied[k].is_none() {
                        // Found out once. All limits, and the faster code, have to agree with it.
                        let (whole, need) = w.twice(word, n, &xs, 1_000_000, true);
                        s.limit = need;
                        twice = whole.is_ok();
                        if twice { copied[k] = Some(s.call(&format!("twice{k}"), [word.into(), n.into(), xs.clone().into()]).is_ok()); }
                    }
                    let run = |limit| if twice { w.twice(word, n, &xs, limit, copied[k] == Some(true)) } else { w.run(word, n, &xs, limit) };
                    let (whole, need) = run(1_000_000);
                    failed += whole.is_err() as i32;
                    long += (need > 5) as i32;
                    for limit in [0, 1, need - 1, need, need + 1, r.below(need as usize + 1) as i64] {
                        let (want, _) = run(limit);
                        early += (want == Err(Stop::TooLong)) as i32;
                        calls += 1;
                        s.limit = limit;
                        let got = s.call(&format!("{}{k}", if twice { "twice" } else { "f" }), [word.into(), n.into(), xs.clone().into()]);
                        let same = match (&got, want) {
                            (Ok(v), Ok(x)) => v.clone().int() == x,
                            (Err(e), Err(Stop::TooLong)) => e.contains("too long"),
                            (Err(e), Err(Stop::At(line))) => !e.contains("too long") && e.contains(&format!(":{line}: ")),
                            _ => false,
                        };
                        assert!(same, "seed {seed}, program {program}, pass {pass}, twice {twice}: f{k}({word}, {n}, {xs:?}) with {limit} of {need} steps gave {got:?}, not {want:?}\n{text}");
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(120));
        }
    }
    std::fs::remove_file(&file).unwrap();
    println!("seed {seed}: {calls} calls gave what they should, {early} of them ran out of steps, {failed} functions failed on the right line, and {long} took more than 5 steps");
    assert!(early > calls / 6 && failed > 0 && long > calls / 40);
}
