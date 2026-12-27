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
