//! Recursive-descent parser turning tokens into `ql-ast` nodes.
//!
//! Two entry points: [`parse_source`] for program sources and [`parse_interface_source`]
//! for `.qi` interface artifacts.

mod error;
mod parser;

pub use error::ParseError;
pub use parser::{parse_interface_source, parse_source};

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
