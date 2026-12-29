const BLUE: u32 = 0x4080ff;
pub struct Ink { base: u32 } pub fn ink() -> Ink { Ink { base: BLUE } } pub fn sample(i: &Ink) -> u32 { i.base }
