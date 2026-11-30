use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use ql_analysis::{
    PackageAnalysis, PackageAnalysisError, analyze_package, analyze_source as analyze_semantics,
};
use ql_diagnostics::{Diagnostic, Label};
use ql_span::Span;

use crate::cli_diagnostics::print_diagnostics;

/// Run the semantic pipeline for one source file, turning an internal compiler
/// panic into a diagnostic so a directory check keeps reporting its other files.
pub(crate) fn analyze_source(source: &str) -> Result<(), Vec<Diagnostic>> {
    match guarded_analysis(|| analyze_semantics(source)) {
        Ok(Ok(analysis)) => {
            if analysis.has_errors() {
                Err(analysis.diagnostics().to_vec())
            } else {
                Ok(())
            }
        }
        Ok(Err(diagnostics)) => Err(diagnostics),
        Err(diagnostic) => Err(vec![diagnostic]),
    }
}

/// Run one analysis step behind a panic boundary, so an internal compiler panic
/// becomes a diagnostic instead of aborting the whole process.
pub(crate) fn guarded_analysis<T>(run: impl FnOnce() -> T) -> Result<T, Diagnostic> {
    match catch_unwind(AssertUnwindSafe(run)) {
        Ok(value) => Ok(value),
        Err(payload) => Err(internal_compiler_error(&panic_message(payload.as_ref()))),
    }
}

/// Run a whole package analysis behind the same boundary, so one crashing module
/// is reported instead of taking the process down.
pub(crate) fn analyze_package_behind_panic_boundary(
    path: &Path,
) -> Result<PackageAnalysis, PackageAnalysisError> {
    match guarded_analysis(|| analyze_package(path)) {
        Ok(result) => result,
        Err(diagnostic) => Err(PackageAnalysisError::SourceDiagnostics {
            path: path.to_path_buf(),
            source: String::new(),
            diagnostics: vec![diagnostic],
        }),
    }
}

/// Build the diagnostic that reports a compiler panic at a source file.
pub(crate) fn internal_compiler_error(detail: &str) -> Diagnostic {
    Diagnostic::error(format!("internal compiler error: {detail}"))
        .with_label(
            Label::new(Span::new(0, 0)).with_message("internal compiler error triggered here"),
        )
        .with_note("this is a compiler bug: the file above crashed analysis instead of reporting a diagnostic")
}

/// Render a panic payload as a single line of diagnostic text.
pub(crate) fn panic_message(payload: &(dyn Any + Send)) -> String {
    let text = if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "panic without a string payload".to_owned()
    };
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        "panic without a message".to_owned()
    } else {
        collapsed
    }
}

#[cfg(test)]
#[path = "cli_analysis_tests.rs"]
mod tests;

pub(crate) fn print_package_analysis_error(error: &PackageAnalysisError) {
    match error {
        PackageAnalysisError::Project(error) => eprintln!("error: {error}"),
        PackageAnalysisError::Read { path, error } => {
            eprintln!("error: failed to read `{}`: {error}", path.display());
        }
        PackageAnalysisError::SourceDiagnostics {
            path,
            source,
            diagnostics,
        } => print_diagnostics(path, source, diagnostics),
        PackageAnalysisError::InterfaceNotFound { package_name, path } => {
            eprintln!(
                "error: referenced package `{package_name}` is missing interface artifact `{}`",
                path.display()
            );
        }
        PackageAnalysisError::InterfaceParse { path, message } => {
            eprintln!("error: invalid interface `{}`: {message}", path.display());
        }
    }
}
