//! The mid-level IR: control-flow graphs, cleanups, and the facts borrow checking needs.
//!
//! [`lower_module`] builds a [`MirModule`] out of HIR; [`render_module`] prints it for
//! debugging.

mod ids;
mod lower;
mod render;

pub use ids::{BasicBlockId, BodyId, CleanupId, ClosureId, LocalId, ScopeId, StatementId};
pub use lower::{
    NonCapturingClosureBody, lower_module, lower_module_with_typeck,
    lower_standalone_non_capturing_closure_body,
};
pub use render::render_module;

mod closure;
mod decl;
mod module;
mod operand;
mod scope;

pub use closure::{CaptureBinding, ClosureCapture, ClosureDecl};
pub use decl::{
    BasicBlock, LocalDecl, LocalKind, LocalOrigin, MatchArmTarget, Statement, StatementKind,
    Terminator, TerminatorKind,
};
pub use module::{BodyOwner, MirBody, MirModule, PartialDrop, StaticGlobal, StaticGlobalInit};
pub use operand::{AggregateField, CallArgument, Constant, Operand, Place, ProjectionElem, Rvalue};
pub use scope::{CleanupAction, CleanupKind, MirScope, ScopeKind};
