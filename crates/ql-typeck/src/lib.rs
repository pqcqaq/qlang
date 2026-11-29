//! Type checking and the type representation used by every later pass.
//!
//! [`analyze_module`] returns a [`TypeckResult`] holding diagnostics plus the type of
//! every expression, pattern, and local. [`Ty`] is the type itself.

mod checker;
mod duplicates;
mod types;
mod typing;

pub use checker::{
    FieldTarget, MemberTarget, MethodTarget, TypeckResult, analyze_module, check_module,
};
pub use types::{Ty, TyArrayLen, lower_type};
