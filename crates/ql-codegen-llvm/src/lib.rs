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
mod legacy_hooks;
mod literals;
mod mono;
mod naming;
mod platform;
mod renderer;
mod shapes;
mod trait_dispatch;

pub use api::{CodegenInput, CodegenMode, emit_module};
pub use error::CodegenError;
pub use platform::{PlatformKernel, PlatformSpec};

#[cfg(test)]
mod tests;
