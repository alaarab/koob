//! The language's compiler. A program in Rust can also use it to run code: see `Script` for
//! code that is loaded while the program runs, and `build` for code that is built into it.
#![cfg_attr(not(live), allow(dead_code))]
#[cfg(feature = "build")]
pub mod build;
mod built;
mod declarations;
mod layout;
mod row;
mod script;

macro_rules! modules {
    ($when:meta: $($name:ident)*) => { $(#[cfg($when)] mod $name;)* };
}
// What turns source files into C.
modules!(feature = "build": budget cgen check cores grow hash ir kernel modules opt page project single small syntax tables web);
// What compiles them into memory, and the command around it. Phones and browsers don't have it.
modules!(host_jit: jit);
modules!(live: bots drive editor impact live objects picture replay);
#[cfg(live)]
pub mod cli;
#[cfg(live)]
mod map;

pub use built::Built;
pub use declarations::Declarations;
pub use row::{Row, RowField, RowScalar};
pub use script::{Args, Batch, Engine, Flat, Gives, List, Object, Quick, RowRule, Script, UncheckedCase, Value};
#[doc(hidden)]
pub use layout::Cell;
#[doc(hidden)]
pub use script::{names_of_cases, names_within, Big, Bigs, Name, Part, RowEntry, Rows, Sink, Source, Takes};

/// The language's name, which is also the extension of its files. It comes from Cargo.toml.
pub const NAME: &str = env!("CARGO_PKG_NAME");
