//! Content hashes. A definition's hash covers its own tokens and every definition that it
//! names, so a test whose hash is unchanged would run exactly the same code again.
use crate::check::{Global, Program, Ty};
use crate::syntax::Print;

pub type Hash = [u8; 32];

pub struct Hashes {
    pub tests: Vec<Hash>,
    /// What each function does, with everything that it reaches.
    pub funcs: Vec<Hash>,
    /// The functions that each function names.
    pub func_calls: Vec<Vec<usize>>,
    pub test_calls: Vec<Vec<usize>>,
}

pub fn hash(p: &Program) -> Hashes {
    // Every definition gets a number: functions first, then structs, enums, constants, and what has
    // type parameters.
    let structs = p.funcs.len();
    let enums = structs + p.structs.len();
    let consts = enums + p.enums.len();
    let generics = consts + p.consts.len();
    let mut prints: Vec<&Print> = p.funcs.iter().map(|f| &f.1.print).collect();
    prints.extend(p.structs.iter().map(|s| &s.1.print));
    prints.extend(p.enums.iter().map(|e| &e.1.print));
    prints.extend(p.consts.iter().map(|c| &c.1.print));
    prints.extend(p.generics.iter().map(|g| g.1.print()));
    let deps = |x: &Print| -> Vec<usize> {
        x.names.iter().filter_map(|n| match *p.by_name.get(n)? {
            Global::Func(i) => Some(i),
            Global::Struct(i) => Some(structs + i as usize),
            Global::Enum(i) => Some(enums + i as usize),
            Global::Const(i) => Some(consts + i),
            Global::Generic(i) => Some(generics + i),
            Global::Builtin(_) | Global::Special(_) => None,
        }).collect()
    };
    // The types that `{ ... }` turned out to be, without naming them.
    let inferred = p.inferred.borrow();
    let types = |test: bool, i: usize| inferred.iter().filter(move |x| (x.0, x.1) == (test, i)).map(|x| structs + x.2 as usize);
    let mut all: Vec<Vec<usize>> = prints.iter().map(|x| deps(x)).collect();
    all[..structs].iter_mut().enumerate().for_each(|(i, d)| d.extend(types(false, i)));
    // Inferred types and specialized functions of a table belong to its initializer.
    for (i, init) in p.tables.init.iter().enumerate() {
        all[consts + i].extend(init);
    }
    let calls = p.calls.borrow();
    let made = |test: bool, i: usize| calls.iter().filter(move |x| (x.0, x.1) == (test, i)).map(|x| x.2);
    all[..structs].iter_mut().enumerate().for_each(|(i, d)| d.extend(made(false, i)));
    // What was made out of something with type parameters also depends on the types it was made for.
    let mut own: Vec<Hash> = prints.iter().map(|x| x.tokens).collect();
    let as_made = (0..structs).map(Global::Func).chain((0..p.structs.len()).map(|i| Global::Struct(i as u32))).chain((0..p.enums.len()).map(|i| Global::Enum(i as u32)));
    for (i, g) in as_made.enumerate() {
        let Some(mut types) = p.made_for(g) else { continue };
        let mut h = blake3::Hasher::new();
        h.update(&own[i]);
        for &t in &types {
            h.update(p.tag(t).as_bytes()).update(&[0]);
        }
        own[i] = *h.finalize().as_bytes();
        while let Some(t) = types.pop() {
            match t {
                Ty::Struct(s) => all[i].push(structs + s as usize),
                Ty::Enum(e) => all[i].push(enums + e as usize),
                Ty::Array(a) => types.extend([p.types.array(a).index, p.types.array(a).item]),
                Ty::List(l) => types.push(p.types.item(l)),
                Ty::Map(m) => types.extend([p.types.map(m).0, p.types.map(m).1]),
                _ => {}
            }
        }
    }
    let own: Vec<&Hash> = own.iter().collect();
    let full = combine(&own, &all);
    let mut tests = vec![];
    let mut test_calls = vec![];
    for (i, (_, t)) in p.tests.iter().enumerate() {
        let mut h = blake3::Hasher::new();
        h.update(env!("BUILD_ID").as_bytes()).update(&[p.single as u8]).update(&t.print.tokens);
        let mut d = deps(&t.print);
        d.extend(types(true, i));
        d.extend(made(true, i));
        for &c in &d {
            h.update(&full[c]);
        }
        tests.push(*h.finalize().as_bytes());
        d.retain(|&c| c < structs);
        test_calls.push(d);
    }
    let mut funcs = full;
    funcs.truncate(structs);
    let mut func_calls = all;
    func_calls.truncate(structs);
    func_calls.iter_mut().for_each(|c| c.retain(|&c| c < structs));
    Hashes { tests, funcs, func_calls, test_calls }
}

/// Changes with anything in the program that the code can use.
pub fn everything(p: &Program) -> Hash {
    let mut h = blake3::Hasher::new();
    for f in hash(p).funcs {
        h.update(&f);
    }
    let consts = p.consts.iter().map(|c| &c.1.print);
    let types = p.structs.iter().map(|s| &s.1.print).chain(p.enums.iter().map(|e| &e.1.print)).chain(p.generics.iter().map(|g| g.1.print()));
    for x in consts.chain(types) {
        h.update(&x.tokens);
    }
    *h.finalize().as_bytes()
}

/// Mixes each definition's hash with those of the definitions it names. Definitions that
/// name each other form a group (Tarjan's algorithm), which is hashed as a whole. It has
/// its own stack, because a chain of calls can be longer than the real one allows.
fn combine(own: &[&Hash], calls: &[Vec<usize>]) -> Vec<Hash> {
    let n = own.len();
    let mut full = vec![[0; 32]; n];
    let (mut index, mut low) = (vec![usize::MAX; n], vec![0; n]);
    let mut done = vec![false; n];
    let (mut stack, mut work) = (vec![], vec![]);
    let mut next = 0;
    for root in 0..n {
        if index[root] != usize::MAX {
            continue;
        }
        work.push((root, 0));
        while let Some((v, mut i)) = work.pop() {
            if i == 0 {
                index[v] = next;
                low[v] = next;
                next += 1;
                stack.push(v);
            } else {
                let child = calls[v][i - 1];
                if !done[child] {
                    low[v] = low[v].min(low[child]);
                }
            }
            let mut descended = false;
            while i < calls[v].len() {
                let w = calls[v][i];
                i += 1;
                if index[w] == usize::MAX {
                    work.push((v, i));
                    work.push((w, 0));
                    descended = true;
                    break;
                } else if !done[w] {
                    low[v] = low[v].min(index[w]);
                }
            }
            if descended || low[v] != index[v] {
                continue;
            }
            let at = stack.iter().rposition(|&x| x == v).unwrap();
            let mut group = stack.split_off(at);
            // Each member's tokens include its name, so no two are alike.
            group.sort_by_key(|&g| own[g]);
            let mut h = blake3::Hasher::new();
            for &g in &group {
                h.update(own[g]);
                for c in &calls[g] {
                    match group.binary_search_by_key(&own[*c], |&x| own[x]) {
                        Ok(k) => h.update(&[1]).update(&(k as u64).to_le_bytes()),
                        Err(_) => h.update(&[0]).update(&full[*c]),
                    };
                }
            }
            let whole = h.finalize();
            for (k, &g) in group.iter().enumerate() {
                let mut h = blake3::Hasher::new();
                h.update(whole.as_bytes()).update(&(k as u64).to_le_bytes());
                full[g] = *h.finalize().as_bytes();
                done[g] = true;
            }
        }
    }
    full
}
