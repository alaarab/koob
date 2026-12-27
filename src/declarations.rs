//! Koob source for a Rust host's records.
use crate::Flat;

/// The type declarations needed by a rule module. Add the Rust types made by
/// `fields!` or `cases!` here. Their nested types come first, once each.
///
/// ```
/// koob::fields! { struct Source { x: i64, y: i64 } }
/// let mut types = koob::Declarations::default();
/// types.add::<Source>().unwrap();
/// assert_eq!(types.source(), "type Source = { x: int, y: int }\n");
/// ```
///
/// In a Cargo build script, generate the module in OUT_DIR. Both Rust float
/// widths are `number`; the module still chooses its precision with FLOAT_BITS.
#[derive(Default)]
pub struct Declarations {
    lines: Vec<(&'static str, String)>,
}

impl Declarations {
    /// Add a type and everything it uses. Reject conflicting declarations
    /// and types without field or case names, such as tuples and arrays.
    pub fn add<T: Flat>(&mut self) -> Result<(), String> {
        let start = self.lines.len();
        if let Err(e) = T::declare(self) {
            self.lines.truncate(start);
            return Err(e);
        }
        Ok(())
    }

    /// The declarations in dependency order, one per line.
    pub fn source(&self) -> String {
        self.lines.iter().map(|(_, line)| line.as_str()).collect()
    }

    #[doc(hidden)]
    pub fn define(&mut self, name: &'static str, line: String) -> Result<&'static str, String> {
        if let Some((_, old)) = self.lines.iter().find(|(n, _)| *n == name) {
            if old != &line {
                return Err(format!("two Rust types have different definitions of `{name}`"));
            }
        } else {
            self.lines.push((name, line));
        }
        Ok(name)
    }
}
