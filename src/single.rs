//! With `const FLOAT_BITS = 32`, each step is worked out with 64 bits and then rounded. This finds
//! the registers that only ever hold numbers of 32 bits, and lets one instruction of 32 bits take
//! the place of both steps where all it needs is in such registers. For + - * / and sqrt, that has
//! the same result to the last bit, because 64 bits have more than twice as many digits as 32.
use crate::check::Cell;
use crate::ir::{Bin, Body, Inst, Un, R};
use crate::opt::{each, registers};

pub fn program<'a>(bodies: impl Iterator<Item = &'a mut Body>, first: usize, chunks: &mut [Body]) {
    for b in bodies {
        body(b, &[]);
        inside(b, first, chunks);
    }
}
/// Each chunk belongs to one Cores instruction. Its arguments travel
/// in 64-bit slots, but some are already rounded in the caller.
fn inside(b: &Body, first: usize, chunks: &mut [Body]) {
    let mut found = vec![];
    each(&b.code, &mut |i| {
        if let Inst::Cores { f, args, .. } = i {
            found.push((*f - first, args.iter().map(|&r| b.is_single(r)).collect::<Vec<_>>()));
        }
    });
    for (k, rounded) in found {
        body(&mut chunks[k], &rounded);
        // One that makes lists can have others in it.
        let chunk = chunks[k].clone();
        inside(&chunk, first, chunks);
    }
}

fn body(b: &mut Body, rounded: &[bool]) {
    let (mut writes, mut reads) = (vec![0u32; b.regs.len()], vec![0u32; b.regs.len()]);
    count(&mut b.code, &mut writes, &mut reads);
    // All, until something else is written into them. What a function takes and returns is rounded.
    let mut single = b.regs.clone();
    loop {
        let mut changed = false;
        each(&b.code, &mut |i| {
            let mut wide = |r: &R| changed |= std::mem::replace(&mut single[*r as usize], false);
            match i {
                Inst::Float(r, n) if (*n as f32 as f64).to_bits() != n.to_bits() => wide(r),
                // Register zero is the argument area in cores::chunk.
                Inst::Load(_, 0, s) if s.cell == Cell::Float && rounded.get(s.from as usize / 8) == Some(&true) => {}
                Inst::Load(r, _, s) if s.cell != Cell::Single => wide(r),
                Inst::Bin(Bin::FMin | Bin::FMax, r, x, y, _) => if !single[*x as usize] || !single[*y as usize] {
                    changed |= std::mem::replace(&mut single[*r as usize], false);
                },
                Inst::Bin(_, r, ..) | Inst::Runtime(Some(r), ..) | Inst::Un(Un::Sqrt | Un::ToFloat, r, _) => wide(r),
                Inst::Cores { outs, .. } => outs.iter().for_each(wide),
                Inst::Copy(r, a) | Inst::Un(Un::FNeg | Un::FAbs | Un::Floor | Un::Ceil, r, a) if !single[*a as usize] => {
                    changed |= std::mem::replace(&mut single[*r as usize], false);
                }
                _ => {}
            }
        });
        if !changed {
            break;
        }
    }
    b.code = join(std::mem::take(&mut b.code), &single, &|r| writes[r as usize] == 1 && reads[r as usize] == 1);
    b.single = single;
}

fn count(code: &mut [Inst], writes: &mut [u32], reads: &mut [u32]) {
    for i in code {
        registers(i, &mut |r, written| if written { writes[*r as usize] += 1 } else { reads[*r as usize] += 1 });
        match i {
            Inst::If(_, x, y) => {
                count(x, writes, reads);
                count(y, writes, reads);
            }
            Inst::Loop(x, _) => count(x, writes, reads),
            _ => {}
        }
    }
}

/// Puts a step and its rounding together. `once` says whether a register is written and read once.
fn join(code: Vec<Inst>, single: &[bool], once: &impl Fn(R) -> bool) -> Vec<Inst> {
    let is = |r: R| single[r as usize];
    let mut out: Vec<Inst> = Vec::with_capacity(code.len());
    for i in code {
        let next = match i {
            Inst::If(c, x, y) => Inst::If(c, join(x, single, once), join(y, single, once)),
            Inst::Loop(x, at) => Inst::Loop(join(x, single, once), at),
            Inst::Un(Un::Round, r, t) if is(r) && is(t) => Inst::Copy(r, t),
            // The step is almost always right in front of its rounding.
            Inst::Un(Un::Round, r, t) if is(r) && once(t) => match out.last() {
                Some(&Inst::Bin(op @ (Bin::FAdd | Bin::FSub | Bin::FMul | Bin::FDiv), s, a, b, loc)) if s == t && is(a) && is(b) => {
                    out.pop();
                    Inst::Bin(op, r, a, b, loc)
                }
                Some(&Inst::Un(Un::Sqrt, s, a)) if s == t && is(a) => {
                    out.pop();
                    Inst::Un(Un::Sqrt, r, a)
                }
                _ => i,
            },
            i => i,
        };
        out.push(next);
    }
    out
}
