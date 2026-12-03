//! Source formatting: [`format_source`] reprints a program in canonical style.
//!
//! The formatter walks the AST and writes one canonical layout per construct, so that
//! formatting an already formatted file is a no-op. Comments are not in the AST, so
//! they are read from the lexer's trivia channel and replayed by source offset;
//! their text is copied through unchanged.

mod entry;
mod exprs;
mod items;
mod stmts;
mod text;
mod trivia;
mod types;

pub use entry::{format_module, format_source};

#[cfg(test)]
#[path = "comments_tests.rs"]
mod comments_tests;
#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
