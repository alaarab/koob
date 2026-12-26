//! The rule in state.koob, in ordinary Rust, and a race between the two.
use koob::{Script, Value};
use std::time::Instant;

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

fn dice(seed: &mut u64, n: u64) -> i64 {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    ((*seed >> 33) % n) as i64
}
fn sum(outs: &[Out]) -> i64 {
    outs.iter().map(|o| o.amount).sum()
}
/// Nanoseconds for a tick, the fastest of a few runs. Each run has to give the same.
struct Race<'a> {
    ticks: &'a [Vec<Event>],
    best: Vec<(String, f64)>,
    sum: Option<i64>,
}
impl Race<'_> {
    fn run(&mut self, name: String, mut tick: impl FnMut(&[Event]) -> i64) {
        let t = Instant::now();
        let sum = self.ticks.iter().map(|e| tick(e)).sum();
        let ns = t.elapsed().as_nanos() as f64 / self.ticks.len() as f64;
        assert_eq!(*self.sum.get_or_insert(sum), sum, "{name} differs");
        match self.best.iter_mut().find(|b| b.0 == name) {
            Some(b) => b.1 = b.1.min(ns),
            None => self.best.push((name, ns)),
        }
    }
}

/// A state with lists inside of lists, changed by a few events at a time: in place, and with the state before it kept.
pub fn race(rules: &[(&str, Script)]) {
    for units in [72, 1000] {
        let mut seed = 7;
        let kinds = [Kind::Shield, Kind::Mark, Kind::Hit, Kind::Turn, Kind::Turn, Kind::Hit, Kind::Share, Kind::Fall, Kind::Rise];
        let mut event = |_| Event { kind: kinds[dice(&mut seed, 9) as usize], unit: dice(&mut seed, units), other: dice(&mut seed, units), a: dice(&mut seed, 30) };
        let ticks: Vec<Vec<Event>> = (0..20_000).map(|i| (0..1 + i % 3).map(&mut event).collect()).collect();
        let mut race = Race { ticks: &ticks, best: vec![], sum: None };
        let fresh = || World { units: vec![Unit { alive: true, shields: vec![], marks: vec![] }; units as usize], now: 0 };
        for _ in 0..15 {
            let mut w = fresh();
            race.run("Rust".into(), |e| sum(&step(&mut w, e)));
            let mut w = fresh();
            race.run("Rust, old state kept".into(), |e| {
                let old = w.clone();
                let n = sum(&step(&mut w, e));
                std::hint::black_box(&old);
                n
            });
            for (how, s) in rules {
                let go = s.quick::<(Value, &[Event]), (Vec<Out>, Value)>("step").unwrap();
                let mut w = s.call("begin", [(units as i64).into()]).unwrap();
                race.run(format!("Koob, {how}"), |e| {
                    let (o, n) = go.call((std::mem::replace(&mut w, Value::Unit), e)).unwrap();
                    w = n;
                    sum(&o)
                });
                let mut w = s.call("begin", [(units as i64).into()]).unwrap();
                race.run(format!("Koob, {how}, old state kept"), |e| {
                    let old = w.clone();
                    let (o, n) = go.call((std::mem::replace(&mut w, Value::Unit), e)).unwrap();
                    w = n;
                    drop(old);
                    sum(&o)
                });
            }
        }
        for (name, ns) in race.best {
            println!("{units} units, {name}: {ns:.0} ns a tick");
        }
    }
}
