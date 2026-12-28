//! Exact, in-memory samples for impact. A timed run writes words and bytes
//! only. Compare those directly when both programs have the same layout.
//! Walk the types on a difference so that the report names fields and cases.
use crate::check::{Program, Ty};
use crate::jit::Outcome;
use crate::project::entry;
use crate::syntax::Names;
use std::collections::HashMap;
use std::rc::Rc;

extern "C" {
    fn jit_sample_start(frames: *mut [i64; 3], capacity: i64, buffer: *mut u8, room: i64);
    fn jit_sample_stop() -> i64;
}

#[derive(PartialEq)]
struct Argument {
    ty: Ty,
    at: usize,
    boxed: bool,
}

#[derive(PartialEq)]
enum Kind {
    Struct(Vec<(String, Ty, usize)>),
    Enum(Vec<(String, Vec<Argument>)>),
    List(Ty),
    Map(Ty, Ty),
    Plain,
}

#[derive(PartialEq)]
struct Shape {
    name: String,
    kind: Kind,
    references: Vec<bool>,
}

#[derive(PartialEq)]
pub(crate) struct Schema {
    world: Ty,
    result: Option<Ty>,
    size: (f32, f32),
    types: HashMap<Ty, Shape>,
}

pub(crate) fn result(p: &Program, world: Ty) -> Option<Ty> {
    let i = entry(p, "result")?;
    let f = &p.signatures[i];
    (f.params.len() == 1 && f.params[0].1 == world && f.refs.is_empty() && f.ret != Ty::Unit && p.funcs[i].1.uses == 0).then_some(f.ret)
}

impl Schema {
    pub fn new(p: &Program) -> Rc<Self> {
        let world = p.signatures[entry(p, "start").unwrap()].ret;
        let result = result(p, world);
        let mut types = HashMap::new();
        let mut todo = vec![world];
        todo.extend(result);
        while let Some(t) = todo.pop() {
            if types.contains_key(&t) { continue; }
            let kind = match t {
                Ty::Struct(s) => Kind::Struct(p.types.structs[s as usize].fields.iter().map(|&(name, t, at)| {
                    todo.push(t);
                    (p.names.plain(name), t, at)
                }).collect()),
                Ty::Enum(e) => Kind::Enum(p.types.enums[e as usize].cases.iter().map(|c| {
                    let args = c.fields.iter().zip(&c.boxed).map(|(&(storage, at), &boxed)| {
                        let ty = match (boxed, storage) {
                            (true, Ty::List(l)) => p.types.item(l),
                            _ => storage,
                        };
                        todo.push(ty);
                        Argument { ty, at, boxed }
                    }).collect();
                    (p.names.plain(c.name), args)
                }).collect()),
                Ty::List(l) => {
                    let item = p.types.item(l);
                    todo.push(item);
                    Kind::List(item)
                }
                Ty::Map(m) => {
                    let (key, value) = p.types.map(m);
                    todo.extend([key, value]);
                    Kind::Map(key, value)
                }
                _ => Kind::Plain,
            };
            let references = p.types.slots(t).iter().map(|s| s.is_ref()).collect();
            types.insert(t, Shape { name: Names::without_tags(&p.show(t)), kind, references });
        }
        Rc::new(Self { world, result, size: crate::web::size(p), types })
    }
}

// Only complete samples from this process reach these readers. List items
// follow their length. A text or list slot is prefixed by its byte count.
fn word(data: &mut &[u8]) -> i64 {
    i64::from_ne_bytes(data.split_off(..8).unwrap().try_into().unwrap())
}
fn bytes<'a>(data: &mut &'a [u8]) -> &'a [u8] {
    let n = word(data) as usize;
    data.split_off(..n).unwrap()
}
fn string(data: &[u8]) -> String {
    format!("{:?}", String::from_utf8_lossy(data))
}
fn float(x: i64) -> String {
    let f = f64::from_bits(x as u64);
    if f.is_nan() { format!("NaN({x:#x})") } else { format!("{f:?}") }
}

#[derive(Clone, Copy)]
struct Value<'a> {
    schema: &'a Schema,
    ty: Ty,
    slots: &'a [&'a [u8]],
}
impl<'a> Value<'a> {
    fn shape(self) -> &'a Shape { &self.schema.types[&self.ty] }
    fn part(self, ty: Ty, at: usize) -> Self {
        Self { ty, slots: &self.slots[at..], ..self }
    }
    // A case can gain or lose a recursive box as other cases change.
    // Decode each side in its own layout before comparing the argument.
    fn argument<'b>(self, arg: &Argument, slots: &'b mut Vec<&'a [u8]>) -> Result<Value<'b>, String> where 'a: 'b {
        if !arg.boxed { return Ok(self.part(arg.ty, arg.at)); }
        let mut data = self.slots[arg.at];
        if word(&mut data) != 1 { return Err("missing recursive argument in replay".into()); }
        *slots = self.schema.slots(arg.ty, &mut data);
        Ok(Value { schema: self.schema, ty: arg.ty, slots })
    }
    fn show(self) -> String {
        let get = || i64::from_ne_bytes(self.slots[0].try_into().unwrap());
        match self.ty {
            Ty::Int => get().to_string(),
            Ty::Bool => (get() != 0).to_string(),
            Ty::Float => float(get()),
            Ty::Text => string(self.slots[0]),
            _ => match &self.shape().kind {
                Kind::Enum(cases) => format!("{}.{}", self.shape().name, cases[get() as usize].0),
                _ => self.shape().name.clone(),
            }
        }
    }
    /// Give a concrete example when a whole subtree disappeared. Descend
    /// to the first value instead of dumping a potentially enormous list.
    fn example(self, path: &str) -> (String, String) {
        let mut path = path.to_owned();
        let mut slots = self.slots.to_vec();
        let (mut ty, mut at) = (self.ty, 0);
        loop {
            let here = Value { schema: self.schema, ty, slots: &slots[at..] };
            match &self.schema.types[&ty].kind {
                Kind::Struct(fields) => {
                    let Some((name, t, offset)) = fields.first() else { return (path, "{}".into()); };
                    path += &format!(".{name}");
                    ty = *t;
                    at += offset;
                }
                Kind::List(t) => {
                    let mut items = slots[at];
                    if word(&mut items) == 0 { return (path, "[]".into()); }
                    slots = self.schema.slots(*t, &mut items);
                    path += "[0]";
                    ty = *t;
                    at = 0;
                }
                Kind::Map(k, t) => {
                    let (mut keys, mut items) = (slots[at], slots[at + 1]);
                    if word(&mut keys) == 0 { return (path, "{}".into()); }
                    word(&mut items);
                    let key = Value { schema: self.schema, ty: *k, slots: &self.schema.slots(*k, &mut keys) }.show();
                    slots = self.schema.slots(*t, &mut items);
                    path += &format!("[{key}]");
                    ty = *t;
                    at = 0;
                }
                _ => return (path, here.show()),
            }
        }
    }
    fn difference(self, other: Self, path: &str, depth: usize) -> Result<Option<String>, String> {
        // Several inline structs can sit between any two nested lists.
        if depth > 1024 {
            return Err("more than 1024 nested values in a replay comparison".into());
        }
        let a = self.shape();
        let b = other.shape();
        match (&a.kind, &b.kind) {
            // A type rename is an edit to the code. Compare the fields and
            // selected cases so the edit cannot mask a later change in play.
            (Kind::Struct(left), Kind::Struct(right)) => {
                for (name, t, at) in left {
                    let old = self.part(*t, *at);
                    let Some((_, u, to)) = right.iter().find(|f| f.0 == *name) else {
                        let (at, value) = old.example(&format!("{path}.{name}"));
                        return Ok(Some(format!("{at}: {value} -> <missing>")));
                    };
                    if let Some(d) = old.difference(other.part(*u, *to), &format!("{path}.{name}"), depth + 1)? { return Ok(Some(d)); }
                }
                if let Some((name, t, at)) = right.iter().find(|f| !left.iter().any(|g| g.0 == f.0)) {
                    let (at, value) = other.part(*t, *at).example(&format!("{path}.{name}"));
                    return Ok(Some(format!("{at}: <missing> -> {value}")));
                }
            }
            (Kind::Enum(left), Kind::Enum(right)) => {
                let (case, old) = &left[i64::from_ne_bytes(self.slots[0].try_into().unwrap()) as usize];
                let (next, new) = &right[i64::from_ne_bytes(other.slots[0].try_into().unwrap()) as usize];
                if case != next {
                    return Ok(Some(format!("{path}: {} -> {}", self.show(), other.show())));
                }
                for (i, (x, y)) in old.iter().zip(new).enumerate() {
                    let (mut a, mut b) = (vec![], vec![]);
                    let x = self.argument(x, &mut a)?;
                    let y = other.argument(y, &mut b)?;
                    if let Some(d) = x.difference(y, &format!("{path}.{case}[{i}]"), depth + 1)? { return Ok(Some(d)); }
                }
                if old.len() != new.len() {
                    return Ok(Some(format!("{path}.{case}.length: {} -> {}", old.len(), new.len())));
                }
            }
            (Kind::List(t), Kind::List(u)) => return self.items(other, *t, *u, 0, path, None, depth),
            (Kind::Map(k, t), Kind::Map(l, u)) => {
                if let Some(d) = self.items(other, *k, *l, 0, &format!("{path}.keys"), None, depth)? { return Ok(Some(d)); }
                let mut keys = self.slots[0];
                word(&mut keys);
                return self.items(other, *t, *u, 1, path, Some((*k, keys)), depth);
            }
            _ => {
                let (old, new) = (self.show(), other.show());
                if old != new { return Ok(Some(format!("{path}: {old} -> {new}"))); }
            }
        }
        Ok(None)
    }
    fn items(self, other: Self, t: Ty, u: Ty, at: usize, path: &str, mut keys: Option<(Ty, &[u8])>, depth: usize) -> Result<Option<String>, String> {
        let (mut a, mut b) = (self.slots[at], other.slots[at]);
        let (n, m) = (word(&mut a), word(&mut b));
        if n != m { return Ok(Some(format!("{path}.length: {n} -> {m}"))); }
        // There are no item values to compare in an empty collection.
        if n == 0 || a.is_empty() && b.is_empty() { return Ok(None); }
        for i in 0..n {
            let key = match &mut keys {
                None => i.to_string(),
                Some((ty, data)) => Value { schema: self.schema, ty: *ty, slots: &self.schema.slots(*ty, data) }.show(),
            };
            let x = Value { schema: self.schema, ty: t, slots: &self.schema.slots(t, &mut a) };
            let y = Value { schema: other.schema, ty: u, slots: &other.schema.slots(u, &mut b) };
            if let Some(d) = x.difference(y, &format!("{path}[{key}]"), depth + 1)? { return Ok(Some(d)); }
        }
        Ok(None)
    }
}

impl Schema {
    fn slots<'a>(&self, t: Ty, data: &mut &'a [u8]) -> Vec<&'a [u8]> {
        self.types[&t].references.iter().map(|&reference| {
            if reference { bytes(data) } else { data.split_off(..8).unwrap() }
        }).collect()
    }
}

// Names and argument order match the canvas operations in runtime.c.
const DRAW: [(&str, &[&str]); 7] = [
    ("clear", &[]), ("rect", &["x", "y", "width", "height"]), ("circle", &["x", "y", "radius"]),
    ("pie", &["x", "y", "radius", "from", "to"]), ("line", &["x1", "y1", "x2", "y2", "width"]),
    ("label", &["x", "y", "size"]), ("picture", &["x", "y", "width", "height", "turn"]),
];

struct Frame<'a> {
    schema: &'a Schema,
    data: &'a [u8],
}
impl Frame<'_> {
    fn value(&mut self, other: &mut Self, t: Ty, u: Ty, path: &str) -> Result<Option<String>, String> {
        let (mut a, mut b) = (bytes(&mut self.data), bytes(&mut other.data));
        word(&mut a);
        word(&mut b);
        let x = Value { schema: self.schema, ty: t, slots: &self.schema.slots(t, &mut a) };
        let y = Value { schema: other.schema, ty: u, slots: &other.schema.slots(u, &mut b) };
        x.difference(y, path, 0)
    }
    fn event(&mut self) -> usize {
        if self.data.is_empty() { 9 } else { word(&mut self.data) as usize }
    }
    fn describe(&mut self, event: usize, draw: usize, output: usize) -> (String, String) {
        match event {
            9 => (String::new(), "<missing>".into()),
            8 => {
                let ty = self.schema.result.unwrap();
                let mut data = bytes(&mut self.data);
                word(&mut data);
                Value { schema: self.schema, ty, slots: &self.schema.slots(ty, &mut data) }.example("result")
            }
            7 => (format!("show[{output}]"), string(bytes(&mut self.data))),
            _ => {
                let (name, args) = DRAW[event];
                let mut parts: Vec<_> = args.iter().map(|_| float(word(&mut self.data))).collect();
                if event != 6 { parts.push(word(&mut self.data).to_string()); }
                if event >= 5 { parts.push(string(bytes(&mut self.data))); }
                (format!("draw[{draw}]"), format!("{name}({})", parts.join(", ")))
            }
        }
    }
    fn difference(mut self, mut other: Self) -> Result<Option<String>, String> {
        let world = other.schema.world;
        if let Some(d) = self.value(&mut other, self.schema.world, world, "world")? { return Ok(Some(d)); }
        let mut draw = 0;
        let mut output = 0;
        loop {
            let (a, b) = (self.event(), other.event());
            if a != b {
                let (old_path, x) = self.describe(a, draw, output);
                let (new_path, y) = other.describe(b, draw, output);
                if a == 9 || old_path == new_path { return Ok(Some(format!("{new_path}: {x} -> {y}"))); }
                if b == 9 || a > b { return Ok(Some(format!("{old_path}: {x} -> <missing>"))); }
                return Ok(Some(format!("{new_path}: <missing> -> {y}")));
            }
            match a {
                9 => return Ok(None),
                8 => {
                    let u = other.schema.result.unwrap();
                    if let Some(d) = self.value(&mut other, self.schema.result.unwrap(), u, "result")? { return Ok(Some(d)); }
                }
                7 => {
                    let (x, y) = (bytes(&mut self.data), bytes(&mut other.data));
                    if x != y { return Ok(Some(format!("show[{output}]: {} -> {}", string(x), string(y)))); }
                    output += 1;
                }
                _ => {
                    let (name, args) = DRAW[a];
                    for arg in args {
                        let (x, y) = (word(&mut self.data), word(&mut other.data));
                        if x != y { return Ok(Some(format!("draw[{draw}].{name}.{arg}: {} -> {}", float(x), float(y)))); }
                    }
                    if a != 6 {
                        let (x, y) = (word(&mut self.data), word(&mut other.data));
                        if x != y { return Ok(Some(format!("draw[{draw}].{name}.color: {x} -> {y}"))); }
                    }
                    if a >= 5 {
                        let (x, y) = (bytes(&mut self.data), bytes(&mut other.data));
                        let arg = if a == 5 { "text" } else { "file" };
                        if x != y { return Ok(Some(format!("draw[{draw}].{name}.{arg}: {} -> {}", string(x), string(y)))); }
                    }
                    draw += 1;
                }
            }
        }
    }
}

pub(crate) struct Trace {
    schema: Rc<Schema>,
    frames: Vec<[i64; 3]>,
    data: Vec<u8>,
}
impl Trace {
    pub fn run(schema: Rc<Schema>, run: impl FnOnce() -> Outcome) -> (Outcome, Result<Self, String>) {
        // Only the thread playing this game can write to these buffers.
        // jit_sample_stop returns the number of fully written frames, or
        // a negative error code. Ignore any bytes left by a timed-out call.
        let mut frames = Vec::with_capacity(65536);
        let mut data = Vec::with_capacity(64 << 20);
        unsafe { jit_sample_start(frames.as_mut_ptr(), frames.capacity() as i64, data.as_mut_ptr(), data.capacity() as i64) };
        let result = run();
        let trace = unsafe {
            match jit_sample_stop() {
                -1 => Err("too many samples in one replay".into()),
                -2 => Err("one replay exceeds 64 MiB of samples or 500 nested lists".into()),
                n => {
                    frames.set_len(n as usize);
                    frames.shrink_to_fit();
                    let used = frames.last().map_or(0, |f| f[2] as usize);
                    data.set_len(used);
                    data.shrink_to_fit();
                    Ok(Self { schema, frames, data })
                }
            }
        };
        (result, trace)
    }

    pub fn len(&self) -> usize { self.frames.len() }
    pub fn size(&self) -> usize { self.data.len() }

    fn frame(&self, i: usize) -> Frame<'_> {
        let [_, start, end] = self.frames[i];
        Frame { schema: &self.schema, data: &self.data[start as usize..end as usize] }
    }

    pub fn difference(&self, other: &Self, partial: bool) -> Result<Option<(i64, String, bool)>, String> {
        let same = self.schema == other.schema;
        let compare = |i, j| {
            let (a, b) = (self.frame(i), other.frame(j));
            if same && a.data == b.data { return Ok(None); }
            if self.schema.size != other.schema.size {
                return Ok(Some(format!("draw.size: {:?} -> {:?}", self.schema.size, other.schema.size)));
            }
            a.difference(b)
        };
        let end = || {
            if self.len() == 0 || other.len() == 0 { return Ok::<_, String>(false); }
            let (mut a, mut b) = (self.frame(self.len() - 1), other.frame(other.len() - 1));
            Ok(a.value(&mut b, self.schema.world, other.schema.world, "world")?.is_none())
        };
        let n = self.len().min(other.len());
        for i in 0..n {
            let (a, b) = (self.frames[i][0], other.frames[i][0]);
            if a != b { return Ok(Some((a.min(b), format!("tick: {a} -> {b}"), end()?))); }
            if let Some(d) = compare(i, i)? { return Ok(Some((a, d, end()?))); }
        }
        if !partial && self.len() != other.len() {
            let at = |trace: &Self| trace.frames.get(n).map(|f| f[0]);
            let show = |t: Option<i64>| t.map_or_else(|| "<end>".into(), |x| x.to_string());
            return Ok(Some((at(self).or(at(other)).unwrap(), format!("tick: {} -> {}", show(at(self)), show(at(other))), end()?)));
        }
        Ok(None)
    }
}
