//! Replace functions in the last game. Only the linker makes
//! addresses. Temporary exports tell us which code entries to replace.
use crate::check::{Cell, Program, Slot};
use crate::ir::{Bin, Body, Inst, Un};
use crate::kernel::Kernel;
use crate::web::Game;
use std::collections::HashMap;

#[derive(PartialEq)]
struct Layout {
    roots: Vec<(usize, bool)>,
    state: Vec<Slot>,
    save: (Vec<u8>, Vec<u32>),
    lists: Vec<Vec<Slot>>,
    single: bool,
    tables: Vec<Vec<i64>>,
    objects: Vec<crate::tables::Object>,
    settings: usize,
    funcs: Vec<usize>,
}

pub(super) enum Edit {
    Clang(&'static str),
    Same,
    Direct(Vec<u8>),
}

#[derive(PartialEq)]
pub(super) struct GameCode {
    layout: Layout,
    bodies: Vec<Body>,
    // Only the bits take part in comparisons. Emit from the original kernel.
    floats: Vec<Vec<u64>>,
}

impl GameCode {
    pub fn same_entries(&self, roots: &[usize], single: bool) -> bool {
        self.layout.single == single && self.layout.roots.iter().map(|r| r.0).eq(roots.iter().copied())
    }

    pub fn new(p: &Program, inside: &[String], g: &Game, k: &Kernel, settings: usize) -> Self {
        let ty = p.signatures[g.start].ret;
        let roots = [g.start, g.update, g.draw].into_iter().chain(g.sound)
            .map(|i| (i, i != g.start && p.signatures[i].params[0].2)).collect();
        let layout = Layout {
            roots, state: p.types.slots(ty), save: crate::script::save::web(p, inside, ty),
            lists: (0..p.types.list_count()).map(|i| p.types.slots(p.types.item(i))).collect(),
            single: p.single, tables: p.tables.values.clone(), objects: p.tables.objects.clone(),
            settings, funcs: k.funcs.clone(),
        };
        let mut bodies = k.bodies.clone();
        let floats = bodies.iter_mut().map(|b| {
            let mut bits = vec![];
            constants(&mut b.code, &mut bits);
            bits
        }).collect();
        Self { layout, bodies, floats }
    }
}

// A NaN differs from itself and the two zeros compare equal. Move the
// constants out of the copy used as a key, preserving even NaN payloads.
fn constants(code: &mut [Inst], bits: &mut Vec<u64>) {
    for inst in code {
        match inst {
            Inst::Float(_, n) => bits.push(std::mem::take(n).to_bits()),
            Inst::Wide { ops, .. } => for op in ops {
                if let crate::ir::Packed::Number(n) = op { bits.push(std::mem::take(n).to_bits()); }
            },
            Inst::If(_, yes, no) => { constants(yes, bits); constants(no, bits); }
            Inst::Loop(body, _) => constants(body, bits),
            _ => {}
        }
    }
}

// Each call borrows the start of this function's frame for its
// result. Lists live above that area until the function returns.
#[derive(Default)]
struct Frame {
    size: usize,
    lists: HashMap<u32, usize>,
}

impl Frame {
    fn new(b: &Body) -> Self {
        let mut result = 0;
        let mut frame = Self::default();
        crate::opt::each(&b.code, &mut |inst| match *inst {
            Inst::Call(ref v, ..) if v.len() > 1 => result = result.max(v.len() * 8),
            Inst::Stack { r, room, size, varies, .. } => {
                frame.lists.insert(r, frame.size);
                frame.size += (32 + (room * size) as usize + 16 * varies as usize).next_multiple_of(16);
            }
            _ => {}
        });
        let result = result.next_multiple_of(16);
        for at in frame.lists.values_mut() { *at += result; }
        frame.size += result;
        frame
    }

    fn adjust(&self, out: &mut Vec<u8>, stack: Option<usize>, enter: bool) -> Option<()> {
        if self.size != 0 {
            out.push(0x23);
            uint(out, stack?);
            out.push(0x41);
            signed(out, self.size as i64);
            out.extend([if enter { 0x6b } else { 0x6a }, 0x24]);
            uint(out, stack?);
        }
        Some(())
    }
}

#[derive(Default)]
pub(super) struct Symbols {
    pub texts: std::sync::Arc<HashMap<String, usize>>,
    imports: usize,
    stack: Option<usize>,
    names: HashMap<String, usize>,
}

fn uint(out: &mut Vec<u8>, mut n: usize) {
    while n >= 128 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
}

fn signed(out: &mut Vec<u8>, mut n: i64) {
    loop {
        let b = n as u8 & 127;
        n >>= 7;
        if (n == 0 && b < 64) || (n == -1 && b >= 64) {
            out.push(b);
            return;
        }
        out.push(b | 128);
    }
}

fn put(out: &mut Vec<u8>, bytes: &[u8]) {
    uint(out, bytes.len());
    out.extend(bytes);
}

fn byte(input: &mut &[u8]) -> Option<u8> {
    let (&b, rest) = input.split_first()?;
    *input = rest;
    Some(b)
}

fn number(input: &mut &[u8]) -> Option<usize> {
    let mut n = 0u32;
    for shift in (0..32).step_by(7) {
        let b = byte(input)?;
        if shift == 28 && b > 15 { return None; }
        n |= ((b & 127) as u32) << shift;
        if b < 128 { return Some(n as usize); }
    }
    None
}

fn take<'a>(input: &mut &'a [u8]) -> Option<&'a [u8]> {
    let n = number(input)?;
    let (bytes, rest) = input.split_at_checked(n)?;
    *input = rest;
    Some(bytes)
}

fn sections(bytes: &[u8], mut change: impl FnMut(u8, &[u8]) -> Option<Option<Vec<u8>>>) -> Option<Vec<u8>> {
    let mut input = bytes.strip_prefix(b"\0asm\x01\0\0\0")?;
    let mut out = bytes[..8].to_vec();
    while !input.is_empty() {
        let id = byte(&mut input)?;
        let data = take(&mut input)?;
        out.push(id);
        put(&mut out, change(id, data)?.as_deref().unwrap_or(data));
    }
    Some(out)
}

impl Symbols {
    pub fn has_rule(&self, i: usize) -> bool {
        self.names.contains_key(&format!("rule{i}"))
    }

    pub fn read(bytes: &mut Vec<u8>) -> Option<Self> {
        let mut symbols = Self::default();
        *bytes = sections(bytes, |id, mut input| {
            if id == 2 {
                symbols.imports = number(&mut input)?;
                for _ in 0..symbols.imports {
                    take(&mut input)?;
                    take(&mut input)?;
                    if byte(&mut input)? != 0 { return None; }
                    number(&mut input)?;
                }
            }
            if id != 7 { return Some(None); }
            let mut public = vec![];
            for _ in 0..number(&mut input)? {
                let before = input;
                let name = std::str::from_utf8(take(&mut input)?).ok()?;
                let kind = byte(&mut input)?;
                let index = number(&mut input)?;
                if kind == 3 && name == "__stack_pointer" {
                    symbols.stack = Some(index);
                } else if kind == 0 && name.starts_with("rule") {
                    symbols.names.insert(name.to_owned(), index);
                } else {
                    public.push(&before[..before.len() - input.len()]);
                }
            }
            let mut out = vec![];
            uint(&mut out, public.len());
            for export in public { out.extend(export); }
            Some(Some(out))
        })?;
        Some(symbols)
    }

    fn emit(&self, code: &[Inst], out: &mut Vec<u8>, body: &Body, frame: &Frame, depth: Option<usize>) -> Option<()> {
        let first = usize::from(body.returns.len() > 1);
        let raw = |out: &mut Vec<u8>, r| { out.push(0x20); uint(out, first + r as usize); };
        let local = |out: &mut Vec<u8>, r| {
            raw(out, r);
            if body.is_single(r) { out.push(0xbb); }
        };
        let set = |out: &mut Vec<u8>, r| {
            if body.is_single(r) { out.push(0xb6); }
            out.push(0x21);
            uint(out, first + r as usize);
        };
        let call = |out: &mut Vec<u8>, name: &str| {
            out.push(0x10);
            uint(out, *self.names.get(name)?);
            Some(())
        };
        for inst in code {
            let dest = match *inst {
                Inst::Float(r, n) => { out.push(0x44); out.extend(n.to_le_bytes()); r }
                Inst::Int(r, n) => { out.push(0x42); signed(out, n); r }
                Inst::Copy(r, a) => { local(out, a); r }
                Inst::Given(ref results, n, ref args, _) if args.is_empty() && results.len() == 1 => {
                    out.push(0x41);
                    signed(out, i32::try_from(n).ok()? as i64);
                    call(out, "rule_setting")?;
                    if body.regs[results[0] as usize] { out.push(0xbf); }
                    results[0]
                }
                Inst::Un(op, r, a) if op.gives_int() => {
                    if op == Un::HighestBit { out.extend([0x42, 63]); }
                    local(out, a);
                    match op {
                        Un::Not => out.extend([0x50, 0xad]),
                        Un::LowestBit => out.push(0x7a),
                        Un::HighestBit => out.extend([0x79, 0x7d]),
                        Un::CountBits => out.push(0x7b),
                        _ => return None,
                    }
                    r
                }
                Inst::Un(op, r, a) => {
                    if op == Un::Sqrt && body.is_single(r) && body.is_single(a) {
                        raw(out, a);
                        out.extend([0x91, 0xbb]);
                    } else {
                        local(out, a);
                        match op {
                            Un::FNeg => out.push(0x9a), Un::FAbs => out.push(0x99),
                            Un::Sqrt => out.push(0x9f), Un::Floor => out.push(0x9c),
                            Un::Ceil => out.push(0x9b), Un::ToFloat => out.push(0xb9),
                            Un::ToSingle => out.extend([0xb4, 0xbb]),
                            Un::Round => out.extend([0xb6, 0xbb]),
                            _ => return None,
                        }
                    }
                    r
                }
                Inst::Bin(op @ (Bin::FAdd | Bin::FSub | Bin::FMul | Bin::FDiv), r, a, b, _) => {
                    let opcode = match op { Bin::FAdd => 0xa0, Bin::FSub => 0xa1, Bin::FMul => 0xa2, _ => 0xa3 };
                    if body.is_single(r) && body.is_single(a) && body.is_single(b) {
                        raw(out, a);
                        raw(out, b);
                        out.extend([opcode - 14, 0xbb]);
                    } else {
                        local(out, a);
                        local(out, b);
                        out.push(opcode);
                    }
                    r
                }
                Inst::Bin(op, r, a, b, loc) => {
                    local(out, a);
                    local(out, b);
                    match op {
                        Bin::Add | Bin::Sub | Bin::Mul | Bin::Div | Bin::Rem => {
                            out.push(0x41);
                            signed(out, loc as i32 as i64);
                            call(out, match op {
                                Bin::Add => "rule_add", Bin::Sub => "rule_sub", Bin::Mul => "rule_mul",
                                Bin::Div => "rule_div", _ => "rule_rem",
                            })?;
                        }
                        Bin::FMin | Bin::FMax => {
                            if body.is_single(a) || body.is_single(b) { return None; }
                            call(out, if op == Bin::FMin { "rule_min" } else { "rule_max" })?;
                        }
                        Bin::AddFast | Bin::AddWrap => out.push(0x7c),
                        Bin::SubFast | Bin::SubWrap => out.push(0x7d),
                        Bin::MulFast | Bin::MulWrap => out.push(0x7e),
                        Bin::DivFast => out.push(0x7f),
                        Bin::RemFast => out.push(0x81),
                        Bin::And => out.push(0x83),
                        Bin::Or => out.push(0x84),
                        Bin::Xor => out.push(0x85),
                        Bin::Left => out.push(0x86),
                        Bin::Right => out.push(0x87),
                        Bin::Distance => {
                            out.extend([0x7d, 0x42, 0]);
                            local(out, a);
                            local(out, b);
                            out.extend([0x55, 0x1b]);
                        }
                        _ => {
                            out.push(match op {
                                Bin::Eq => 0x51, Bin::Ne => 0x52, Bin::Lt => 0x53,
                                Bin::Gt => 0x55, Bin::Le => 0x57, Bin::Ge => 0x59,
                                Bin::FEq => 0x61, Bin::FNe => 0x62, Bin::FLt => 0x63,
                                Bin::FGt => 0x64, Bin::FLe => 0x65, Bin::FGe => 0x66,
                                _ => return None,
                            });
                            out.push(0xad); // i64.extend_i32_u
                        }
                    }
                    r
                }
                Inst::Stack { r, list, room, varies, .. } => {
                    out.push(0x23);
                    uint(out, self.stack?);
                    out.push(0x41);
                    signed(out, *frame.lists.get(&r)? as i64);
                    out.push(0x6a);
                    if varies { out.extend([0x41, 16, 0x72]); }
                    out.push(0xad);
                    set(out, r);
                    // Even a fixed-size list can use the ordinary checked
                    // item instruction if its header is filled in here.
                    for (at, value) in [(0, 1), (8, room), (16, room)] {
                        local(out, r);
                        out.extend([0xa7, 0x42]);
                        signed(out, value);
                        out.extend([0x37, 3, at]);
                    }
                    local(out, r);
                    out.push(0xa7);
                    call(out, &format!("rule_list{list}"))?;
                    out.extend([0x37, 3, 24]);
                    continue;
                }
                Inst::Len(r, a) => {
                    local(out, a);
                    out.extend([0xa7, 0x29, 3, 8]);
                    r
                }
                Inst::Item(r, list, i, size, _) | Inst::KnownItem(r, list, i, size) | Inst::Row(r, list, i, _, size, _) => {
                    // Check the full signed index as unsigned before narrowing
                    // anything to a Wasm address. Rows already point at data.
                    if let Inst::Item(_, _, _, _, loc) | Inst::Row(_, _, _, _, _, loc) = *inst {
                        local(out, i);
                        if let Inst::Row(_, _, _, len, _, _) = *inst {
                            local(out, len);
                        } else {
                            local(out, list);
                            out.extend([0xa7, 0x29, 3, 8]);
                        }
                        out.push(0x41);
                        signed(out, loc as i32 as i64);
                        call(out, "rule_index")?;
                    }
                    local(out, list);
                    if !matches!(inst, Inst::Row(..)) { out.extend([0x42, 32, 0x7c]); }
                    local(out, i);
                    out.push(0x42);
                    signed(out, size as i64);
                    out.extend([0x7e, 0x7c]);
                    r
                }
                Inst::Load(r, at, spot) | Inst::Store(at, spot, r) => {
                    let store = matches!(inst, Inst::Store(..));
                    local(out, at);
                    out.push(0xa7);
                    if store { local(out, r); }
                    match (store, spot.cell) {
                        (false, Cell::Int) => out.extend([0x29, 3]),
                        (false, Cell::Byte) => out.extend([0x31, 0]),
                        (true, Cell::Int) => out.extend([0x37, 3]),
                        (true, Cell::Byte) => out.extend([0x3c, 0]),
                        (false, Cell::Float) => out.extend([0x2b, 3]),
                        (true, Cell::Float) => out.extend([0x39, 3]),
                        (false, Cell::Single) => out.extend([0x2a, 2]),
                        (true, Cell::Single) => out.extend([0xb6, 0x38, 2]),
                    }
                    uint(out, spot.from as usize);
                    if store { continue; }
                    if spot.cell == Cell::Single { out.push(0xbb); }
                    r
                }
                Inst::Rounds(..) => continue,
                Inst::Loop(ref loop_body, _) => {
                    out.extend([0x02, 0x40, 0x03, 0x40]);
                    self.emit(loop_body, out, body, frame, Some(0))?;
                    out.extend([0x0c, 0, 0x0b, 0x0b]);
                    continue;
                }
                Inst::Break | Inst::Continue => {
                    out.push(0x0c);
                    uint(out, depth? + usize::from(matches!(inst, Inst::Break)));
                    continue;
                }
                Inst::If(r, ref yes, ref no) => {
                    local(out, r);
                    out.extend([0x50, 0x04, 0x40]); // i64.eqz, if
                    let nested = depth.map(|d| d + 1);
                    self.emit(no, out, body, frame, nested)?;
                    out.push(0x05);
                    self.emit(yes, out, body, frame, nested)?;
                    out.push(0x0b);
                    continue;
                }
                Inst::Text(r, ref text) => {
                    out.push(0x41);
                    signed(out, i32::try_from(*self.texts.get(text.as_ref())?).ok()? as i64);
                    call(out, "rule_text")?;
                    r
                }
                Inst::Desc(r, l) => {
                    call(out, &format!("rule_list{l}"))?;
                    r
                }
                Inst::Runtime(result, name, ref args, _) => {
                    for &r in args { local(out, r); }
                    call(out, &format!("rule_rt_{name}"))?;
                    let Some(r) = result else { continue };
                    r
                }
                Inst::Call(ref results, f, ref args, _) => {
                    // A struct result is an extra first argument. Give the
                    // callee a fresh aligned area even on a recursive call.
                    let multiple = results.len() > 1;
                    if multiple {
                        out.push(0x23);
                        uint(out, self.stack?);
                    }
                    // A 32-bit program may have f32 parameters at this
                    // boundary. Leave these calls to clang.
                    if !body.single.is_empty() && args.iter().any(|&r| body.regs[r as usize]) { return None; }
                    for &r in args { local(out, r); }
                    call(out, &format!("rule{f}"))?;
                    for (k, &r) in results.iter().enumerate() {
                        if multiple {
                            out.push(0x23);
                            uint(out, self.stack?);
                            out.extend([if body.regs[r as usize] { 0x2b } else { 0x29 }, 3]);
                            uint(out, k * 8);
                        }
                        set(out, r);
                    }
                    continue;
                }
                Inst::Return(ref values) => {
                    for (k, &r) in values.iter().enumerate() {
                        if first != 0 { out.extend([0x20, 0]); }
                        local(out, r);
                        if first != 0 {
                            out.extend([if body.regs[r as usize] { 0x39 } else { 0x37 }, 3]);
                            uint(out, k * 8);
                        }
                    }
                    frame.adjust(out, self.stack, false)?;
                    out.push(0x0f);
                    continue;
                }
                _ => return None,
            };
            set(out, dest);
        }
        Some(())
    }

    pub fn patch(&self, old: &GameCode, new: &GameCode, kernel: &Kernel, bytes: &[u8]) -> Result<Edit, &'static str> {
        if old.layout != new.layout { return Err("layout or constants"); }
        let mut changes = HashMap::new();
        for (k, ((i, a), b)) in old.layout.funcs.iter().zip(&old.bodies).zip(&new.bodies).enumerate() {
            // Includes every location operand. If one shifts in a function
            // we can't encode, rebuild instead of keeping a stale failure.
            if a == b && old.floats[k] == new.floats[k] { continue; }
            let b = &kernel.bodies[k];
            if a.params != b.params || a.returns != b.returns || a.regs[..a.params] != b.regs[..b.params]
                || (0..a.params as u32).any(|r| a.is_single(r) != b.is_single(r)) {
                return Err("signature");
            }
            if b.params > 998 { return Err("packed"); }
            let index = self.names.get(&format!("rule{i}")).and_then(|n| n.checked_sub(self.imports)).ok_or("symbol")?;
            let mut code = vec![];
            let locals = &b.regs[b.params..];
            let types = locals.iter().enumerate().map(|(i, &float)| {
                if !float { 0x7e } else if b.is_single((i + b.params) as u32) { 0x7d } else { 0x7c }
            }).collect::<Vec<_>>();
            uint(&mut code, types.chunk_by(|a, b| a == b).count());
            for run in types.chunk_by(|a, b| a == b) {
                uint(&mut code, run.len());
                code.push(run[0]);
            }
            let frame = Frame::new(b);
            frame.adjust(&mut code, self.stack, true).ok_or("stack pointer")?;
            self.emit(&b.code, &mut code, b, &frame, None).ok_or("instruction")?;
            code.extend([0, 0x0b]); // unreachable after a return, end
            changes.insert(index, code);
        }
        if changes.is_empty() { return Ok(Edit::Same); }
        let result = sections(bytes, |id, mut input| {
            if id != 10 { return Some(None); }
            let mut out = vec![];
            let count = number(&mut input)?;
            uint(&mut out, count);
            for i in 0..count {
                let body = take(&mut input)?;
                put(&mut out, changes.remove(&i).as_deref().unwrap_or(body));
            }
            input.is_empty().then_some(Some(out))
        });
        let bytes = result.filter(|_| changes.is_empty()).ok_or("code section")?;
        checked(bytes)
    }
}

// Validate the bytes we will send, including the types of calls into
// the linked code. On a mismatch the caller still has the full program.
fn checked(bytes: Vec<u8>) -> Result<Edit, &'static str> {
    wasmparser::validate(&bytes).map_err(|_| "invalid module")?;
    Ok(Edit::Direct(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_bits() {
        let key = |n| {
            let mut code = vec![Inst::Loop(vec![Inst::If(0, vec![Inst::Float(1, n)], vec![])], None)];
            let mut bits = vec![];
            constants(&mut code, &mut bits);
            (code, bits)
        };
        assert_eq!(key(f64::NAN), key(f64::NAN));
        assert_ne!(key(f64::NAN), key(f64::from_bits(f64::NAN.to_bits() + 1)));
        assert_ne!(key(0.0), key(-0.0));
    }

    #[test]
    fn wrong_conversion_falls_back() {
        // (i64) -> f32. Both opcodes return f32, but only the first
        // accepts the argument on the stack.
        let mut bytes = b"\0asm\x01\0\0\0\x01\x06\x01\x60\x01\x7e\x01\x7d\x03\x02\x01\0\x0a\x07\x01\x05\0\x20\0\xb4\x0b".to_vec();
        assert!(checked(bytes.clone()).is_ok());
        let op = bytes.len() - 2;
        bytes[op] = 0xb6;
        assert!(matches!(checked(bytes), Err("invalid module")));
    }

    #[test]
    fn lengths_and_constants() {
        for n in [0, 127, 128, 624485, u32::MAX as usize] {
            let mut bytes = vec![];
            uint(&mut bytes, n);
            let mut input = bytes.as_slice();
            assert_eq!(number(&mut input), Some(n));
            assert!(input.is_empty());
        }
        assert_eq!(number(&mut &[0x80][..]), None);
        assert_eq!(number(&mut &[0xff; 5][..]), None);
        for (n, expected) in [
            (63, vec![63]), (64, vec![0xc0, 0]), (-64, vec![64]), (-65, vec![0xbf, 0x7f]),
            (-624485, vec![0x9b, 0xf1, 0x59]),
            (i64::MIN, [vec![0x80; 9], vec![0x7f]].concat()),
            (i64::MAX, [vec![0xff; 9], vec![0]].concat()),
        ] {
            let mut bytes = vec![];
            signed(&mut bytes, n);
            assert_eq!(bytes, expected);
        }
    }

    #[test]
    fn imports_count_toward_function_numbers() {
        let mut bytes = b"\0asm\x01\0\0\0\x02\x07\x01\x01a\x01b\0\0\x07\x11\x02\x05rule7\0\x01\x05start\0\x02".to_vec();
        let symbols = Symbols::read(&mut bytes).unwrap();
        assert_eq!(symbols.names["rule7"] - symbols.imports, 0);
        assert!(bytes.ends_with(b"\x07\x09\x01\x05start\0\x02"));
        bytes.pop();
        assert!(Symbols::read(&mut bytes).is_none());
    }

    #[test]
    fn checked_arithmetic_needs_its_helper() {
        let mut symbols = Symbols::default();
        let body = Body { params: 2, regs: vec![false; 3], returns: vec![false], code: vec![], single: vec![], origins: vec![] };
        let code = [Inst::Bin(Bin::Sub, 2, 0, 1, 64)];
        assert!(symbols.emit(&code, &mut vec![], &body, &Frame::default(), None).is_none());
        symbols.names.insert("rule_sub".into(), 129);
        let mut bytes = vec![];
        symbols.emit(&code, &mut bytes, &body, &Frame::default(), None).unwrap();
        assert_eq!(bytes, [0x20, 0, 0x20, 1, 0x41, 0xc0, 0, 0x10, 0x81, 1, 0x21, 2]);
        assert!(symbols.emit(&[Inst::Bin(Bin::Div, 2, 0, 1, 0)], &mut vec![], &body, &Frame::default(), None).is_none());
    }
}
