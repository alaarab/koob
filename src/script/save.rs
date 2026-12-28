//! Values as bytes, for a file or another computer. The types are written first, so that code that has changed since
//! can still match everything by name, as `adopt` does.
//!
//! What gets read can come from anywhere, so nothing in it is trusted. Each value takes at least one byte, which keeps the
//! work and the memory in proportion to the length, and `DEEPEST` limits how far lists can be inside of each other.
use super::*;

/// What saved values start with. The last byte is the version of the format.
const START: &[u8] = b"state\x02";
/// How many lists, structs and enums can be inside of each other.
const DEEPEST: usize = 500;
/// Preserve the first few losses in file order, even in a file with millions of items.
const REPORT_LIMIT: usize = 64;
// Limit both the file and the space it can ask for. A length that fits in
// the file may still describe wide items, or be nested inside another list.
const MAX_BYTES: usize = 64 << 20;
const TOO_BIG: &str = "this saved value is damaged or would need too much memory";
struct Budget(usize);
impl Budget {
    fn for_file(len: usize) -> Self {
        Self(MAX_BYTES.min((1 << 20) + len.saturating_mul(256).min(MAX_BYTES)))
    }
    fn plan(&mut self, v: &Types, t: Ty) -> Result<(), String> {
        let item = if let Ty::List(l) = t { v.lists[l as usize] } else { t };
        self.spend(v.count(item), 16)
    }
    fn spend(&mut self, n: usize, size: usize) -> Result<(), String> {
        let bytes = n.checked_mul(size).ok_or(TOO_BIG)?;
        self.0 = self.0.checked_sub(bytes).ok_or(TOO_BIG)?;
        Ok(())
    }
    fn list(&mut self, n: usize, slots: usize) -> Result<(), String> {
        // Blocks include a header and round up to a power of two.
        if n > 0 {
            let bytes = n.checked_mul((slots * 8).max(1)).and_then(|n| n.checked_add(HEADER)).ok_or(TOO_BIG)?;
            self.spend(1, bytes.checked_next_power_of_two().ok_or(TOO_BIG)?)?;
        }
        Ok(())
    }
}
/// The types that are not in the table. What comes after them is the first one in it.
const PLAIN: [Ty; 4] = [Ty::Int, Ty::Float, Ty::Bool, Ty::Text];
const STRUCT: u64 = 0;
const ENUM: u64 = 1;
const LIST: u64 = 2;
const MAP: u64 = 3;
const DAMAGED: &str = "this saved value is damaged";
/// The code relies on one item where an enum holds itself, so nothing else may get to it.
const INCOMPLETE: &str = "this saved value is damaged, or a case that holds its own enum has no value in the code as it is now";

/// Finds bytes that changed by accident. It doesn't keep anybody from changing them on purpose.
fn sum(bytes: &[u8]) -> [u8; 8] {
    bytes.iter().fold(0xcbf29ce484222325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100000001b3)).to_le_bytes()
}

fn saved_name(v: &Types, t: Ty) -> &str {
    match t {
        Ty::Struct(i) => &v.structs[i as usize].identity,
        Ty::Enum(i) => &v.enums[i as usize].identity,
        _ => unreachable!(),
    }
}

struct Writer<'a> {
    v: &'a Types,
    out: Vec<u8>,
    types: Vec<Ty>,
    room: Budget,
}
impl<'a> Writer<'a> {
    fn new(v: &'a Types, ty: Ty) -> Self {
        let mut w = Self { v, out: START.to_vec(), types: vec![], room: Budget(MAX_BYTES) };
        w.out.push(v.single as u8);
        w.find(ty);
        w.table();
        w
    }
    /// A compact case can take one byte in the file and hundreds of bytes
    /// in memory. Never hand back a file that this program cannot reopen.
    fn check_room(&self) -> Result<(), String> {
        let mut room = Budget::for_file(self.out.len() + 8);
        room.spend(1, MAX_BYTES - self.room.0)?;
        room.spend(self.types.len(), 1024)?;
        room.spend(PLAIN.len(), 16)?;
        for &t in &self.types {
            room.plan(self.v, t)?;
            let count = match t {
                Ty::Struct(s) => self.v.structs[s as usize].fields.len(),
                Ty::Enum(e) => self.v.enums[e as usize].cases.iter().map(|c| 1 + c.1.len()).sum(),
                _ => 0,
            };
            room.spend(count, 256)?;
        }
        Ok(())
    }
    /// Seven bits in each byte, and the highest says whether more follow.
    fn number(&mut self, mut x: u64) {
        while x > 127 {
            self.out.push(x as u8 | 128);
            x >>= 7;
        }
        self.out.push(x as u8);
    }
    fn bytes(&mut self, b: &[u8]) {
        self.number(b.len() as u64);
        self.out.extend_from_slice(b);
    }
    /// Gives a type its number, and all types in it.
    fn find(&mut self, t: Ty) {
        if PLAIN.contains(&t) || self.types.contains(&t) {
            return;
        }
        self.types.push(t);
        let v = self.v;
        match t {
            Ty::Struct(s) => v.structs[s as usize].fields.iter().for_each(|f| self.find(f.1)),
            Ty::Enum(e) => v.enums[e as usize].cases.iter().flat_map(|c| &c.1).for_each(|f| self.find(f.0)),
            Ty::List(l) => self.find(v.lists[l as usize]),
            Ty::Map(m) => v.maps[m as usize].0.iter().for_each(|&t| self.find(t)),
            _ => {}
        }
    }
    fn ty(&mut self, t: Ty) {
        let k = PLAIN.iter().chain(&self.types).position(|&x| x == t).unwrap();
        self.number(k as u64);
    }
    fn table(&mut self) {
        let v = self.v;
        self.number(self.types.len() as u64);
        for t in self.types.clone() {
            match t {
                Ty::Struct(s) => {
                    let s = &v.structs[s as usize];
                    self.number(STRUCT);
                    self.bytes(saved_name(v, t).as_bytes());
                    self.number(s.fields.len() as u64);
                    for f in &s.fields {
                        self.bytes(f.0.as_bytes());
                        self.ty(f.1);
                    }
                }
                Ty::Enum(e) => {
                    let e = &v.enums[e as usize];
                    self.number(ENUM);
                    self.bytes(saved_name(v, t).as_bytes());
                    self.number(e.cases.len() as u64);
                    for c in &e.cases {
                        self.bytes(c.0.as_bytes());
                        self.number(c.1.len() as u64);
                        for f in &c.1 {
                            self.ty(f.0);
                            self.out.push(f.2 as u8);
                        }
                    }
                }
                Ty::List(l) => {
                    self.number(LIST);
                    self.ty(v.lists[l as usize]);
                }
                Ty::Map(m) => {
                    self.number(MAP);
                    v.maps[m as usize].0.iter().for_each(|&t| self.ty(t));
                }
                _ => unreachable!(),
            }
        }
    }
    unsafe fn value(&mut self, t: Ty, slots: &[i64], deep: usize) -> Result<(), String> {
        if deep > DEEPEST {
            return Err(format!("this can't be saved, because more than {DEEPEST} values are inside of each other"));
        }
        if self.out.len() >= MAX_BYTES {
            return Err(TOO_BIG.into());
        }
        let v = self.v;
        match t {
            Ty::Int => self.number((slots[0] << 1 ^ slots[0] >> 63) as u64),
            Ty::Float if v.single => self.out.extend((f64::from_bits(slots[0] as u64) as f32).to_le_bytes()),
            Ty::Float => self.out.extend(slots[0].to_le_bytes()),
            Ty::Bool => self.out.push(slots[0] as u8),
            Ty::Text => {
                let text = bytes_of(slots[0]);
                self.room.spend(1, 2 * (HEADER + text.len()))?;
                self.bytes(text);
            }
            Ty::Struct(s) => {
                let fields = &v.structs[s as usize].fields;
                if fields.is_empty() {
                    self.out.push(0);
                }
                for f in fields {
                    self.value(f.1, &slots[f.2..], deep + 1)?;
                }
            }
            Ty::Enum(e) => {
                self.number(slots[0] as u64);
                for f in &v.enums[e as usize].cases[slots[0] as usize].1 {
                    self.value(f.0, &slots[f.1..], deep + 1)?;
                }
            }
            Ty::List(l) => {
                self.number(len_of(slots[0]) as u64);
                self.items(slots[0], v.lists[l as usize], deep)?;
            }
            Ty::Map(m) => {
                self.number(len_of(slots[0]) as u64);
                let types = v.maps[m as usize].0;
                self.room.spend(len_of(slots[0]), 8 * (1 + v.count(types[0]) + v.count(types[1])))?;
                for k in 0..2 {
                    self.items(slots[k], v.maps[m as usize].0[k], deep)?;
                }
            }
            Ty::Unit | Ty::Never | Ty::Empty => {}
        }
        Ok(())
    }
    unsafe fn items(&mut self, list: i64, item: Ty, deep: usize) -> Result<(), String> {
        self.room.list(len_of(list), self.v.count(item))?;
        let mut slots = vec![0; self.v.count(item)];
        let mut at = Items::new(self.v, list, item);
        for _ in 0..len_of(list) {
            slots.iter_mut().enumerate().for_each(|(k, x)| *x = at.place.get(k));
            self.value(item, &slots, deep + 1)?;
            at.next();
        }
        Ok(())
    }
}

/// The items of a list, one after the other.
struct Items {
    place: Place,
    step: usize,
}
impl Items {
    fn new(v: &Types, list: i64, item: Ty) -> Items {
        let l = layout(&v.slots(item), v.single);
        Items { place: Place { at: (list as usize + HEADER) as *mut u8, cells: l.cells.into(), first: 0 }, step: l.size as usize }
    }
    fn next(&mut self) {
        self.place.at = self.place.at.wrapping_add(self.step);
    }
}

/// The bytes that are left to read.
struct Bytes<'a>(&'a [u8], Budget);
impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if n > self.0.len() {
            return Err(DAMAGED.into());
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn number(&mut self) -> Result<u64, String> {
        let mut x = 0;
        for k in 0..10 {
            let b = self.take(1)?[0];
            if k == 9 && b > 1 || k != 0 && b == 0 {
                break;
            }
            x |= (b as u64 & 127) << (7 * k);
            if b < 128 {
                return Ok(x);
            }
        }
        Err(DAMAGED.into())
    }
    /// How many follow. Each takes at least a byte, so there can't be more than bytes.
    fn len(&mut self) -> Result<usize, String> {
        let n = self.number()?;
        if n > self.0.len() as u64 { Err(DAMAGED.into()) } else { Ok(n as usize) }
    }
    fn text(&mut self) -> Result<&'a [u8], String> {
        let n = self.len()?;
        let bytes = self.take(n)?;
        std::str::from_utf8(bytes).map_err(|_| DAMAGED)?;
        Ok(bytes)
    }
    fn flag(&mut self) -> Result<bool, String> {
        match self.take(1)?[0] {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(DAMAGED.into()),
        }
    }
    fn many<T>(&mut self, mut f: impl FnMut(&mut Self) -> Result<T, String>) -> Result<Vec<T>, String> {
        let n = self.len()?;
        // Also allow for checking distinct names and planning both a read and a skip.
        self.1.spend(n, 256)?;
        let mut result = Vec::with_capacity(n);
        for _ in 0..n {
            result.push(f(self)?);
        }
        Ok(result)
    }
}

/// A type in the saved bytes. The numbers are those of other types there.
enum Saved<'a> {
    Struct(&'a [u8], Vec<(&'a [u8], usize)>),
    /// The values of each case, and whether one is the enum again. That is then a list of one item.
    Enum(&'a [u8], Vec<(&'a [u8], Vec<(usize, bool)>)>),
    List(usize),
    Map([usize; 2]),
}
fn distinct<T>(parts: &[(&[u8], T)]) -> Result<(), String> {
    let mut names: Vec<_> = parts.iter().map(|f| f.0).collect();
    names.sort_unstable();
    if names.windows(2).any(|w| w[0] == w[1]) { Err(DAMAGED.into()) } else { Ok(()) }
}
fn table<'a>(from: &mut Bytes<'a>) -> Result<Vec<Saved<'a>>, String> {
    let count = from.len()?;
    from.1.spend(count, 1024)?;
    let ty = |from: &mut Bytes| from.number().and_then(|k| if k < (PLAIN.len() + count) as u64 { Ok(k as usize) } else { Err(DAMAGED.into()) });
    (0..count).map(|_| Ok(match from.number()? {
        STRUCT => {
            let (name, fields) = (from.text()?, from.many(|b| Ok((b.text()?, ty(b)?)))?);
            distinct(&fields)?;
            Saved::Struct(name, fields)
        }
        ENUM => {
            let name = from.text()?;
            let cases = from.many(|b| Ok((b.text()?, b.many(|b| Ok((ty(b)?, b.flag()?)))?)))?;
            distinct(&cases)?;
            Saved::Enum(name, cases)
        }
        LIST => Saved::List(ty(from)?),
        MAP => Saved::Map([ty(from)?, ty(from)?]),
        _ => return Err(DAMAGED.into()),
    })).collect()
}

/// Bound and escape text supplied by the file, including in diagnostics.
fn label(name: &[u8]) -> String {
    String::from_utf8_lossy(&name[..name.len().min(512)]).chars().take(128).flat_map(char::escape_debug).collect()
}
/// Keep the qualifiers of generic arguments, just as in browser paths.
fn short_name(v: &Types, t: Ty) -> &str {
    let full = saved_name(v, t);
    full.split_once("::").map_or(full, |(_, name)| name)
}
fn type_name(v: &Version, t: Ty) -> String {
    match t {
        Ty::Struct(_) | Ty::Enum(_) => saved_name(v, t).to_string(),
        Ty::List(l) => format!("{}[]", type_name(v, v.lists[l as usize])),
        Ty::Map(m) => {
            let [k, x] = v.maps[m as usize].0;
            format!("Record<{}, {}>", type_name(v, k), type_name(v, x))
        }
        _ => v.show(t),
    }
}

/// How a value of a saved type gets to where it goes. Those that go nowhere are only read.
enum Plan<'a> {
    Int,
    Float,
    Bool,
    Text,
    /// The plan for the items, and the list's number and what its items are when they are empty.
    List(usize, Option<(u32, Ty, Vec<i64>)>),
    Map([usize; 2], Option<u32>),
    Struct(Vec<Field<'a>>),
    Enum(Vec<Case<'a>>, Option<(Vec<Slot>, Vec<i64>)>),
}
struct Case<'a> {
    name: &'a [u8],
    index: Option<usize>,
    args: Vec<Field<'a>>,
}
struct Field<'a> {
    name: Option<&'a [u8]>,
    plan: usize,
    at: Option<usize>,
    expected: Option<Ty>,
    // Boxing can change independently of the type of a case's argument.
    boxed: bool,
    new_box: Option<u32>,
}
struct Plans<'a> {
    v: &'a Version,
    types: &'a [Saved<'a>],
    all: Vec<Plan<'a>>,
    made: HashMap<(usize, Option<Ty>), usize>,
    todo: Vec<(usize, Option<Ty>)>,
    moves: std::collections::BTreeMap<usize, Ty>,
    /// Keep paths only when the schema could lose a value. A removed case may never occur.
    track: bool,
}
impl<'a> Plans<'a> {
    /// Limit the work even for a file which claims its map contains itself twice.
    fn name(&self, k: usize) -> String {
        fn show(p: &Plans, k: usize, remaining: &mut usize) -> String {
            if *remaining == 0 { return "...".into(); }
            *remaining -= 1;
            match k.checked_sub(PLAIN.len()).map(|i| &p.types[i]) {
                None => p.v.show(PLAIN[k]),
                Some(Saved::Struct(n, _) | Saved::Enum(n, _)) => label(n),
                Some(Saved::List(item)) => format!("{}[]", show(p, *item, remaining)),
                Some(Saved::Map([a, b])) => format!("Record<{}, {}>", show(p, *a, remaining), show(p, *b, remaining)),
            }
        }
        show(self, k, &mut 32)
    }
    fn same(&self, k: usize, t: Ty) -> bool {
        let v = self.v;
        match (k.checked_sub(PLAIN.len()).map(|i| &self.types[i]), t) {
            (None, _) => PLAIN[k] == t,
            (Some(Saved::Struct(name, _)), Ty::Struct(_)) | (Some(Saved::Enum(name, _)), Ty::Enum(_)) => {
                self.moves.get(&k).map_or_else(|| saved_name(v, t).as_bytes() == *name, |&target| target == t)
            }
            (Some(Saved::List(item)), Ty::List(l)) => self.same(*item, v.lists[l as usize]),
            (Some(Saved::Map(parts)), Ty::Map(m)) => (0..2).all(|i| self.same(parts[i], v.maps[m as usize].0[i])),
            _ => false,
        }
    }
    /// Match full identities only. Even an explicit move may not steal
    /// another saved type's destination or override a surviving identity.
    fn remap(&mut self, moves: &[(&str, &str)], types: impl Iterator<Item = Ty>) -> Result<(), String> {
        let mut old = HashMap::new();
        for (k, t) in self.types.iter().enumerate() {
            if let Saved::Struct(name, _) | Saved::Enum(name, _) = t {
                if old.insert(*name, k + PLAIN.len()).is_some() { return Err(DAMAGED.into()); }
            }
        }
        if moves.is_empty() { return Ok(()); }
        let mut new = HashMap::new();
        for t in types {
            new.entry(saved_name(self.v, t)).and_modify(|v| *v = None).or_insert(Some(t));
        }
        for &(from, to) in moves {
            let &k = old.get(from.as_bytes()).ok_or_else(|| format!("no saved type `{from}`"))?;
            let target = new.get_mut(to).ok_or_else(|| format!("the code has no `{to}`"))?;
            let t = target.take().ok_or_else(|| format!("ambiguous type `{to}`"))?;
            if new.contains_key(from) || old.contains_key(to.as_bytes()) || self.moves.insert(k, t).is_some() {
                return Err(format!("ambiguous move from `{from}` to `{to}`. Name one destination for each missing type"));
            }
            if !self.same(k, t) { return Err(format!("different types `{from}` and `{to}`")); }
        }
        Ok(())
    }
    /// Follow the plans for a whole moved type, checking each pair once.
    /// Field and case order may change. Names, payloads and counts must agree.
    fn check_moves(&self) -> Result<(), String> {
        if self.moves.is_empty() { return Ok(()); }
        let mut seen = vec![false; self.all.len()];
        for (&k, &t) in &self.moves {
            let why = || format!("cannot move `{}` to `{}`. Name a matching type with the same fields and cases", self.name(k), type_name(self.v, t));
            let mut visit = vec![*self.made.get(&(k, Some(t))).ok_or_else(why)?];
            while let Some(p) = visit.pop() {
                if std::mem::replace(&mut seen[p], true) { continue; }
                let Some(ty) = self.todo[p].1 else { return Err(why()) };
                match (&self.all[p], ty) {
                    (Plan::Struct(fields), Ty::Struct(s)) => {
                        if fields.len() != self.v.structs[s as usize].fields.len() { return Err(why()); }
                        visit.extend(fields.iter().map(|f| f.plan));
                    }
                    (Plan::Enum(cases, _), Ty::Enum(e)) => {
                        let now = &self.v.enums[e as usize].cases;
                        if cases.len() != now.len() { return Err(why()); }
                        for c in cases {
                            if c.args.len() != now[c.index.ok_or_else(why)?].1.len() { return Err(why()); }
                            visit.extend(c.args.iter().map(|f| f.plan));
                        }
                    }
                    (Plan::List(item, _), _) => visit.push(*item),
                    (Plan::Map(parts, _), _) => visit.extend(parts),
                    _ => {}
                }
            }
        }
        Ok(())
    }
    /// Assign the number before visiting children. A file can contain cycles
    /// or a chain of types much longer than any value actually stored in it.
    fn find(&mut self, k: usize, to: Option<Ty>) -> usize {
        *self.made.entry((k, to)).or_insert_with(|| {
            self.todo.push((k, to));
            self.todo.len() - 1
        })
    }
    fn build(&mut self, k: usize, to: Option<Ty>, room: &mut Budget) -> Result<Plan<'a>, String> {
        let (v, types) = (self.v, self.types);
        if let Some(t) = to {
            room.plan(v, t)?;
        }
        let mut part = |name, k: usize, boxed: bool, dest: Option<(Ty, usize, bool)>| {
            let (expected, new_box) = match dest {
                Some((Ty::List(l), _, true)) => (Some(v.lists[l as usize]), Some(l)),
                _ => (dest.map(|d| d.0), None),
            };
            let target = expected.filter(|&t| self.same(k, t));
            let at = target.and(dest).map(|d| d.1);
            self.track |= to.is_some() && at.is_none();
            Field { name, plan: self.find(k, target), at, expected, boxed, new_box }
        };
        let plan = match k.checked_sub(PLAIN.len()).map(|i| &types[i]) {
            None => [Plan::Int, Plan::Float, Plan::Bool, Plan::Text].into_iter().nth(k).unwrap(),
            Some(Saved::Struct(_, fields)) => {
                let now = to.map(|t| if let Ty::Struct(s) = t { &v.structs[s as usize].fields[..] } else { unreachable!() }).unwrap_or(&[]);
                Plan::Struct(fields.iter().map(|&(name, ty)| {
                    let dest = now.iter().find(|x| x.0.as_bytes() == name).map(|x| (x.1, x.2, false));
                    part(Some(name), ty, false, dest)
                }).collect())
            }
            Some(Saved::Enum(_, cases)) => {
                let now = to.map(|t| if let Ty::Enum(e) = t { &v.enums[e as usize].cases[..] } else { unreachable!() }).unwrap_or(&[]);
                let mut planned = Vec::with_capacity(cases.len());
                for &(name, ref fields) in cases {
                    let index = now.iter().position(|c| c.0.as_bytes() == name);
                    let mut args = Vec::with_capacity(fields.len());
                    for (j, &(k, boxed)) in fields.iter().enumerate() {
                        let k = if boxed {
                            let Saved::List(item) = types[k.checked_sub(PLAIN.len()).ok_or(DAMAGED)?] else { return Err(DAMAGED.into()) };
                            item
                        } else { k };
                        args.push(part(None, k, boxed, index.and_then(|i| now[i].1.get(j)).copied()));
                    }
                    planned.push(Case { name, index, args });
                }
                self.track |= to.is_some() && planned.iter().any(|c| c.index.is_none());
                Plan::Enum(planned, to.map(|t| (v.slots(t).into_owned(), v.empty(t))))
            }
            Some(Saved::List(item)) => {
                let to = to.map(|t| if let Ty::List(l) = t { (l, v.lists[l as usize]) } else { unreachable!() });
                Plan::List(self.find(*item, to.map(|t| t.1)), to.map(|(l, t)| (l, t, v.empty(t))))
            }
            Some(Saved::Map(parts)) => {
                let to = to.map(|t| if let Ty::Map(m) = t { m } else { unreachable!() });
                let mut half = |i: usize| self.find(parts[i], to.map(|m| v.maps[m as usize].0[i]));
                Plan::Map([half(0), half(1)], to)
            }
        };
        Ok(plan)
    }
}

struct Reader<'a> {
    v: &'a Version,
    from: Bytes<'a>,
    /// Whether the Floats have 32 bits.
    single: bool,
    plans: &'a Plans<'a>,
    changes: Vec<String>,
}
/// Keys can change order or disappear when an enum changes. Read both columns
/// before sorting them. Until then these buffers own every reference in them.
struct Pairs<'a> {
    v: &'a Version,
    m: u32,
    columns: [Vec<i64>; 2],
}
impl Drop for Pairs<'_> {
    fn drop(&mut self) {
        for (column, ty) in self.columns.iter().zip(self.v.maps[self.m as usize].0) {
            let kinds = self.v.slots(ty);
            for slots in column.chunks(kinds.len().max(1)) {
                unsafe { release(&kinds, slots) };
            }
        }
    }
}
impl<'a> Pairs<'a> {
    fn new(v: &'a Version, m: u32, len: usize, room: &mut Budget) -> Result<Self, String> {
        let types = v.maps[m as usize].0;
        room.spend(len, 8 * (1 + v.count(types[0]) + v.count(types[1])))?;
        for t in types {
            room.list(len, v.count(t))?;
        }
        let mut empty = types.map(|t| v.empty(t));
        // A case which is gone will leave this marker in its place.
        if matches!(types[0], Ty::Enum(_)) {
            empty[0][0] = -1;
        }
        Ok(Self { v, m, columns: empty.map(|e| e.repeat(len)) })
    }
    fn items(&mut self, k: usize) -> Items {
        let count = self.v.count(self.v.maps[self.m as usize].0[k]);
        Items { place: Place::new(self.columns[k].as_mut_ptr(), count), step: count * 8 }
    }
    unsafe fn finish(self, to: Place) -> Result<(), String> {
        let (types, lists) = self.v.maps[self.m as usize];
        let keys = &self.columns[0];
        let mut order: Vec<_> = (0..keys.len()).filter(|&i| !matches!(types[0], Ty::Enum(_)) || keys[i] >= 0).collect();
        let cmp = |&a: &usize, &b: &usize| if types[0] == Ty::Text {
            bytes_of(keys[a]).cmp(bytes_of(keys[b]))
        } else {
            keys[a].cmp(&keys[b])
        };
        order.sort_unstable_by(cmp);
        if order.windows(2).any(|w| cmp(&w[0], &w[1]).is_eq()) {
            return Err(DAMAGED.into());
        }
        for k in 0..2 {
            let kinds = self.v.slots(types[k]);
            let new = jit_list(self.v.code().desc(lists[k]), order.len() as i64);
            enough()?;
            let mut at = Items::new(self.v, new, types[k]);
            for &i in &order {
                let row = &self.columns[k][i * kinds.len()..(i + 1) * kinds.len()];
                retain(&kinds, row);
                at.place.set_all(row);
                at.next();
            }
            rt_release(to.get(k));
            to.set(k, new);
        }
        Ok(())
    }
}

/// Each continuation covers just the unvisited tail, even for a million items.
/// Places point into the root, an initialized runtime list or a Pairs buffer.
/// None of these moves until all its children have been read.
enum Read<'a> {
    One(usize, Option<Place>, usize),
    Fields(&'a [Field<'a>], Option<Place>, usize, usize),
    Many(usize, usize, Option<Items>, Option<Ty>, usize, usize),
    Leave(usize),
    Check(Ty, Place),
    Values(Pairs<'a>, Place, Items, usize, usize, usize),
}
impl Reader<'_> {
    unsafe fn read(&mut self, plan: usize, ty: Ty, dest: Place) -> Result<(), String> {
        use Read::*;
        let v = self.v;
        let mut work = vec![Check(ty, dest.clone()), One(plan, Some(dest), 0)];
        let mut path = if self.plans.track && matches!(ty, Ty::Struct(_)) { short_name(v, ty).to_owned() } else { String::new() };
        while let Some(next) = work.pop() {
            let track = self.plans.track && self.changes.len() <= REPORT_LIMIT;
            let (p, to, depth) = match next {
                Leave(n) => {
                    path.truncate(n);
                    continue;
                }
                Check(t, at) => {
                    if !v.complete(t, at) { return Err(INCOMPLETE.into()); }
                    continue;
                }
                Values(pairs, to, mut items, plan, i, depth) => {
                    if i == pairs.columns[0].len() {
                        pairs.finish(to)?;
                        continue;
                    }
                    // Read the bytes of a removed key's value, but don't try
                    // to construct it with the current program's types.
                    let [key, value] = v.maps[pairs.m as usize].0;
                    let keep = !matches!(key, Ty::Enum(_)) || pairs.columns[0][i] >= 0;
                    let dest = keep.then(|| items.place.clone());
                    items.next();
                    work.push(Values(pairs, to, items, plan, i + 1, depth));
                    if track && keep {
                        work.push(Leave(path.len()));
                        path.push_str(&format!(".values[{i}]"));
                    }
                    if let Some(at) = &dest { work.push(Check(value, at.clone())); }
                    (plan, dest, depth)
                }
                Fields(fields, to, depth, i) => {
                    let Some((f, rest)) = fields.split_first() else { continue };
                    let mut dest = to.as_ref().zip(f.at).map(|(t, at)| t.part(at));
                    let present = to.is_some();
                    if !rest.is_empty() { work.push(Fields(rest, to, depth, i + 1)); }
                    if track && present {
                        work.push(Leave(path.len()));
                        if let Some(name) = f.name {
                            path.push('.');
                            path.push_str(&label(name));
                        } else {
                            path.push_str(&format!("[{i}]"));
                        }
                        if dest.is_none() {
                            let old = self.plans.name(self.plans.todo[f.plan].0);
                            let (why, new) = match f.expected {
                                Some(t) => ("changed type", type_name(v, t)),
                                None => ("was removed or renamed", "<removed>".into()),
                            };
                            self.changes.push(format!("`{path}` {why} (old {old}, new {new})"));
                        }
                    }
                    if f.boxed && self.from.len()? != 1 { return Err(INCOMPLETE.into()); }
                    if let (Some(l), Some(at)) = (f.new_box, &dest) {
                        let t = v.lists[l as usize];
                        self.from.1.list(1, v.count(t))?;
                        let desc = v.code().desc(l);
                        // Keep a matching child's defaults, detaching the base first.
                        let list = if len_of(at.get(0)) == 1 {
                            unique(at.get(0), desc)?
                        } else {
                            let new = jit_list(desc, 1);
                            enough()?;
                            v.items(new, t)(0).set_all(&v.empty(t));
                            rt_release(at.get(0));
                            new
                        };
                        at.set(0, list);
                        let child = v.items(list, t)(0);
                        work.push(Check(t, child.clone()));
                        dest = Some(child);
                    }
                    (f.plan, dest, depth + f.boxed as usize)
                }
                Many(n, p, mut items, ty, depth, i) => {
                    if n == 0 { continue; }
                    let dest = items.as_mut().map(|it| {
                        let at = it.place.clone();
                        it.next();
                        at
                    });
                    if n > 1 { work.push(Many(n - 1, p, items, ty, depth, i + 1)); }
                    if track && dest.is_some() {
                        work.push(Leave(path.len()));
                        let key = if ty.is_none() { ".keys" } else { "" };
                        path.push_str(&format!("{key}[{i}]"));
                    }
                    if let (Some(t), Some(at)) = (ty, &dest) {
                        work.push(Check(t, at.clone()));
                    }
                    (p, dest, depth)
                }
                One(p, to, depth) => (p, to, depth),
            };
            if depth > DEEPEST { return Err(DAMAGED.into()); }
            let x = match &self.plans.all[p] {
                Plan::Int => {
                    let x = self.from.number()?;
                    (x >> 1) as i64 ^ -((x & 1) as i64)
                }
                Plan::Float => {
                    let x = if self.single {
                        f32::from_le_bytes(self.from.take(4)?.try_into().unwrap()) as f64
                    } else {
                        f64::from_le_bytes(self.from.take(8)?.try_into().unwrap())
                    };
                    (if v.single { x as f32 as f64 } else { x }).to_bits() as i64
                }
                Plan::Bool => self.from.flag()? as i64,
                Plan::Text => {
                    let s = self.from.text()?;
                    let Some(to) = to else { continue };
                    self.from.1.spend(1, 2 * (HEADER + s.len()))?;
                    rt_release(to.get(0));
                    to.set(0, jit_text(s.as_ptr(), s.len() as i64));
                    enough()?;
                    continue;
                }
                Plan::Struct(fields) => {
                    if fields.is_empty() && self.from.take(1)?[0] != 0 { return Err(DAMAGED.into()); }
                    work.push(Fields(fields, to, depth + 1, 0));
                    continue;
                }
                Plan::Enum(cases, now) => {
                    let case = usize::try_from(self.from.number()?).map_err(|_| DAMAGED)?;
                    let Case { name, index: i, args: fields } = cases.get(case).ok_or(DAMAGED)?;
                    if track && to.is_some() {
                        work.push(Leave(path.len()));
                        if !path.is_empty() { path.push('.'); }
                        let (k, t) = self.plans.todo[p];
                        let case = label(name);
                        path.push_str(short_name(v, t.unwrap()));
                        path.push('.');
                        path.push_str(&case);
                        if i.is_none() {
                            let old = self.plans.name(k);
                            self.changes.push(format!("`{path}` was removed or renamed (old {old}.{case}, new <removed>)"));
                        }
                    }
                    let to = to.filter(|_| i.is_some());
                    if let (Some(to), Some((kinds, empty)), Some(i)) = (&to, now, i) {
                        // Only a different case replaces defaults in the base.
                        if to.get(0) != *i as i64 {
                            for (k, kind) in kinds.iter().enumerate() {
                                if kind.is_ref() { rt_release(to.get(k)); }
                            }
                            to.set_all(empty);
                            to.set(0, *i as i64);
                        }
                    }
                    work.push(Fields(fields, to, depth + 1, 0));
                    continue;
                }
                Plan::List(item, now) => {
                    let len = self.from.len()?;
                    if let (Some(to), Some((l, t, empty))) = (to, now) {
                        self.from.1.list(len, empty.len())?;
                        let new = jit_list(v.code().desc(*l), len as i64);
                        enough()?;
                        rt_release(to.get(0));
                        to.set(0, new);
                        // The root can be released at any point, including after a bad first item.
                        let mut at = Items::new(v, new, *t);
                        let start = at.place.at;
                        for _ in 0..len {
                            at.place.set_all(empty);
                            at.next();
                        }
                        at.place.at = start;
                        work.push(Many(len, *item, Some(at), Some(*t), depth + 1, 0));
                    } else {
                        work.push(Many(len, *item, None, None, depth + 1, 0));
                    }
                    continue;
                }
                Plan::Map(parts, now) => {
                    let len = self.from.len()?;
                    if let Some((to, m)) = to.zip(*now) {
                        let mut pairs = Pairs::new(v, m, len, &mut self.from.1)?;
                        let keys = pairs.items(0);
                        let values = pairs.items(1);
                        work.push(Values(pairs, to, values, parts[1], 0, depth + 1));
                        work.push(Many(len, parts[0], Some(keys), None, depth + 1, 0));
                    } else {
                        for &p in parts.iter().rev() { work.push(Many(len, p, None, None, depth + 1, 0)); }
                    }
                    continue;
                }
            };
            if let Some(to) = to { to.set(0, x); }
        }
        Ok(())
    }
}
unsafe fn bytes_of<'a>(x: i64) -> &'a [u8] {
    std::slice::from_raw_parts((x as usize + HEADER) as *const u8, len_of(x))
}

impl Value {
    /// The value as bytes, for a file or another computer. The same value of the same code always gives the same bytes. They hold the types'
    /// names and fields too, so `Script::restore` can read them after the code has changed. A list that is in several places is written
    /// in each of them, so a tree that shares its branches can get much longer than it is in memory.
    pub fn save(&self) -> Result<Vec<u8>, String> {
        let Value::Object(o) = self else { return Err("only a list, a map, a struct or an enum that the code made can be saved".into()) };
        let v = &*o.version;
        let mut w = Writer::new(v, o.ty);
        let _heap = v.heap.lock();
        unsafe { w.value(o.ty, &o.slots, 0)? };
        if w.out.len() > MAX_BYTES - 8 {
            return Err(TOO_BIG.into());
        }
        w.check_room().map_err(|_| "this state would need too much memory to restore")?;
        let end = sum(&w.out);
        w.out.extend(end);
        Ok(w.out)
    }
}
impl Script {
    /// Restore a saved value. Fields are matched by name. New fields start at their
    /// type's default. An error lists any saved values that would be discarded.
    /// Use `restore_report` to inspect the proposed value before accepting those losses.
    ///
    /// The bytes can come from anywhere: those that make no sense are an error. They can still hold any value of their type, so what comes
    /// from another player has to be checked like all input. Both the input and the allocation budget are capped at 64 MiB.
    pub fn restore(&self, bytes: &[u8]) -> Result<Value, String> {
        self.restore_into(bytes, None)
    }
    /// The same, but a new field starts as what `base` has there, such as a fresh state.
    pub fn restore_into(&self, bytes: &[u8], base: Option<Value>) -> Result<Value, String> {
        let (value, changes) = self.restore_report(bytes, base)?;
        if changes.is_empty() { Ok(value) } else { Err(changes.join("\n")) }
    }
    /// Return a candidate value and the first 64 actual losses, with paths and types.
    /// A missing or incompatible field keeps its initial value. A missing case
    /// keeps the initial case, or drops that entry when it was a map key.
    pub fn restore_report(&self, bytes: &[u8], base: Option<Value>) -> Result<(Value, Vec<String>), String> {
        self.restore_mapped(bytes, base, &[])
    }
    /// Like `restore_report`, with explicit pairs of saved and current type names,
    /// e.g. `("./old.koob::Item", "./items.koob::Entry")`. Each must identify one
    /// type with the same structure. Include separate pairs for moved nested types.
    pub fn restore_mapped(&self, bytes: &[u8], base: Option<Value>, moves: &[(&str, &str)]) -> Result<(Value, Vec<String>), String> {
        let v = &self.version;
        let start = START.len() - 1;
        if bytes.len() < START.len() + 1 + 8 || bytes[..start] != START[..start] {
            return Err("these bytes are no saved value".into());
        }
        if bytes[start] != START[start] {
            return Err(format!("this value was saved in another format (version {}, expected {}). No values were restored", bytes[start], START[start]));
        }
        if bytes.len() > MAX_BYTES {
            return Err(TOO_BIG.into());
        }
        let (rest, end) = bytes.split_at(bytes.len() - 8);
        if sum(rest) != end || rest[start + 1] > 1 {
            return Err(DAMAGED.into());
        }
        let mut from = Bytes(&rest[start + 2..], Budget::for_file(bytes.len()));
        let types = table(&mut from)?;
        if types.is_empty() { return Err(DAMAGED.into()); }
        let mut plans = Plans {
            v, types: &types, all: vec![], made: HashMap::new(), todo: vec![], moves: Default::default(), track: false,
        };
        let named = (0..v.structs.len() as u32).map(Ty::Struct).chain((0..v.enums.len() as u32).map(Ty::Enum));
        plans.remap(moves, named.clone())?;
        let mut all = named.chain((0..v.lists.len() as u32).map(Ty::List)).chain((0..v.maps.len() as u32).map(Ty::Map));
        let ty = all.find(|&t| plans.same(PLAIN.len(), t)).ok_or_else(|| {
            let old = plans.name(PLAIN.len());
            let new = match &base {
                Some(Value::Object(o)) => type_name(&o.version, o.ty),
                _ => "<missing>".into(),
            };
            format!("the code has no `{old}` at the root (old {old}, new {new}). Name a matching type with restore_mapped")
        })?;
        let mut later = vec![];
        let _heap = v.heap.lock();
        let first = plans.find(PLAIN.len(), Some(ty));
        while let Some(&(k, to)) = plans.todo.get(plans.all.len()) {
            let plan = plans.build(k, to, &mut from.1)?;
            plans.all.push(plan);
        }
        plans.check_moves()?;
        let mut slots = match base {
            None => v.empty(ty),
            Some(x) => unsafe { lower(v, ty, x, &mut later)? },
        };
        let mut r = Reader { v, from, single: rest[start + 1] == 1, plans: &plans, changes: vec![] };
        let result = unsafe { r.read(first, ty, Place::new(slots.as_mut_ptr(), slots.len())) };
        let result = if r.from.0.is_empty() { result } else { result.and(Err(DAMAGED.into())) };
        if r.changes.len() > REPORT_LIMIT {
            r.changes.truncate(REPORT_LIMIT);
            r.changes[REPORT_LIMIT - 1].push_str(" … further losses omitted");
        }
        unsafe {
            if let Err(e) = result {
                release(&v.slots(ty), &slots);
                if e == INCOMPLETE && !r.changes.is_empty() {
                    return Err(format!("{e}\n{}", r.changes.join("\n")));
                }
                return Err(e);
            }
            Ok((Value::Object(Object::with(v, ty, slots)), r.changes))
        }
    }
}

/// The browser uses exactly the same header. The offsets that follow it are
/// private to this build. They never go into a save or come from a player.
#[cfg(feature = "build")]
pub(crate) fn web(p: &crate::check::Program, inside: &[String], root: Ty) -> (Vec<u8>, Vec<u32>) {
    let v = Types::new(p, p.names, [inside, &[]]);
    let mut w = Writer::new(&v, root);
    let mut lists = vec![];
    for t in w.types.clone() {
        let mut column = |l| {
            let layout = p.layout(l);
            lists.push(l);
            w.number(layout.size as u64);
            w.number(layout.cells.len() as u64);
            for (at, kind) in layout.cells {
                w.number(at as u64);
                w.number(match kind { Cell::Byte => 1, Cell::Single => 4, _ => 8 });
            }
        };
        match t {
            Ty::Struct(s) => v.structs[s as usize].fields.iter().for_each(|f| w.number(f.2 as u64)),
            Ty::Enum(e) => v.enums[e as usize].cases.iter().flat_map(|c| &c.1).for_each(|f| w.number(f.1 as u64)),
            Ty::List(l) => column(l),
            Ty::Map(m) => v.maps[m as usize].1.into_iter().for_each(column),
            _ => unreachable!(),
        }
    }
    (w.out, lists)
}
