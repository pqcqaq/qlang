//! Verification that a `use` declaration names something a dependency exports.
//!
//! Resolution seeds an import binding for every `use` it sees, without a
//! dependency interface in hand, so an import that names a symbol the package
//! does not export binds a name nothing defines. Checking the bound name later
//! reports at the *use site* of the missing symbol, not at the import that
//! invented it, and a program that never mentions the name checks cleanly.
//! This module verifies the import itself, against the interface artifact the
//! package's manifest loaded, so the diagnostic lands on the import.

use ql_ast::ItemKind as AstItemKind;
use ql_ast::{Module, Path, UseItem};
use ql_diagnostics::{Diagnostic, Label, UNRESOLVED_IMPORT_CODE};
use ql_span::Span;

use crate::symbol_index::is_public;
use crate::types::DependencyInterface;

/// Every diagnostic for a `use` declaration that names a symbol the dependency
/// package's interface does not export.
///
/// A `use` whose path names no loaded dependency is left alone: it may name a
/// module of the current package (`use add as plus`), a package the manifest
/// does not declare, or a path that only `ql build` bridges in, and none of
/// those are checked here.
pub(crate) fn dependency_import_diagnostics(
    module: &Module,
    dependencies: &[DependencyInterface],
) -> Vec<Diagnostic> {
    if dependencies.is_empty() {
        return Vec::new();
    }

    let mut diagnostics = Vec::new();
    for use_decl in &module.uses {
        if let Some(group) = &use_decl.group {
            for item in group {
                let path = group_item_path(&use_decl.prefix, item);
                if let Some(diagnostic) =
                    dangling_import_diagnostic(&path, item.name_span, dependencies)
                {
                    diagnostics.push(diagnostic);
                }
            }
            continue;
        }

        let span = use_decl.prefix.last_segment_span().unwrap_or_default();
        if let Some(diagnostic) = dangling_import_diagnostic(&use_decl.prefix, span, dependencies) {
            diagnostics.push(diagnostic);
        }
    }
    diagnostics
}

/// The path one item of a group import names: the group's prefix plus the item.
fn group_item_path(prefix: &Path, item: &UseItem) -> Path {
    let mut segments = prefix.segments.clone();
    segments.push(item.name.clone());
    let mut segment_spans = prefix.segment_spans.clone();
    segment_spans.push(item.name_span);
    Path::with_spans(segments, segment_spans)
}

/// The diagnostic for one import path, or `None` when the import is fine (or is
/// not an import of a loaded dependency at all).
fn dangling_import_diagnostic(
    path: &Path,
    span: Span,
    dependencies: &[DependencyInterface],
) -> Option<Diagnostic> {
    let candidates = import_candidates(path, dependencies);
    let longest = candidates.iter().map(|(_, length)| *length).max()?;
    let mut matched = candidates
        .into_iter()
        .filter(|(_, length)| *length == longest)
        .map(|(dependency, _)| dependency);

    let dependency = matched.next()?;
    if matched.next().is_some() {
        // Two packages export the same import path: which one the import means is
        // the bridge's decision, and it reports a conflict of its own.
        return None;
    }

    if path.segments.len() == longest {
        // The import names a module (or the whole package), not an item.
        return None;
    }

    let imported_name = path.segments.last()?;
    if dependency_exports_name(dependency, imported_name) {
        return None;
    }

    Some(
        Diagnostic::error(format!(
            "package `{}` does not export `{imported_name}`",
            dependency.artifact().package_name
        ))
        .with_code(UNRESOLVED_IMPORT_CODE)
        .with_label(
            Label::new(span).with_message("this import names no public item of the package"),
        )
        .with_note(format!(
            "`{}` declares no public item `{imported_name}`",
            dependency.interface_path().display()
        ))
        .with_note(
            "check the spelling, or declare the item `pub` in the dependency package".to_owned(),
        ),
    )
}

/// The loaded dependencies whose import path is a prefix of `path`, with the
/// length of that prefix.
fn import_candidates<'a>(
    path: &Path,
    dependencies: &'a [DependencyInterface],
) -> Vec<(&'a DependencyInterface, usize)> {
    let mut candidates = Vec::new();
    for dependency in dependencies {
        let longest = dependency
            .import_path_variants()
            .iter()
            .filter(|variant| {
                !variant.is_empty()
                    && variant.len() <= path.segments.len()
                    && variant
                        .iter()
                        .zip(path.segments.iter())
                        .all(|(variant, segment)| variant == segment)
            })
            .map(|variant| variant.len())
            .max();
        if let Some(longest) = longest {
            candidates.push((dependency, longest));
        }
    }
    candidates
}

/// Whether the package's interface exports `name`, either as an item of its own or
/// as a variant of one of its public enums.
fn dependency_exports_name(dependency: &DependencyInterface, name: &str) -> bool {
    if dependency
        .symbols()
        .iter()
        .any(|symbol| symbol.name == name)
    {
        return true;
    }

    dependency.artifact().modules.iter().any(|module| {
        module.syntax.items.iter().any(|item| {
            let AstItemKind::Enum(enum_decl) = &item.kind else {
                return false;
            };
            is_public(&enum_decl.visibility)
                && enum_decl
                    .variants
                    .iter()
                    .any(|variant| variant.name == name)
        })
    })
}
