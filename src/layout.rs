//! What a value is made of, and how lists store it.

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Ty {
    Int,
    Float,
    Bool,
    Text,
    Unit,
    /// The type of a block that always leaves early, which fits anywhere.
    Never,
    /// The type of `[]` until something says what it holds.
    Empty,
    Array(u32),
    List(u32),
    /// Two lists of the same length: the keys in order, and their values.
    Map(u32),
    Struct(u32),
    Enum(u32),
}

/// Fixed arrays keep all the slots of one item together, in index order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Array {
    pub item: Ty,
    pub index: Ty,
    pub len: usize,
}

/// What a value consists of: one or more slots, and a struct's slots are its fields', one
/// after another. In variables each slot has 64 bits, and in lists only as many as it needs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slot {
    Int,
    /// A Bool, or which case an enum is.
    Byte,
    Float,
    Text,
    List(u32),
}

impl Slot {
    pub fn is_ref(self) -> bool {
        matches!(self, Slot::Text | Slot::List(_))
    }
}

/// How a slot is stored in a list.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Cell {
    Int,
    Float,
    /// A Float of 32 bits.
    Single,
    Byte,
}

impl Cell {
    pub fn size(self) -> u32 {
        match self {
            Cell::Int | Cell::Float => 8,
            Cell::Single => 4,
            Cell::Byte => 1,
        }
    }
}

/// How the items of a list are stored: the bytes for each, and where each slot is in there.
/// The widest slots come first, so none needs space in front of it.
#[derive(Clone)]
pub struct Layout {
    pub size: u32,
    pub cells: Vec<(u32, Cell)>,
}

pub fn layout(slots: &[Slot], single: bool) -> Layout {
    let mut cells: Vec<(u32, Cell)> = slots.iter().map(|s| (0, match s {
        Slot::Byte => Cell::Byte,
        Slot::Float if single => Cell::Single,
        Slot::Float => Cell::Float,
        _ => Cell::Int,
    })).collect();
    let mut end = 0;
    for size in [8, 4, 1] {
        for c in cells.iter_mut().filter(|c| c.1.size() == size) {
            c.0 = end;
            end += size;
        }
    }
    let widest = cells.iter().map(|c| c.1.size()).max().unwrap_or(1);
    Layout { size: end.next_multiple_of(widest).max(1), cells }
}
