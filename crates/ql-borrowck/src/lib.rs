//! Ownership, moves, and closure escape analysis over MIR.
//!
//! [`analyze_module`] returns a [`BorrowckResult`] with one [`BodyFacts`] per body plus
//! the diagnostics that follow from those facts.

mod analyze;
mod render;

pub use analyze::analyze_module;
pub use render::render_result;

mod closure;
mod moves;
mod result;

pub use closure::{ClosureEscape, ClosureEscapeKind, ClosureFacts};
pub use moves::{MoveCertainty, MoveInfo, MoveOrigin, MovePathSegment, MoveReason, PathMoveInfo};
pub use result::{BlockFacts, BodyFacts, BorrowckResult, LocalEvent, LocalEventKind, LocalState};
