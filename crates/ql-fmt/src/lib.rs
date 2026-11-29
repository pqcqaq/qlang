//! Source formatting: [`format_source`] reprints a program in canonical style.
//!
//! The formatter walks the AST and writes one canonical layout per construct, so that
//! formatting an already formatted file is a no-op.

mod entry;
mod exprs;
mod items;
mod stmts;
mod text;
mod types;

pub use entry::{format_module, format_source};

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
