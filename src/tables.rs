//! Evaluate initializers with the ordinary runtime. Only values cross from the
//! compiler's heap to the target. No host address is part of a built table.
use crate::check::{Program, Slot, Ty};
use crate::ir::{Inst, Locs, Lower};
use crate::syntax::Error;
use std::cell::Cell;
use std::collections::HashMap;

#[derive(Default)]
pub struct Tables {
    pub types: Vec<Cell<Option<Ty>>>,
    pub file: Cell<Option<usize>>,
    pub init: Vec<Option<usize>>,
    // During evaluation these hold the results for later initializers. Once ready,
    // references are indices into objects instead of addresses.
    pub values: Vec<Vec<i64>>,
    pub objects: Vec<Object>,
    pub ready: bool,
    /// Sizes that had to be computed before laying out a type.
    pub numbers: std::cell::RefCell<HashMap<usize, i64>>,
}

#[derive(Default)]
pub struct Object {
    pub list: Option<u32>,
    pub len: usize,
    pub words: Vec<u64>,
    /// A word that holds a reference, and the object it names.
    pub refs: Vec<(usize, usize)>,
}

type Problem = (usize, Error);

/// Check long chains of forward references without using the compiler's stack.
/// A name can also mean a field or a local variable. Leave possible cycles to
/// the checker, which knows what each name refers to.
pub fn type_order(p: &Program) -> Vec<usize> {
    let mut readers = vec![vec![]; p.consts.len()];
    let mut left = vec![0; p.consts.len()];
    let mut order = vec![];
    for (i, (_, c)) in p.consts.iter().enumerate() {
        for name in &c.print.names {
            if let Some(&crate::check::Global::Const(j)) = p.by_name.get(name) {
                if j != i {
                    readers[j].push(i);
                    left[i] += 1;
                }
            }
        }
        if left[i] == 0 { order.push(i); }
    }
    let mut k = 0;
    while let Some(&i) = order.get(k) {
        for &j in &readers[i] {
            left[j] -= 1;
            if left[j] == 0 { order.push(j); }
        }
        k += 1;
    }
    order.extend((0..left.len()).filter(|&i| left[i] > 0));
    order
}

/// Follow actual calls and reads, including those made by generic functions.
/// A recursive function is fine. Only a path back to a constant is a cycle.
fn order(p: &Program) -> Result<(Vec<usize>, Vec<usize>), Problem> {
    let mut calls = HashMap::new();
    let mut deps = vec![vec![]; p.consts.len()];
    for (i, init) in p.tables.init.iter().enumerate() {
        let Some(&init) = init.as_ref() else { continue };
        let mut seen = std::collections::HashSet::new();
        let mut todo = vec![init];
        while let Some(f) = todo.pop() {
            if !seen.insert(f) { continue }
            let (functions, constants) = calls.entry(f).or_insert_with(|| {
                let mut found = (vec![], vec![]);
                let b = Lower::func(p, &mut Locs::default(), f);
                crate::opt::each(&b.code, &mut |x| match x {
                    Inst::Call(_, f, ..) => found.0.push(*f),
                    Inst::Table(_, i, _) => found.1.push(*i),
                    _ => {}
                });
                found
            });
            todo.extend(functions.iter().copied());
            deps[i].extend(constants.iter().copied());
        }
    }
    let mut order = vec![];
    let mut state = vec![0; deps.len()];
    for i in 0..deps.len() {
        if p.tables.init[i].is_none() { continue }
        let mut todo = vec![(i, false)];
        while let Some((j, done)) = todo.pop() {
            if done {
                state[j] = 2;
                order.push(j);
            } else if state[j] == 1 {
                let (file, c) = p.consts[j];
                return Err((file, Error { line: c.line, msg: format!("the value of `{}` depends on itself", p.names.get(c.name)) }));
            } else if state[j] == 0 {
                state[j] = 1;
                todo.push((j, true));
                todo.extend(deps[j].iter().map(|&k| (k, false)));
            }
        }
    }
    let mut funcs: Vec<_> = calls.into_keys().collect();
    funcs.sort_unstable();
    Ok((funcs, order))
}

#[cfg(host_jit)]
pub fn evaluate(p: &mut Program) -> Result<(), Problem> {
    use crate::{jit, script};
    let (funcs, order) = order(p)?;
    let (file, c) = p.consts[order[0]];
    script::START.call_once(jit::init_script);
    let heap = script::Heap::new().map_err(|msg| (file, Error { line: c.line, msg }))?;
    unsafe { script::jit_heap_limit(heap.run, 1 << 30) };
    // The generated loads refer to these buffers. No resizing until the code is freed.
    p.tables.values = p.tables.init.iter().map(|f| match f {
        Some(i) => vec![0; p.types.slots(p.signatures[*i].ret).len()],
        None => vec![],
    }).collect();
    let code = jit::compile(p, &funcs, &[], false, Some(jit::Embed { run: heap.run, given: HashMap::new() }));
    let _lock = heap.lock();
    let result = (|| {
        for i in order {
            let (file, c) = p.consts[i];
            if let Some(&n) = p.tables.numbers.borrow().get(&i) {
                p.tables.values[i][0] = n;
                continue;
            }
            let f = code.call(funcs.binary_search(&p.tables.init[i].unwrap()).unwrap());
            let mut report = script::Report::empty();
            let out = p.tables.values[i].as_mut_ptr();
            if unsafe { script::jit_call(f, script::LIMIT, std::ptr::null(), std::ptr::null(), out, &mut report) } != 0 {
                let (file, line) = code.place(&report).unwrap_or((file, c.line));
                let msg = format!("while computing `{}`: {}", p.names.get(c.name), report.why());
                return Err((file, Error { line, msg }));
            }
        }
        // Every result is still owned, and all literals and descriptions still live in code.
        unsafe { freeze(p) };
        Ok(())
    })();
    code.free();
    result
}

#[cfg(not(host_jit))]
pub fn evaluate(p: &mut Program) -> Result<(), Problem> {
    let (file, c) = p.consts[p.tables.init.iter().position(Option::is_some).unwrap()];
    Err((file, Error { line: c.line, msg: "build constant tables on a desktop host".into() }))
}

/// Read only initialized cells, never padding. A shared sublist gets just one
/// object, even if many entries or other constants refer to it.
unsafe fn freeze(p: &mut Program) {
    let mut ids = HashMap::new();
    let mut pending = vec![];
    let mut index = |address: i64, slot: Slot, pending: &mut Vec<_>| {
        let list = match slot { Slot::List(l) => Some(l), Slot::Text => None, _ => unreachable!() };
        *ids.entry((address, list)).or_insert_with(|| {
            let i = pending.len();
            pending.push((address, list));
            i
        })
    };
    for (i, values) in p.tables.values.iter_mut().enumerate() {
        for (x, slot) in values.iter_mut().zip(p.types.slots(p.tables.types[i].get().unwrap())) {
            if slot.is_ref() {
                *x = index(*x, slot, &mut pending) as i64;
            }
        }
    }
    while let Some(&(address, list)) = pending.get(p.tables.objects.len()) {
        let len = *(address as *const i64).add(1) as usize;
        let bytes = (address as *const u8).add(32);
        let mut obj = Object { len, list, ..Object::default() };
        if let Some(l) = list {
            let slots = p.types.slots(p.types.item(l));
            let layout = p.layout(l);
            let size = layout.size as usize;
            obj.words.resize((size * len).div_ceil(8), 0);
            for i in 0..len {
                for (&slot, &(offset, cell)) in slots.iter().zip(&layout.cells) {
                    let at = i * size + offset as usize;
                    if slot.is_ref() {
                        let id = index(*bytes.add(at).cast::<i64>(), slot, &mut pending);
                        obj.refs.push((at / 8, id));
                    } else {
                        std::ptr::copy_nonoverlapping(bytes.add(at), obj.words.as_mut_ptr().cast::<u8>().add(at), cell.size() as usize);
                    }
                }
            }
        } else {
            obj.words.resize(len.div_ceil(8), 0);
            std::ptr::copy_nonoverlapping(bytes, obj.words.as_mut_ptr().cast(), len);
        }
        p.tables.objects.push(obj);
    }
    p.tables.ready = true;
}
