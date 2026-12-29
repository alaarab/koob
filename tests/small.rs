//! Small lists that stay in one function don't need the heap. Nothing else may show that: not after an edit, not from
//! another thread, not in how deep a call can go, and not in how many steps it takes once a loop was compiled again.
use koob::{Script, NAME};

fn code(kinds: usize) -> String {
    let zeros = vec!["0"; kinds].join(", ");
    format!("type World = {{ hp: int, seen: int[] }}
function start(): World {{ return {{ hp: 7, seen: [] }} }}
function step(w: World, n: int): World {{
  let sums = [{zeros}]
  for (let i = 0; i < n; i++) sums[i % {kinds}] += i + w.hp
  const old = sums
  sums[0] = 1
  let odd: int[] = []
  for (const s of old) if (s % 2 == 1) odd.push(s)
  return {{ hp: w.hp + odd.length + sums[1], seen: old }}
}}
function down(n: int): int {{
  let four = [n, n + 1, n + 2, n + 3]
  four[n & 3]++
  return n == 0 ? 0 : (down(n - 1) + four[(n + 1) & 3]) % 1000
}}
")
}

fn least(s: &mut Script) -> i64 {
    let (mut low, mut high) = (0, 1_000_000);
    while low < high {
        s.limit = (low + high) / 2;
        let world = s.call("start", []).unwrap();
        match s.call("step", [world, 300.into()]) {
            Ok(_) => high = s.limit,
            Err(e) => {
                assert!(e.contains("too long"), "{e}");
                low = s.limit + 1;
            }
        }
    }
    s.limit = 1_000_000_000;
    low
}

/// What `step` gives, worked out here.
fn want(hp: i64, n: i64, kinds: usize) -> (i64, Vec<i64>) {
    let mut sums = vec![0; kinds];
    (0..n).for_each(|i| sums[i as usize % kinds] += i + hp);
    (hp + sums.iter().filter(|s| *s % 2 == 1).count() as i64 + sums[1], sums)
}

#[test]
fn small_lists_stay_right_through_edits_and_faster_code() {
    let folder = std::env::temp_dir().join(format!("{NAME}-small-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join(format!("main.{NAME}"));
    std::fs::write(&file, code(4)).unwrap();
    let mut s = Script::load(&folder).unwrap();
    let mut world = s.call("start", []).unwrap();
    // A table that gets too large for the frame, and back.
    for kinds in [4, 16, 100, 5, 64, 65] {
        std::fs::write(&file, code(kinds)).unwrap();
        s.reload().unwrap();
        world = s.adopt(&world).unwrap();
        let first = least(&mut s);
        for round in 0..200 {
            let (hp, sums) = want(world.get("hp").unwrap().int(), round, kinds);
            world = s.call("step", [world, round.into()]).unwrap();
            assert_eq!(world.get("hp").unwrap().int(), hp, "{kinds} kinds, round {round}");
            assert_eq!(world.get("seen").unwrap().slice::<i64>("").unwrap(), sums, "{kinds} kinds, round {round}");
            world.set("hp", hp % 1000).unwrap();
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(least(&mut s), first, "{kinds} kinds: steps after many calls, and those of the first");
        let bytes = world.save().unwrap();
        world = s.restore(&bytes).unwrap();
    }
    // As deep as without a table in each call.
    assert!(s.call("down", [10_000.into()]).unwrap().int() < 1000);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Each loop inside of another one adds to the work of the compiler, and doesn't multiply it.
#[test]
fn many_loops_inside_of_each_other_compile_soon() {
    let file = std::env::temp_dir().join(format!("{NAME}-nested-{}.{NAME}", std::process::id()));
    let open: String = (0..40).map(|k| format!("for (let i{k} = 0; i{k} < n; i{k}++) {{ let t{k} = [i{k}, n]\nt{k}[0] += sums[1]\nsums[i{k} & 1] += t{k}[0]\n")).collect();
    std::fs::write(&file, format!("function nest(n: int): int {{ let sums = [1, 2]\n{open}{}return sums[0] + sums[1] }}", "}".repeat(40))).unwrap();
    let start = std::time::Instant::now();
    let s = Script::load(&file).unwrap();
    assert_eq!(s.call("nest", [1.into()]).unwrap().int(), 3 + 40 * 2);
    std::fs::remove_file(&file).unwrap();
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}

// ---- Loops over small lists, at each step limit ----

/// Random numbers that are the same on every computer.
struct Random(u64);
impl Random {
    fn below(&mut self, n: i64) -> i64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) % n as u64) as i64
    }
}

/// What a round looks at. `t` has four items, and `g` grows.
#[derive(Clone, Copy)]
enum Test {
    At(i64),
    Rest(i64),
    Longer(i64),
    Item(i64),
}
#[derive(Clone, Copy)]
enum Step {
    Add(i64),
    /// Fails if `i` is too far from the number.
    AddAt(i64),
    Push(i64),
    PushIf(Test),
    Pop(i64),
    /// Fails while the list is short.
    Read(i64),
    /// Fails if `i` is the number.
    Divide(i64),
    Keep,
    /// Another name for the list that grows.
    KeepAll,
    Reset(i64),
    Mix,
    Break(Test),
    Continue(Test),
    Return(Test),
}
impl Test {
    fn new(r: &mut Random) -> Test {
        match r.below(4) {
            0 => Test::At(r.below(70)),
            1 => Test::Rest(r.below(9)),
            2 => Test::Longer(r.below(45)),
            _ => Test::Item(r.below(300)),
        }
    }
    fn text(self) -> String {
        match self {
            Test::At(k) => format!("i == {k}"),
            Test::Rest(k) => format!("seen % 9 == {k}"),
            Test::Longer(k) => format!("g.length > {k}"),
            Test::Item(k) => format!("i > 3 && t[i & 3] > {k}"),
        }
    }
}
impl Step {
    fn new(r: &mut Random) -> Step {
        match r.below(17) {
            0 | 1 => Step::Add(r.below(9)),
            2 => Step::AddAt(r.below(6)),
            3 | 4 => Step::Push(r.below(9)),
            5 => Step::PushIf(Test::new(r)),
            6 => Step::Pop(r.below(40)),
            7 => Step::Read(1 + r.below(3)),
            8 => Step::Divide(r.below(90)),
            9 | 10 => Step::Keep,
            11 => Step::Reset(r.below(9)),
            12 => Step::Mix,
            13 => Step::Break(Test::new(r)),
            14 => Step::Continue(Test::new(r)),
            15 => Step::KeepAll,
            _ => Step::Return(Test::new(r)),
        }
    }
    fn text(self) -> String {
        match self {
            Step::Add(k) => format!("t[i & 3] += i + {k}"),
            Step::AddAt(k) => format!("if (i > 20) t[i - 20 - {k}]++"),
            Step::Push(k) => format!("g.push(i + {k})"),
            Step::PushIf(c) => format!("if ({}) g.push(seen)", c.text()),
            Step::Pop(k) => format!("if (g.length > {k}) g.pop()"),
            Step::Read(k) => format!("seen = (seen + g[i % {k}]) % 10007"),
            Step::Divide(k) => format!("seen += Math.trunc(100 / (i - {k}))"),
            Step::Keep => "old = t".into(),
            Step::KeepAll => "all = g".into(),
            Step::Reset(k) => format!("t = [i, {k}, seen, 1]"),
            Step::Mix => "seen = (seen * 7 + old[i & 3] + t[1] + g.length) % 10007".into(),
            Step::Break(c) => format!("if ({}) break", c.text()),
            Step::Continue(c) => format!("if ({}) continue", c.text()),
            Step::Return(c) => format!("if ({}) return seen", c.text()),
        }
    }
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum Stop {
    TooLong,
    /// The line in the function where a check fails.
    At(usize),
}
/// A function with a loop inside of another one, if `outer` says so. The lists are made anew in each round of that.
#[derive(Clone)]
struct Work {
    outer: bool,
    /// The loop ends at `n`, or at this number.
    end: Option<i64>,
    steps: Vec<Step>,
}
impl Work {
    fn new(r: &mut Random) -> Work {
        let end = (r.below(3) == 0).then(|| 1 + r.below(80));
        Work { outer: r.below(2) == 0, end, steps: (0..1 + r.below(6)).map(|_| Step::new(r)).collect() }
    }
    fn text(&self, name: &str) -> String {
        let rounds = if self.outer { "3" } else { "1" };
        let end = self.end.map_or("n".into(), |n| n.to_string());
        let steps: String = self.steps.iter().map(|s| format!("{}\n", s.text())).collect();
        format!("function {name}(from: int, n: int): int {{\nlet seen = n\nfor (let r = 0; r < {rounds}; r++) {{\nlet t = [r, 2, 3, 4]\nlet old = t\nlet g: int[] = []\nlet all = g\nfor (let i = from; i < {end}; i++) {{\n{steps}}}\nseen = (seen * 31 + t[0] + t[1] * 3 + t[2] * 5 + t[3] * 7 + old[0] + old[1] + old[2] + old[3] + g.length) % 10007\nif (g.length > 0) seen += g[g.length - 1]\nfor (const x of all) seen = (seen * 3 + x) % 10007\n}}\nreturn seen\n}}\n")
    }
    /// What the function gives if it may take so many steps, and how many it took.
    fn run(&self, from: i64, n: i64, limit: i64) -> (Result<i64, Stop>, i64) {
        let mut left = limit;
        let got = self.rounds(from, n, &mut left);
        (got, limit - left)
    }
    fn rounds(&self, from: i64, n: i64, left: &mut i64) -> Result<i64, Stop> {
        // The call, each round, and the look at the limit after the last one.
        fn step(left: &mut i64) -> Result<(), Stop> {
            *left -= 1;
            if *left < 0 { Err(Stop::TooLong) } else { Ok(()) }
        }
        step(left)?;
        let mut seen = n;
        for r in 0..if self.outer { 3 } else { 1 } {
            step(left)?;
            let mut t = [r, 2, 3, 4];
            let (mut old, mut g, mut all) = (t, vec![], vec![]);
            let mut i = from;
            'rounds: loop {
                step(left)?;
                if i >= self.end.unwrap_or(n) { break; }
                let at = (i & 3) as usize;
                let holds = |c: Test, seen: i64, t: &[i64; 4], g: &Vec<i64>| match c {
                    Test::At(k) => i == k,
                    Test::Rest(k) => seen % 9 == k,
                    Test::Longer(k) => g.len() as i64 > k,
                    Test::Item(k) => i > 3 && t[at] > k,
                };
                for (line, s) in self.steps.iter().enumerate() {
                    let fails = Stop::At(9 + line);
                    match *s {
                        Step::Add(k) => t[at] += i + k,
                        Step::AddAt(k) => if i > 20 { *usize::try_from(i - 20 - k).ok().and_then(|x| t.get_mut(x)).ok_or(fails)? += 1 },
                        Step::Push(k) => g.push(i + k),
                        Step::PushIf(c) => if holds(c, seen, &t, &g) { g.push(seen) },
                        Step::Pop(k) => if g.len() as i64 > k { g.pop(); },
                        Step::Read(k) => seen = (seen + usize::try_from(i % k).ok().and_then(|x| g.get(x)).ok_or(fails)?) % 10007,
                        Step::Divide(k) => seen += 100i64.checked_div(i - k).ok_or(fails)?,
                        Step::Keep => old = t,
                        Step::KeepAll => all.clone_from(&g),
                        Step::Reset(k) => t = [i, k, seen, 1],
                        Step::Mix => seen = (seen * 7 + old[at] + t[1] + g.len() as i64) % 10007,
                        Step::Break(c) => if holds(c, seen, &t, &g) { break 'rounds },
                        Step::Continue(c) => if holds(c, seen, &t, &g) { i += 1; continue 'rounds },
                        Step::Return(c) => if holds(c, seen, &t, &g) { return Ok(seen) },
                    }
                }
                i += 1;
            }
            seen = (seen * 31 + t[0] + t[1] * 3 + t[2] * 5 + t[3] * 7 + old.iter().sum::<i64>() + g.len() as i64) % 10007;
            seen += g.last().unwrap_or(&0);
            for x in &all {
                step(left)?;
                seen = (seen * 3 + x) % 10007;
            }
            step(left)?;
        }
        // The look at the end of the rounds outside.
        step(left)?;
        Ok(seen)
    }
}

/// Such a loop counts its steps once, wherever it is left, and its lists are in the frame until they are too long for it. Each
/// way out, each failure and each limit has to come out as it does here, before and after an edit and with the faster code.
#[test]
fn loops_over_small_lists_stop_at_the_right_step() {
    let number = |name: &str, other: u64| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(other);
    let (seed, programs) = (number("LOOPS_SEED", 1), number("LOOPS", 6));
    let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let file = std::env::temp_dir().join(format!("{NAME}-loops-{}.{NAME}", std::process::id()));
    let (mut calls, mut early, mut failed) = (0, 0, 0);
    for program in 0..programs {
        let mut works: Vec<Work> = (0..12).map(|_| Work::new(&mut r)).collect();
        let write = |works: &[Work]| {
            let text: String = works.iter().enumerate().map(|(k, w)| w.text(&format!("f{k}"))).collect();
            std::fs::write(&file, &text).unwrap();
            text
        };
        write(&works);
        let mut s = Script::load(&file).unwrap();
        for edit in 0..3 {
            if edit > 0 {
                // One step of each function changes, or goes, and the same script goes on with that.
                for w in &mut works {
                    let k = r.below(w.steps.len() as i64) as usize;
                    if w.steps.len() > 1 && r.below(3) == 0 { w.steps.remove(k); } else { w.steps[k] = Step::new(&mut r) }
                }
                write(&works);
                s.reload().unwrap();
            }
            // First the code that is there at once, then what the background compiler made of it.
            for pass in 0..3 {
                let mut first = 1;
                for (k, w) in works.iter().enumerate() {
                    let lines = w.text("f").lines().count();
                    for _ in 0..4 {
                        let (from, n) = ([0, 0, 0, 3, -2][r.below(5) as usize], [0, 1, 7, 33, 34, 70][r.below(6) as usize]);
                        let (whole, need) = w.run(from, n, 1_000_000);
                        failed += whole.is_err() as i32;
                        for limit in [0, 1, need - 1, need, need + 1, r.below(need + 1), r.below(need + 1)] {
                            let (want, _) = w.run(from, n, limit);
                            early += (want == Err(Stop::TooLong)) as i32;
                            calls += 1;
                            s.limit = limit;
                            let got = s.call(&format!("f{k}"), [from.into(), n.into()]);
                            let same = match (&got, want) {
                                (Ok(v), Ok(x)) => v.clone().int() == x,
                                (Err(e), Err(Stop::TooLong)) => e.contains("too long"),
                                (Err(e), Err(Stop::At(line))) => !e.contains("too long") && e.contains(&format!(":{}: ", first + line - 1)),
                                _ => false,
                            };
                            assert!(same, "seed {seed}, program {program}, edit {edit}, pass {pass}: f{k}({from}, {n}) with {limit} of {need} steps gave {got:?}, not {want:?}\n{}", w.text("f"));
                        }
                    }
                    first += lines;
                }
                std::thread::sleep(std::time::Duration::from_millis(120));
            }
        }
    }
    std::fs::remove_file(&file).unwrap();
    println!("seed {seed}: {calls} calls took the steps that they should, {early} of them ran out, and {failed} of the functions failed on the right line");
    assert!(early > calls / 5 && failed > 0);
}

#[test]
fn filtering_a_field_keeps_the_old_items_until_the_last_read() {
    let file = std::env::temp_dir().join(format!("{NAME}-filter-{}.{NAME}", std::process::id()));
    std::fs::write(&file, "type Row = { xs: int[] }
function run(n: int): int {
  let rows: Row[] = []
  for (let i = 0; i < n; i++) rows.push({ xs: [n, 3, 5, 4] })
  for (const row of rows) {
    row.xs = row.xs.filter(x => x > n)
    row.xs = row.xs.filter(x => x > row.xs[0])
  }
  return rows[0].xs.length
}
function fail(n: int): int {
  let rows: Row[] = []
  for (let i = 0; i < n; i++) rows.push({ xs: [n, 3, 5, 4] })
  for (const row of rows) row.xs = row.xs.filter(x => 5 % (x - 4) > 0)
  return rows[0].xs.length
}").unwrap();
    let mut s = Script::load(&file).unwrap();
    for _ in 0..40 {
        s.limit = 100;
        let error = s.call("fail", [1.into()]).unwrap_err();
        assert!(error.contains(":14: "), "{error}");
        // The call and the last check of each loop also take a step.
        for limit in 1..=14 {
            s.limit = limit;
            let result = s.call("run", [1.into()]);
            if limit < 14 {
                assert!(result.unwrap_err().contains("too long"));
            } else {
                assert_eq!(result.unwrap().int(), 2);
            }
        }
    }
    std::fs::remove_file(&file).unwrap();
}

#[test]
fn filtering_records_charges_each_item_once_including_the_first_miss() {
    let file = std::env::temp_dir().join(format!("{NAME}-prefix-{}.{NAME}", std::process::id()));
    std::fs::write(&file, "
        type Point = { key: int, on: boolean }
        type Row = { ps: Point[] }
        function run(n: int): int {
            let rows: Row[] = []
            for (let i = 0; i < 1; i++) rows.push({ ps: [{ key: 3, on: true }, { key: 1, on: false }, { key: 4, on: true }] })
            for (const r of rows) r.ps = r.ps.filter(p => p.key > n)
            return rows[0].ps.length
        }
    ").unwrap();
    let mut s = Script::load(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    for _ in 0..24 {
        for (n, kept) in [(0, 3), (1, 2), (3, 1), (4, 0)] {
            // The call, two one-item loops and a three-item filter.
            s.limit = 8;
            assert!(s.call("run", [n.into()]).unwrap_err().contains("too long"));
            s.limit = 9;
            assert_eq!(s.call("run", [n.into()]).unwrap().int(), kept);
        }
    }
}
