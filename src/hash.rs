//! Content hashes. A definition's hash covers its own tokens and every definition that it
//! names, so a test whose hash is unchanged would run exactly the same code again.
use crate::check::{Generic, Global, Program, Ty};
use crate::syntax::Print;

pub type Hash = [u8; 32];

pub struct Hashes {
    pub tests: Vec<Hash>,
    /// What each function does, with everything that it reaches.
    pub funcs: Vec<Hash>,
    /// The same for the types, constants and what has type parameters, in the order of `names`.
    rest: Vec<Hash>,
    /// The functions that each function names.
    pub func_calls: Vec<Vec<usize>>,
    pub test_calls: Vec<Vec<usize>>,
}

/// The named types reached through the containers of a return type
/// or a specialization. Both the test cache and the project map need them.
pub(crate) fn type_deps(p: &Program, mut types: Vec<Ty>, structs: usize, enums: usize, mut add: impl FnMut(usize)) {
    while let Some(t) = types.pop() {
        match t {
            Ty::Struct(s) => add(structs + s as usize),
            Ty::Enum(e) => add(enums + e as usize),
            Ty::List(l) => types.push(p.types.item(l)),
            Ty::Map(m) => types.extend([p.types.map(m).0, p.types.map(m).1]),
            _ => {}
        }
    }
}

#[cfg(all(test, live))]
thread_local! {
    pub(crate) static HASHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub fn hash(p: &Program) -> Hashes {
    #[cfg(all(test, live))]
    HASHES.set(HASHES.get() + 1);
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
    let mut all: Vec<_> = prints.iter().map(|x| deps(x)).collect();
    let mut test_calls: Vec<_> = p.tests.iter().map(|(_, t)| deps(&t.print)).collect();
    // The checker records the function or test at each use. Append in the same order as
    // before (names, inferred types, calls), without scanning the program for each one.
    let mut add = |test: bool, i: usize, dep| {
        if test { test_calls[i].push(dep) } else { all[i].push(dep) }
    };
    for &(test, i, s) in p.inferred.borrow().iter() {
        add(test, i, structs + s as usize);
    }
    for &(test, i, f) in p.calls.borrow().iter() {
        add(test, i, f);
    }
    // The initializer is checked a second time with a known return type.
    // The first check can have inferred that type without naming it.
    for (i, init) in p.tables.init.iter().enumerate() {
        if let Some(f) = *init {
            all[consts + i].push(f);
            type_deps(p, vec![p.signatures[f].ret], structs, enums, |t| all[f].push(t));
        }
    }
    // What was made out of something with type parameters also depends on the types it was made for.
    let mut own: Vec<Hash> = prints.iter().map(|x| x.tokens).collect();
    let as_made = (0..structs).map(Global::Func).chain((0..p.structs.len()).map(|i| Global::Struct(i as u32))).chain((0..p.enums.len()).map(|i| Global::Enum(i as u32)));
    for (i, g) in as_made.enumerate() {
        let Some(types) = p.made_for(g) else { continue };
        let mut h = blake3::Hasher::new();
        h.update(&own[i]);
        for &t in &types {
            h.update(p.tag(t).as_bytes()).update(&[0]);
        }
        own[i] = *h.finalize().as_bytes();
        type_deps(p, types, structs, enums, |t| all[i].push(t));
    }
    let own: Vec<&Hash> = own.iter().collect();
    let full = combine(&own, &all);
    let mut tests = vec![];
    for ((_, t), d) in p.tests.iter().zip(&mut test_calls) {
        let mut h = blake3::Hasher::new();
        h.update(env!("BUILD_ID").as_bytes()).update(&[p.single as u8]).update(&t.print.tokens);
        for &c in d.iter() {
            h.update(&full[c]);
        }
        tests.push(*h.finalize().as_bytes());
        d.retain(|&c| c < structs);
    }
    let mut funcs = full;
    let rest = funcs.split_off(structs);
    let mut func_calls = all;
    func_calls.truncate(structs);
    func_calls.iter_mut().for_each(|c| c.retain(|&c| c < structs));
    Hashes { tests, funcs, rest, func_calls, test_calls }
}

/// What code from outside of the program can use, by each word of its name. A recording is such code.
pub struct Outside {
    words: std::collections::HashMap<String, Vec<usize>>,
    all: Vec<Hash>,
    /// A `{ ... }` without a name is of the type that has just its fields, so any type can matter to one.
    types: Vec<usize>,
}

impl Outside {
    pub fn new(p: &Program, hashes: &Hashes) -> Outside {
        let names = p.funcs.iter().map(|f| f.1.name).chain(p.structs.iter().map(|s| s.1.name)).chain(p.enums.iter().map(|e| e.1.name))
            .chain(p.consts.iter().map(|c| c.1.name)).chain(p.generics.iter().map(|g| g.1.name()));
        let (mut words, mut all) = (std::collections::HashMap::<String, Vec<usize>>::new(), vec![]);
        for (i, (name, hash)) in names.zip(hashes.funcs.iter().chain(&hashes.rest)).enumerate() {
            let plain = p.names.plain(name);
            for word in split(&plain) {
                words.entry(word.into()).or_default().push(i);
            }
            // Whether only its own file sees it can change without a change to the definition.
            let own = plain != p.names.get(name);
            all.push(*blake3::Hasher::new().update(hash).update(&[own as u8]).update(plain.as_bytes()).finalize().as_bytes());
        }
        let structs = p.funcs.len()..p.funcs.len() + p.structs.len();
        let generics = all.len() - p.generics.len();
        let types = structs.chain(p.generics.iter().enumerate().filter(|g| matches!(g.1.1, Generic::Struct(_))).map(|g| generics + g.0)).collect();
        Outside { words, all, types }
    }
    /// Changes with everything that has one of these words in its name, and all that it reaches. More than the text
    /// uses can have one, but nothing that it uses has none.
    pub fn of<'w>(&self, text: &'w str, more: impl Iterator<Item = &'w str>) -> Hash {
        let mut found: Vec<usize> = split(text).chain(more).filter_map(|w| self.words.get(w)).flatten().copied().collect();
        found.extend(&self.types);
        found.sort_unstable();
        found.dedup();
        // Definitions can move without a change.
        let mut found: Vec<&Hash> = found.into_iter().map(|i| &self.all[i]).collect();
        found.sort_unstable();
        let mut h = blake3::Hasher::new();
        found.into_iter().for_each(|f| { h.update(f); });
        *h.finalize().as_bytes()
    }
}
fn split(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$').filter(|w| !w.is_empty())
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
