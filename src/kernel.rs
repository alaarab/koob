//! A Rust slice is never a Koob list. Only length and checked item reads
//! may see its address. Prove this on the lowered rule, then again on the
//! exact registers sent to both backends after inlining and optimization.
use crate::check::{Program, Ty};
use crate::ir::{Body, Inst, Locs, Lower, R, Spot};
use crate::project::Project;
use crate::{opt, Cell, Declarations, Row};
use std::path::Path;

pub(crate) struct Kernel {
    pub funcs: Vec<usize>,
    pub bodies: Vec<Body>,
    pub locs: Locs,
}

pub(crate) fn compile<T: Row, U>(path: &Path, name: &str, emit: impl FnOnce(&Program, Kernel) -> U) -> Result<U, String> {
    let mut project = Project::open(&path.to_string_lossy(), false);
    let mut types = Declarations::default();
    types.row::<T>()?;
    let source = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    project.add(&path.to_string_lossy(), &(source + "\n" + &types.source()));
    let mut result = None;
    project.checked(|p| {
        result = Some(prepare::<T>(p, name).map(|k| emit(p, k)));
    })?;
    result.unwrap()
}

fn prepare<T: Row>(p: &Program, name: &str) -> Result<Kernel, String> {
    let entry = (0..p.funcs.len()).find(|&i| p.entry_name(i) == Some(name))
        .ok_or_else(|| format!("missing row rule `{name}`"))?;
    let sig = &p.signatures[entry];
    let wrong = || format!("expected function {name}(rows: {}[], indices: int[], i: int): int with read-only slices and no effects", T::NAME);
    let [(_, Ty::List(rows), false), (_, Ty::List(indices), false), (_, Ty::Int, _)] = sig.params[..] else {
        return Err(wrong());
    };
    if p.types.item(indices) != Ty::Int || sig.ret != Ty::Int || !sig.refs.is_empty() || p.funcs[entry].1.uses != 0 {
        return Err(wrong());
    }
    let Ty::Struct(s) = p.types.item(rows) else { return Err(wrong()) };
    let ty = &p.types.structs[s as usize];
    if p.names.get(ty.name) != T::NAME || ty.fields.len() != T::FIELDS.len() { return Err(wrong()) }
    let stride = size_of::<T>();
    if stride == 0 || stride > i32::MAX as usize { return Err("invalid Rust row size".into()) }
    for (slot, ((field, t, at), f)) in ty.fields.iter().zip(T::FIELDS).enumerate() {
        let expected = match f.kind {
            Cell::Int => Ty::Int,
            Cell::Byte => Ty::Bool,
            Cell::Single => Ty::Float,
            Cell::Float if !p.single => Ty::Float,
            Cell::Float => return Err("use f32 fields with FLOAT_BITS = 32".into()),
        };
        if p.names.get(*field) != f.name || *t != expected || *at != slot { return Err(wrong()) }
    }
    let mut locs = Locs::default();
    locs.0.push((p.funcs[entry].0, p.funcs[entry].1.line));
    // Only emit reachable functions. No ordinary Koob call can enter the
    // special ABI, including by recursion or through a function parameter.
    let mut funcs = vec![entry];
    let mut seen = std::collections::HashSet::from([entry]);
    let mut bodies = vec![];
    while bodies.len() < funcs.len() {
        let i = funcs[bodies.len()];
        let body = Lower::func(p, &mut locs, i);
        let mut recursive = false;
        opt::each(&body.code, &mut |inst| {
            if let Inst::Call(_, f, ..) = inst {
                recursive |= *f == entry;
                if seen.insert(*f) { funcs.push(*f); }
            }
        });
        if recursive { return Err(format!("only Rust can call the row rule `{name}`")) }
        bodies.push(body);
    }
    let layout = p.layout(rows);
    let check = |b: &mut Body, emit| {
        let mut uses = Uses { read: vec![false; b.regs.len()], kinds: vec![None; b.regs.len()], written: vec![0; b.regs.len()] };
        uses.kinds[0] = Some(Kind::Slice(rows));
        uses.kinds[1] = Some(Kind::Slice(indices));
        uses.visit(&mut b.code, &mut |inst, uses| {
            opt::registers(inst, &mut |r, write| uses.written[*r as usize] += write as usize);
            Ok(())
        })?;
        if uses.written[0] != 0 || uses.written[1] != 0 { return Err(wrong()) }
        uses.visit(&mut b.code, &mut |inst, uses| {
            // A read before the sole definition could carry a pointer around a loop.
            opt::registers(inst, &mut |r, write| if !write { uses.read[*r as usize] = true; });
            let kind = |r: R| uses.kinds[r as usize];
            let bad = || "borrowed slices allow only length, iteration and indexed reads".to_string();
            let plain = |r| if kind(r).is_none() { Ok(()) } else { Err(bad()) };
            match *inst {
                Inst::Copy(to, from) if kind(from).is_some() => {
                    uses.mark(to, kind(from).unwrap())?;
                }
                Inst::Len(to, list) if matches!(kind(list), Some(Kind::Slice(_))) => {
                    plain(to)?;
                    if emit { *inst = Inst::Load(to, list, Spot { list: rows, from: 8, cell: Cell::Int }); }
                }
                Inst::Item(to, list, index, ..) | Inst::KnownItem(to, list, index, _) if kind(list).is_some() => {
                    let Some(Kind::Slice(l)) = kind(list) else { return Err(bad()) };
                    plain(index)?;
                    uses.mark(to, Kind::Item(l))?;
                    if emit {
                        let loc = if let Inst::Item(_, _, _, _, loc) = *inst { loc } else { 0 };
                        *inst = Inst::Row(to, list, index, if l == rows { stride as u32 } else { 8 }, loc);
                    }
                }
                Inst::Load(to, from, ref mut spot) if kind(from).is_some() => {
                    plain(to)?;
                    if kind(from) != Some(Kind::Item(spot.list)) { return Err(bad()) }
                    if spot.list == rows {
                        let slot = layout.cells.iter().position(|c| *c == (spot.from, spot.cell)).ok_or_else(bad)?;
                        let f = T::FIELDS[slot];
                        if emit {
                            spot.from = f.offset as u32;
                            spot.cell = f.kind;
                        }
                    } else if spot.from != 0 || spot.cell != Cell::Int { return Err(bad()) }
                }
                _ => {
                    let mut ok = true;
                    opt::registers(inst, &mut |r, _| ok &= kind(*r).is_none());
                    if !ok { return Err(bad()) }
                }
            }
            Ok(())
        })
    };
    check(&mut bodies[0], false)?;
    let (mut bodies, funcs) = opt::program(p, &mut locs, &funcs, bodies, &mut [], |i| i == entry, false);
    check(&mut bodies[0], true)?;
    Ok(Kernel { funcs, bodies, locs })
}

#[derive(Clone, Copy, PartialEq)]
enum Kind { Slice(u32), Item(u32) }
struct Uses {
    read: Vec<bool>,
    kinds: Vec<Option<Kind>>,
    written: Vec<usize>,
}

impl Uses {
    fn mark(&mut self, r: R, kind: Kind) -> Result<(), String> {
        if self.written[r as usize] != 1 || self.read[r as usize] || r < 3 {
            return Err("a borrowed address cannot be reassigned".into());
        }
        self.kinds[r as usize] = Some(kind);
        Ok(())
    }
    fn visit(&mut self, code: &mut [Inst], f: &mut impl FnMut(&mut Inst, &mut Self) -> Result<(), String>) -> Result<(), String> {
        for inst in code {
            f(inst, self)?;
            match inst {
                Inst::Loop(body) => self.visit(body, f)?,
                Inst::If(_, yes, no) => { self.visit(yes, f)?; self.visit(no, f)?; }
                _ => {}
            }
        }
        Ok(())
    }
}
