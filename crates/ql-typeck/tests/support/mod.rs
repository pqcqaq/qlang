#![allow(dead_code)]

use std::path::Path;

use ql_diagnostics::{Diagnostic, render_diagnostics};
use ql_parser::parse_source;

pub fn diagnostics(source: &str) -> Vec<Diagnostic> {
    analyze(source).1.into_diagnostics()
}

/// Lower `source` and type check it, keeping the HIR and the queryable typing result so a
/// test can ask for the type of an expression the diagnostics alone do not show.
pub fn analyze(source: &str) -> (ql_hir::Module, ql_typeck::TypeckResult) {
    let ast = parse_source(source).expect("source should parse");
    let hir = ql_hir::lower_module(&ast);
    let resolution = ql_resolve::resolve_module(&hir);
    let result = ql_typeck::analyze_module(&hir, &resolution);
    (hir, result)
}

/// Lower `source` and type check it with a table of methods discovered through imported
/// types, mirroring the package check path that resolves methods from dependency
/// `.qi` interfaces.
pub fn analyze_with_imported_methods(
    source: &str,
    table: &ql_typeck::ImportedMethodTable,
) -> (ql_hir::Module, ql_typeck::TypeckResult) {
    let ast = parse_source(source).expect("source should parse");
    let hir = ql_hir::lower_module(&ast);
    let resolution = ql_resolve::resolve_module(&hir);
    let result = ql_typeck::analyze_module_with_imported_methods(&hir, &resolution, table);
    (hir, result)
}

/// Diagnostic messages for `source` checked with `table`.
pub fn imported_method_diagnostic_messages(
    source: &str,
    table: &ql_typeck::ImportedMethodTable,
) -> Vec<String> {
    analyze_with_imported_methods(source, table)
        .1
        .into_diagnostics()
        .into_iter()
        .map(|diagnostic| diagnostic.message)
        .collect()
}

pub fn diagnostic_messages(source: &str) -> Vec<String> {
    diagnostics(source)
        .into_iter()
        .map(|diagnostic| diagnostic.message)
        .collect()
}

pub fn rendered_diagnostics(source: &str) -> String {
    let diagnostics = diagnostics(source);
    render_diagnostics(Path::new("sample.ql"), source, &diagnostics)
}
