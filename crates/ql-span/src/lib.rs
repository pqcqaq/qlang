//! Byte spans and line/column lookup shared by every other crate.
//!
//! Everything here is a plain value: a `Span` is a byte range into a source string,
//! and `LineIndex` maps byte offsets to 1-based line/column positions.

mod lookup;
mod types;

pub use lookup::{locate, slice_for_line};
pub use types::{LineColumn, LineIndex, SourceLocation, Span};
