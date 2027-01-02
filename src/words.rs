//! A loop over `s.words()` finds one word at a time instead of making a list of all of them first, which needs memory for each and all at
//! once. This comes after `cores`: a loop whose rounds are shared needs the list, because only that says where the thousandth word is.
use super::{calls, each, size, without_return, LARGE};
use crate::cores::count;
use crate::ir::{Bin, Body, Inst, NO_CALL, R};
use std::collections::HashMap;

/// The library's `words`, and what finds the next word and its end.
pub struct Words<'b> {
    pub list: usize,
    pub word: &'b Body,
    pub end: &'b Body,
}

pub fn body(b: &mut Body, w: &Words) {
    let mut any = false;
    calls(&b.code, &mut |f| any |= f == w.list);
    if any && size(&b.code) + b.regs.len() < LARGE {
        let mut all = Uses { writes: vec![0; b.regs.len()], reads: vec![0; b.regs.len()], ints: HashMap::new() };
        count(&b.code, &mut all.writes, &mut all.reads);
        each(&b.code, &mut |i| if let Inst::Int(r, n) = i { all.ints.insert(*r, *n); });
        block(&mut b.code, &mut b.regs, &all, w);
        b.new_origins();
    }
}

/// Of the whole function, before any change.
struct Uses {
    writes: Vec<u32>,
    reads: Vec<u32>,
    ints: HashMap<R, i64>,
}
impl Uses {
    fn is(&self, r: R, n: i64) -> bool {
        self.writes[r as usize] == 1 && self.ints.get(&r) == Some(&n)
    }
}

fn block(code: &mut Vec<Inst>, regs: &mut Vec<bool>, all: &Uses, w: &Words) {
    for i in code.iter_mut() {
        match i {
            Inst::If(_, x, y) => {
                block(x, regs, all, w);
                block(y, regs, all, w);
            }
            Inst::Loop(x, _) => block(x, regs, all, w),
            _ => {}
        }
    }
    let mut k = 0;
    while k < code.len() {
        if let Inst::Call(out, f, args, _) = &code[k] {
            if let (true, [list], [text]) = (*f == w.list, &out[..], &args[..]) {
                one_by_one(code, k, (*list, *text), regs, all, w);
            }
        }
        k += 1;
    }
}

/// `k` is where the list is made. Changes nothing if the list is used for anything else, or outside of this block.
fn one_by_one(code: &mut Vec<Inst>, k: usize, (list, text): (R, R), regs: &mut Vec<bool>, all: &Uses, w: &Words) -> Option<()> {
    let (writes, reads) = (|r: R| all.writes[r as usize], |r: R| all.reads[r as usize]);
    let mut released = 0;
    each(&code[k..], &mut |i| released += matches!(i, Inst::Runtime(None, "release", r, _) if r[..] == [list]) as u32);
    // The other two are its length and the item.
    if writes(list) != 1 || reads(list) != released + 2 {
        return None;
    }
    let len = code[k..].iter().find_map(|i| if let Inst::Len(n, l) = i { (*l == list).then_some(*n) } else { None })?;
    let (round, item, i, next, one) = code.iter().enumerate().skip(k).find_map(|(j, x)| {
        let Inst::Loop(x, _) = x else { return None };
        let [Inst::Bin(Bin::Lt, c, i, n, _), Inst::If(test, yes, no), Inst::KnownItem(a, l, by, _), Inst::Load(item, from, _),
            Inst::Bin(Bin::AddFast, next, last, one, _), ..] = &x[..] else { return None };
        (*l == list && *n == len && test == c && yes.is_empty() && matches!(no[..], [Inst::Break]) && by == i && from == a && last == i
            && reads(*c) == 1 && reads(*a) == 1).then_some((j, *item, *i, *next, *one))
    })?;
    // From the first item on, and each round goes on to the next one.
    let zero = code[k..round].iter().rev().find_map(|x| if let Inst::Copy(r, z) = x { (*r == i).then_some(*z) } else { None })?;
    let mut moves = 0;
    each(&code[round..=round], &mut |x| moves += matches!(x, Inst::Copy(r, n) if *r == i && *n == next) as u32);
    if [len, item, next].iter().any(|&r| writes(r) != 1) || reads(len) != 1 || reads(i) != 3 || reads(next) != moves || writes(i) != moves + 1
        || !all.is(one, 1) || !all.is(zero, 0) {
        return None;
    }
    let (from, kept) = (regs.len() as R, regs.len() as R + 1);
    let mut more = regs.clone();
    more.extend([false; 2]);
    let mut find = |f: &Body, args: [R; 2], out: R| {
        let first = more.len() as R;
        more.extend(&f.regs);
        let code = without_return(&f.code, &[out], first)?;
        Some((0..).zip(args).map(|(k, a)| Inst::Copy(first + k, a)).chain(code).collect::<Vec<_>>())
    };
    let (mut head, end) = (find(w.word, [list, i], from)?, find(w.end, [list, from], next)?);
    *regs = more;
    let Inst::Loop(x, _) = &mut code[round] else { unreachable!() };
    let rest = x.split_off(5);
    if let Inst::Bin(_, _, i, ..) = &mut x[0] {
        *i = from;
    }
    head.extend(x.drain(..2));
    head.extend(end);
    // The word of the round before stays until here, and the last one as long as the list would.
    head.push(Inst::Runtime(None, "release", vec![kept], NO_CALL));
    head.push(Inst::Runtime(Some(kept), "slice", vec![list, from, next], NO_CALL));
    head.push(Inst::Copy(item, kept));
    head.extend(rest);
    *x = head;
    release(code, list, kept);
    code.splice(k..=k, [
        Inst::Copy(list, text),
        Inst::Runtime(None, "retain", vec![list], NO_CALL),
        Inst::Text(kept, "".into()),
        Inst::Runtime(None, "retain", vec![kept], NO_CALL),
    ]);
    Some(())
}

/// Gives back `kept` wherever the code gives back `list`.
fn release(code: &mut Vec<Inst>, list: R, kept: R) {
    for k in (0..code.len()).rev() {
        match &mut code[k] {
            Inst::If(_, x, y) => {
                release(x, list, kept);
                release(y, list, kept);
            }
            Inst::Loop(x, _) => release(x, list, kept),
            Inst::Runtime(None, "release", r, _) if r[..] == [list] => code.insert(k, Inst::Runtime(None, "release", vec![kept], NO_CALL)),
            _ => {}
        }
    }
}
