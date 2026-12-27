koob::fields! {
    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Source { pub x: f64, pub y: f64, pub power: f64, pub radius: f64 }
}
