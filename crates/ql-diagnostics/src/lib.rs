//! Diagnostics: the single error/warning representation shared by the front end.
//!
//! Every pass that can fail produces [`Diagnostic`] values, and [`render_diagnostics`]
//! turns them into the text the CLI prints.

mod codes;
mod diagnostic;
mod render;

pub use codes::{INTERFACE_PRIVATE_TYPE_CODE, UNRESOLVED_TYPE_CODE, UNRESOLVED_VALUE_CODE};
pub use diagnostic::{Diagnostic, DiagnosticSeverity, Label};
pub use render::render_diagnostics;

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
