//! The language server behind `qlsp`.
//!
//! The server owns no language rules of its own: every answer comes from
//! `ql-analysis`, which the CLI uses too, so the two cannot disagree.

mod backend;
pub mod bridge;
mod editor_features;
mod store;

pub use backend::Backend;
