koob::fields! {
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Source { pub x: f64, pub y: f64, pub power: f64, pub radius: f64 }
}

koob::fields! {
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Candidate { pub x: f64, pub y: f64, pub health: f64, pub team: i64, pub id: i64 }
}

#[derive(rows::Row)]
pub struct Unit {
    pub id: i64,
    pub team: i64,
    pub x: f64,
    pub y: f64,
    pub health: f64,
    #[row(skip)]
    pub velocity: f64,
}

/// The two visible scalars after the private allocation do not share
/// Koob's ordinary list layout.
#[repr(C, align(32))]
#[derive(rows::Row)]
pub struct Sample {
    pub active: bool,
    #[row(skip)]
    pub label: String,
    pub weight: f32,
    pub id: i64,
}
