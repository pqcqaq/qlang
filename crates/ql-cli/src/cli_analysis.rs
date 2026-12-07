use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use ql_analysis::{PackageAnalysis, PackageAnalysisError, analyze_source as analyze_semantics};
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
///
///
/// 为什么在这里兜 panic：单个模块的 lowering/类型检查出错不应该让整个
/// `ql check`/`ql build` 进程带着栈回溯退出；调用方需要的是带位置的 ICE
/// 诊断。panic 只作为最后一道防线，正常错误路径一律走 `Result`。
pub(crate) fn guarded_analysis<T>(run: impl FnOnce() -> T) -> Result<T, Diagnostic> {
    match catch_unwind(AssertUnwindSafe(run)) {
        Ok(value) => Ok(value),
        Err(payload) => Err(internal_compiler_error(&panic_message(payload.as_ref()))),
    }
}

/// Run a whole package analysis behind the same boundary, so one crashing module
/// is reported instead of taking the process down.
///
/// A module's plain analysis sees no dependency declaration at all, so a check
/// that needs a dependency type's shape (a `?` operand, an enum's variants)
/// can only succeed on a copy of the source that carries those declarations.
/// The package analysis therefore retries a failing module on the same
/// bridge-injected source `ql build` analyzes, and accepts the module when that
/// copy is clean.
pub(crate) fn analyze_package_behind_panic_boundary(
    path: &Path,
) -> Result<PackageAnalysis, PackageAnalysisError> {
    match guarded_analysis(|| {
        ql_analysis::analyze_package_with_source_overrides(path, |manifest, source| {
            dependency_aware_source(manifest.manifest_path.as_path(), source)
        })
    }) {
        Ok(result) => result,
        Err(diagnostic) => Err(PackageAnalysisError::SourceDiagnostics {
            path: path.to_path_buf(),
            source: String::new(),
            diagnostics: vec![diagnostic],
        }),
    }
}

/// Render `source` with the dependency declarations its checks need, the same
/// way `ql build` prepends them. `None` when the module needs none.
pub(crate) fn dependency_aware_source(manifest_path: &Path, source: &str) -> Option<String> {
    let rendered = crate::dependency_bridge_direct::render_direct_dependency_bridge_items_quiet(
        manifest_path,
        source,
    );

    let mut bridge_items = rendered.ok()?;
    bridge_items.append_items(
        crate::build_source_rewrites::render_local_generic_function_specializations(source),
    );

    bridge_items.into_source_override(source)
}

/// Whether `source`'s plain analysis errors only because its dependency
/// declarations are missing, i.e. the bridge-injected copy analyzes cleanly.
pub(crate) fn dependency_aware_source_clears_errors(manifest_path: &Path, source: &str) -> bool {
    let Some(overridden) = dependency_aware_source(manifest_path, source) else {
        return false;
    };
    if overridden == source {
        return false;
    }
    match guarded_analysis(|| ql_analysis::analyze_source(&overridden)) {
        Ok(Ok(analysis)) => !analysis.has_errors(),
        _ => false,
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
        PackageAnalysisError::MultiSourceDiagnostics { units } => {
            for unit in units {
                print_diagnostics(unit.path(), unit.source(), unit.diagnostics());
            }
        }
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
