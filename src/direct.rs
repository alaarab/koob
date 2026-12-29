//! Replace integer functions in the last game. Only the linker makes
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

pub(super) struct GameCode {
    layout: Layout,
    bodies: Vec<Body>,
    // PartialEq on f64 treats the two zeros as equal.
    floats: Vec<u64>,
}

impl GameCode {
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
        let mut floats = vec![];
        for b in &k.bodies {
            crate::opt::each(&b.code, &mut |i| match i {
                Inst::Float(_, n) => floats.push(n.to_bits()),
                Inst::Wide { ops, .. } => for op in ops {
                    if let crate::ir::Packed::Number(n) = op { floats.push(n.to_bits()); }
                },
                _ => {}
            });
        }
        Self { layout, bodies: k.bodies.clone(), floats }
    }
}

#[derive(Default)]
pub(super) struct Symbols {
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

    fn emit(&self, code: &[Inst], out: &mut Vec<u8>, first: usize, depth: Option<usize>) -> Option<()> {
        let local = |out: &mut Vec<u8>, r| { out.push(0x20); uint(out, first + r as usize); };
        let call = |out: &mut Vec<u8>, name: &str| {
            out.push(0x10);
            uint(out, *self.names.get(name)?);
            Some(())
        };
        for inst in code {
            let dest = match *inst {
                Inst::Int(r, n) => { out.push(0x42); signed(out, n); r }
                Inst::Copy(r, a) => { local(out, a); r }
                Inst::Given(ref results, n, ref args, _) if args.is_empty() && results.len() == 1 => {
                    out.push(0x41);
                    signed(out, i32::try_from(n).ok()? as i64);
                    call(out, "rule_setting")?;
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
                                _ => return None,
                            });
                            out.push(0xad); // i64.extend_i32_u
                        }
                    }
                    r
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
                        _ => return None,
                    }
                    uint(out, spot.from as usize);
                    if store { continue; }
                    r
                }
                Inst::Rounds(..) => continue,
                Inst::Loop(ref body, _) => {
                    out.extend([0x02, 0x40, 0x03, 0x40]);
                    self.emit(body, out, first, Some(0))?;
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
                    self.emit(no, out, first, nested)?;
                    out.push(0x05);
                    self.emit(yes, out, first, nested)?;
                    out.push(0x0b);
                    continue;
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
                    let frame = results.len() > 1;
                    let size = (results.len() * 8).next_multiple_of(16) as i64;
                    if frame {
                        out.push(0x23);
                        uint(out, self.stack?);
                        out.push(0x41);
                        signed(out, size);
                        out.extend([0x6b, 0x24]);
                        uint(out, self.stack?);
                        out.push(0x23);
                        uint(out, self.stack?);
                    }
                    for &r in args { local(out, r); }
                    call(out, &format!("rule{f}"))?;
                    for (k, &r) in results.iter().enumerate() {
                        if frame {
                            out.push(0x23);
                            uint(out, self.stack?);
                            out.extend([0x29, 3]);
                            uint(out, k * 8);
                        }
                        out.push(0x21);
                        uint(out, first + r as usize);
                    }
                    if frame {
                        out.push(0x23);
                        uint(out, self.stack?);
                        out.push(0x41);
                        signed(out, size);
                        out.extend([0x6a, 0x24]);
                        uint(out, self.stack?);
                    }
                    continue;
                }
                Inst::Return(ref values) => {
                    for (k, &r) in values.iter().enumerate() {
                        if first != 0 { out.extend([0x20, 0]); }
                        local(out, r);
                        if first != 0 {
                            out.extend([0x37, 3]);
                            uint(out, k * 8);
                        }
                    }
                    out.push(0x0f);
                    continue;
                }
                _ => return None,
            };
            out.push(0x21);
            uint(out, first + dest as usize);
        }
        Some(())
    }

    pub fn patch(&self, old: &GameCode, new: &GameCode, bytes: &[u8]) -> Result<Edit, &'static str> {
        if old.layout != new.layout || old.floats != new.floats { return Err("layout or constants"); }
        let mut changes = HashMap::new();
        for ((i, a), b) in old.layout.funcs.iter().zip(&old.bodies).zip(&new.bodies) {
            // Includes every location operand. If one shifts in a function
            // we can't encode, rebuild instead of keeping a stale failure.
            if a == b { continue; }
            if a.params != b.params || a.returns != b.returns || a.regs[..a.params] != b.regs[..b.params]
                || (0..a.params as u32).any(|r| a.is_single(r) != b.is_single(r)) {
                return Err("signature");
            }
            if b.params > 998 || b.regs.contains(&true) || b.returns.contains(&true) {
                return Err("packed or float");
            }
            let index = self.names.get(&format!("rule{i}")).and_then(|n| n.checked_sub(self.imports)).ok_or("symbol")?;
            let mut code = vec![1];
            uint(&mut code, b.regs.len() - b.params);
            code.push(0x7e);
            self.emit(&b.code, &mut code, usize::from(b.returns.len() > 1), None).ok_or("instruction")?;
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
        result.filter(|_| changes.is_empty()).map(Edit::Direct).ok_or("code section")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let code = [Inst::Bin(Bin::Sub, 2, 0, 1, 64)];
        assert!(symbols.emit(&code, &mut vec![], 0, None).is_none());
        symbols.names.insert("rule_sub".into(), 129);
        let mut bytes = vec![];
        symbols.emit(&code, &mut bytes, 0, None).unwrap();
        assert_eq!(bytes, [0x20, 0, 0x20, 1, 0x41, 0xc0, 0, 0x10, 0x81, 1, 0x21, 2]);
        assert!(symbols.emit(&[Inst::Bin(Bin::Div, 2, 0, 1, 0)], &mut vec![], 0, None).is_none());
    }
}
