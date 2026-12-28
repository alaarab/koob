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
