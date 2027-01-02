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

// A command can lose its reader at any write. Stop without panicking or
// changing how a program that loads the compiler handles signals.
#[cfg(live)]
fn output(result: std::io::Result<()>) {
    if let Err(e) = result {
        use std::io::Write as _;
        if e.kind() != std::io::ErrorKind::BrokenPipe {
            let _ = writeln!(std::io::stderr(), "could not write the output: {e}");
        }
        std::process::exit(1);
    }
}
#[cfg(live)]
macro_rules! println {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        crate::output(writeln!(std::io::stdout().lock(), $($arg)*))
    }};
}
#[cfg(live)]
macro_rules! print {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let mut out = std::io::stdout().lock();
        crate::output(write!(out, $($arg)*).and_then(|_| out.flush()))
    }};
}
#[cfg(live)]
macro_rules! eprintln {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        crate::output(writeln!(std::io::stderr().lock(), $($arg)*))
    }};
}

macro_rules! modules {
    ($when:meta: $($name:ident)*) => { $(#[cfg($when)] mod $name;)* };
}
// What turns source files into C.
modules!(feature = "build": budget cgen check cores grow hash ir kernel modules opt page project single small syntax tables web);
// What compiles them into memory, and the command around it. Phones and browsers don't have it.
modules!(host_jit: jit);
modules!(live: bots cause drive editor impact live objects picture replay);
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
