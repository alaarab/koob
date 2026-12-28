//! A deterministic host can use the replay runner with any rule loader.
//!
//! The build script and host must agree on every visible field.
//!
//! ```
//! let _ = koob::built_rows!("pick", inside::model::Unit).unwrap();
//! ```
//!
//! Reordering two integers still needs a fresh build of the rule.
//!
//! ```compile_fail,E0080
//! #[derive(rows::Row)]
//! struct Unit {
//!     team: i64, id: i64, x: f64, y: f64, health: f64,
//!     #[row(skip)] velocity: f64,
//! }
//! let _ = koob::built_rows!("pick", Unit);
//! ```
//!
//! A different Rust record cannot stand in for the one that was bound.
//!
//! ```compile_fail,E0308
//! let pick = koob::built_rows!("pick", inside::model::Unit).unwrap();
//! pick.one(&[0_i64], &[0], 0).unwrap();
//! ```
//!
//! No references, owned strings or unaligned fields may cross the boundary.
//!
//! ```compile_fail,E0277
//! #[derive(rows::Row)]
//! struct Unit { value: &'static i64 }
//! ```
//!
//! ```compile_fail,E0277
//! #[derive(rows::Row)]
//! struct Unit { label: String }
//! ```
//!
//! ```compile_fail
//! #[derive(rows::Row)]
//! #[repr(packed)]
//! struct Unit { value: i64 }
//! ```
//!
//! A short-lived slice cannot be used after its owner is gone.
//!
//! ```compile_fail,E0597
//! let pick = koob::built_rows!("pick", inside::model::Unit).unwrap();
//! let slice;
//! {
//!     let units = Vec::new();
//!     slice = units.as_slice();
//! }
//! pick.one(slice, &[0], 0).unwrap();
//! ```
pub mod count;
pub mod model;
pub mod replay;

#[cfg(all(test, feature = "live"))]
mod row_tests;
