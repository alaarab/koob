//! The Rust layout of a read-only row.
use crate::{Cell, Declarations};

/// A record that a rule can read directly from a slice. Derive this with
/// `#[derive(rows::Row)]` from the companion derive crate. A field marked
/// `#[row(skip)]` stays private to Rust and can have any type.
///
/// # Safety
/// Each offset must identify a real, aligned field of precisely the scalar
/// type described, initialized and immutable for the duration of a shared
/// borrow. This includes fields following padding or a skipped field.
pub unsafe trait Row: Sized {
    const NAME: &'static str;
    const FIELDS: &'static [RowField];
}

#[derive(Clone, Copy, Debug)]
pub struct RowField {
    pub name: &'static str,
    pub offset: usize,
    pub kind: Cell,
}

mod sealed {
    pub trait Scalar {}
}

/// The derive accepts only these scalar representations.
#[doc(hidden)]
pub trait RowScalar: sealed::Scalar {
    const KIND: Cell;
}

macro_rules! scalars {
    ($($t:ty => $kind:ident),*) => {$(
        impl sealed::Scalar for $t {}
        impl RowScalar for $t { const KIND: Cell = Cell::$kind; }
    )*};
}
scalars!(i64 => Int, f64 => Float, f32 => Single, bool => Byte);

impl Declarations {
    /// Add the visible fields of a borrowed Rust record.
    pub fn row<T: Row>(&mut self) -> Result<(), String> {
        let fields: Vec<_> = T::FIELDS.iter().map(|f| {
            let ty = match f.kind {
                Cell::Byte => "boolean",
                Cell::Int => "int",
                Cell::Single | Cell::Float => "number",
            };
            format!("{}: {ty}", f.name)
        }).collect();
        self.define(T::NAME, format!("type {} = {{ {} }}\n", T::NAME, fields.join(", ")))?;
        Ok(())
    }
}
