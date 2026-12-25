//! A state with lists inside of lists that stays in the code from call to call, through `quick`. The same rule in Rust has to
//! agree after each step, and every older copy has to stay as it was.
use koob::{Gives, Script, Value, NAME};

const CODE: &str = r#"
type Shield = { from: int, left: int, until: int }
type Mark = { from: int, size: int }
type Unit = { alive: boolean, shields: Shield[], marks: Mark[] }
type World = { units: Unit[], now: int }
enum Kind { Shield, Mark, Hit, Turn, Share, Fall, Rise, Break }
type Event = { kind: Kind, unit: int, other: int, a: int }
type Out = { from: int, amount: int }

function start(count: int): World {
  let w: World = { units: [], now: 0 }
  for (let i = 0; i < count; i++) w.units.push({ alive: true, shields: [], marks: [] })
  return w
}
function step(ref w: World, events: Event[]): Out[] {
  let outs: Out[] = []
  w.now++
  for (const e of events) {
    match (e.kind) {
      Shield => w.units[e.unit].shields.push({ from: e.other, left: e.a, until: w.now + e.a % 4 })
      Mark => w.units[e.unit].marks.push({ from: e.other, size: e.a })
      Hit => {
        let left = e.a
        for (const s of w.units[e.unit].shields) {
          const used = Math.min(s.left, left)
          s.left -= used
          left -= used
        }
        outs.push({ from: e.unit, amount: left })
      }
      Turn => {
        let k = 0
        while (k < w.units[e.unit].shields.length) {
          const s = w.units[e.unit].shields[k]
          if (w.now < s.until) { k++ } else {
            w.units[e.unit].shields.splice(k, 1)
            outs.push({ from: s.from, amount: s.left })
          }
        }
      }
      Share => {
        const marks = w.units[e.unit].marks
        for (const m of marks) if (!w.units[e.other].marks.includes(m)) w.units[e.other].marks.push(m)
      }
      Fall => { w.units[e.unit].alive = false; w.units[e.unit].shields = [] }
      Rise => { w.units[e.unit].alive = true; w.units[e.unit].marks = [] }
      Break => outs.push({ from: 0, amount: [1, 2][e.a + 2] })
    }
  }
  return outs
}
function keeps(w: World, more: int): World { return { ...w, now: w.now + more } }
function looks(w: World): int { return w.units.length + w.now }
function receive(events: int[], ref w: World) { w.now += events.length }
function moves(ref w: World) { w.now += 5 }
function parts(ref w: World, ref n: int, by: int): string { n += by; w.now = n; return "n" + n }
function units(w: World): Unit[] { return w.units }
function names(xs: string[]): string[] { return xs.map(x => x + "!").filter(x => x != "b!") }
function count(all: Unit[]): int { return all.sum(u => u.marks.length) }
"#;

koob::cases! {
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Kind { Shield, Mark, Hit, Turn, Share, Fall, Rise, Break }
}
koob::fields! {
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Shield { from: i64, left: i64, until: i64 }
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Mark { from: i64, size: i64 }
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Event { kind: Kind, unit: i64, other: i64, a: i64 }
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Out { from: i64, amount: i64 }
    #[derive(Debug)]
    struct Swapped { amount: i64, from: i64 }
}
#[derive(Clone, PartialEq, Debug)]
struct Unit { alive: bool, shields: Vec<Shield>, marks: Vec<Mark> }
#[derive(Clone, PartialEq, Debug)]
struct World { units: Vec<Unit>, now: i64 }

fn step(w: &mut World, events: &[Event]) -> Vec<Out> {
    let mut outs = vec![];
    w.now += 1;
    let now = w.now;
    for e in events {
        let u = e.unit as usize;
        match e.kind {
            Kind::Shield => w.units[u].shields.push(Shield { from: e.other, left: e.a, until: now + e.a % 4 }),
            Kind::Mark => w.units[u].marks.push(Mark { from: e.other, size: e.a }),
            Kind::Hit => {
                let mut left = e.a;
                for s in &mut w.units[u].shields {
                    let used = s.left.min(left);
                    s.left -= used;
                    left -= used;
                }
                outs.push(Out { from: e.unit, amount: left });
            }
            Kind::Turn => w.units[u].shields.retain(|s| {
                if now >= s.until {
                    outs.push(Out { from: s.from, amount: s.left });
                }
                now < s.until
            }),
            Kind::Share => {
                for m in w.units[u].marks.clone() {
                    if !w.units[e.other as usize].marks.contains(&m) {
                        w.units[e.other as usize].marks.push(m);
                    }
                }
            }
            Kind::Fall => (w.units[u].alive, w.units[u].shields) = (false, vec![]),
            Kind::Rise => (w.units[u].alive, w.units[u].marks) = (true, vec![]),
            Kind::Break => unreachable!(),
        }
    }
    outs
}
fn read(v: &Value) -> World {
    let units = v.read::<bool>("units", "alive").unwrap().into_iter().enumerate().map(|(i, alive)| Unit {
        alive,
        shields: v.read(&format!("units.{i}.shields"), "").unwrap(),
        marks: v.read(&format!("units.{i}.marks"), "").unwrap(),
    });
    World { units: units.collect(), now: v.get("now").unwrap().int() }
}

#[test]
fn state() {
    let dir = std::env::temp_dir().join(format!("state-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("rules.{NAME}")), CODE).unwrap();
    let mut s = Script::load(&dir).unwrap();
    let before = Script::live();
    let mut seed = 7u64;
    let mut dice = |n: u64| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((seed >> 33) % n) as i64
    };
    let (mut kept_all, mut broken, mut most) = (0, 0, 0);
    {
        let go = s.quick::<(Value, &[Event]), (Vec<Out>, Value)>("step").unwrap();
        for round in 0..150 {
            let count = 1 + dice(12);
            let mut world = s.call("start", [count.into()]).unwrap();
            let mut rust = World { units: vec![Unit { alive: true, shields: vec![], marks: vec![] }; count as usize], now: 0 };
            let mut kept = vec![];
            for _ in 0..40 {
                let kinds = [Kind::Shield, Kind::Shield, Kind::Mark, Kind::Mark, Kind::Hit, Kind::Turn, Kind::Turn, Kind::Share, Kind::Fall, Kind::Rise];
                let event = |dice: &mut dyn FnMut(u64) -> i64| Event { kind: kinds[dice(10) as usize], unit: dice(count as u64), other: dice(count as u64), a: dice(30) };
                let mut events: Vec<Event> = (0..dice(6)).map(|_| event(&mut dice)).collect();
                // Without a copy everything changes in place, and with one nothing in the copy may.
                if round % 3 != 0 && dice(2) == 0 {
                    kept.push((world.clone(), rust.clone()));
                }
                if dice(12) == 0 {
                    // A call that fails in the middle of its changes.
                    events.push(Event { kind: Kind::Break, unit: 0, other: 0, a: 0 });
                    let copy = world.clone();
                    let why = go.call((copy, &events)).err().unwrap();
                    assert!(why.contains("there is no item 2"), "{why}");
                    events.pop();
                    assert_eq!(read(&world), rust, "a failed call changed the state");
                    broken += 1;
                }
                let (outs, new) = go.call((world, &events)).unwrap();
                world = new;
                assert_eq!(outs, step(&mut rust, &events), "{events:?}");
                assert_eq!(read(&world), rust, "{events:?}");
                most = most.max(rust.units.iter().map(|u| u.marks.len()).max().unwrap());
            }
            for (value, was) in &kept {
                assert_eq!(read(value), *was, "an older copy changed");
            }
            kept_all += kept.len();
        }
        assert!(kept_all > 1000 && broken > 200 && most > 10, "{kept_all} {broken} {most}");

        // Every way for a whole value to come and go, without and with a second one who holds it.
        let world = s.call("start", [2.into()]).unwrap();
        let receive = s.quick::<(&[i64], Value), Value>("receive").unwrap();
        assert_eq!(read(&receive.call((&[1, 2], world.clone())).unwrap()).now, 2);
        assert_eq!(read(&receive.call((&[], world.clone())).unwrap()).now, 0);
        let keeps = s.quick::<(Value, i64), Value>("keeps").unwrap();
        assert_eq!(read(&keeps.call((world.clone(), 3)).unwrap()).now, 3);
        assert_eq!(s.quick::<Value, i64>("looks").unwrap().call(world.clone()).unwrap(), 2);
        assert_eq!(read(&s.quick::<Value, Value>("moves").unwrap().call(world.clone()).unwrap()).now, 5);
        let (text, new, n) = s.quick::<(Value, i64, i64), (String, Value, i64)>("parts").unwrap().call((world.clone(), 4, 2)).unwrap();
        assert_eq!((text.as_str(), read(&new).now, n), ("n6", 6, 6));
        let units = s.quick::<Value, Value>("units").unwrap().call(new).unwrap();
        assert_eq!((units.len_at("").unwrap(), s.quick::<Value, i64>("count").unwrap().call(units).unwrap()), (2, 0));
        let names = s.quick::<&[String], Vec<String>>("names").unwrap();
        assert_eq!(names.call(&["a".into(), "b".into(), "é".into()]).unwrap(), ["a!", "é!"]);
        assert_eq!(names.call(&[]).unwrap(), Vec::<String>::new());
        assert_eq!(read(&world).now, 0);

        // What doesn't fit is refused before the first call.
        fn why<T: Gives>(s: &Script) -> String {
            s.quick::<(Value, &[Event]), T>("step").err().unwrap()
        }
        assert_eq!(why::<Value>(&s), "`step` returns [List, List, Int], and not [List]");
        assert_eq!(why::<(Vec<Swapped>, Value)>(&s), "`step` returns a list: Out has `from` where Rust has `amount`");
        assert_eq!(why::<(Vec<Out>, Vec<Out>)>(&s), "`step` returns [List, List, Int], and not [List, List]");
        assert_eq!(s.quick::<Value, Value>("start").err().unwrap(), "`start` takes int where Rust has a `Value`, which stands for a whole struct, enum, list or map");
        assert_eq!(s.quick::<(Value, i64), (Value, Value, i64)>("parts").err().unwrap(), "`parts` takes [List, Int, Int, Int], and not [List, Int, Int]");
        assert_eq!(s.call("step", [world.clone(), Value::List(vec![])]).err().unwrap(), "`step` gives back 2 values, and only `quick` can take more than one");
        // A value of another type goes nowhere, and neither does a number.
        let other = s.quick::<Value, i64>("count").unwrap();
        for bad in [world.clone(), 3.into(), Value::List(vec![])] {
            assert!(other.call(bad).err().unwrap().starts_with("a `Value` here isn't what the function takes"));
        }

        // The memory of the old code goes with it, so this counts before.
        drop(world);
        assert_eq!(Script::live(), before, "something is left in memory");
        let world = s.call("start", [2.into()]).unwrap();

        // A value of the old code needs `adopt`, and the old function still takes it.
        std::fs::write(dir.join(format!("rules.{NAME}")), CODE.replace("w.now += 5", "w.now += 6 ")).unwrap();
        assert!(s.reload().unwrap());
        let receive = s.quick::<(&[i64], Value), Value>("receive").unwrap();
        assert!(receive.call((&[], world.clone())).err().unwrap().contains("another version"));
        let moves = s.quick::<Value, Value>("moves").unwrap();
        assert!(moves.call(world.clone()).err().unwrap().contains("another version"));
        assert_eq!(read(&moves.call(s.adopt(&world).unwrap()).unwrap()).now, 6);
        assert_eq!(go.call((world.clone(), &[])).unwrap().0, []);
    }
    assert_eq!(Script::live(), before, "something is left in memory");
    std::fs::remove_dir_all(dir).unwrap();
}
