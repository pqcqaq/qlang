//! The LLVM IR backend: lowering checked MIR to textual LLVM IR.
//!
//! [`emit_module`] is the only entry point. Constructs the backend cannot lower are rejected
//! with an explicit diagnostic instead of being miscompiled.

mod abi;
mod analysis;
mod api;
mod emitter;
mod error;
mod layout;
mod literals;
mod mono;
mod naming;
mod renderer;
mod shapes;

pub use api::{CodegenInput, CodegenMode, emit_module};
pub use error::CodegenError;

#[cfg(test)]
pub(crate) use abi::build_async_task_result_layout;
#[cfg(test)]
pub(crate) use layout::AsyncTaskResultLayout;

#[cfg(test)]
mod tests;
