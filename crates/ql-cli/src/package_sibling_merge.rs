//! Inlining of a package's own sibling modules into one build unit.
//!
//! A package build unit is a single source file: `ql build`/`ql run` hand one
//! source string to the driver, which analyzes and code-generates exactly that
//! string. That is why a `use <own package>.<sibling item>` of a sibling
//! module lowered under `ql test` (which appends a package-under-test bridge of
//! `const <name>: fn(...) = <export>` aliases) but not under `ql build`/
//! `ql run`, where nothing in the build unit declares the imported item and
//! `ql-codegen-llvm` reports `imported value lowering`.
//!
//! This module closes that gap at its root: the package's own modules are
//! inlined into the build unit of each of its build targets, so a same-package
//! import resolves to an ordinary local declaration — the same shape a
//! single-file package already has. Only sources of the *same* package are ever
//! inlined; the cross-package path (`ql-cli/src/dependency_bridge_*`) is left
//! exactly as it is.
//!
//! Only the modules the unit actually mentions are inlined: each `use`
//! declaration of the target names a package path, and a sibling module whose own
//! package path has that path as a prefix is reached through it. Inlining is
//! repeated over the modules picked up that way, so a nested module a sibling
//! uses comes along. A module nothing imports stays out of the unit, which keeps
//! a broken module from failing a target that never mentions it.
//!
//! What a module contributes is its items, verbatim, plus its `use`
//! declarations, which are hoisted into the target's header because a `use` is
//! only legal before the first item. Its `package` declaration is dropped: a
//! module keeps the package declaration of the unit it is merged into.
//!
//! A module alias of the package itself (`use mypkg as alias`) leaves
//! `alias.symbol` member reads in the unit, and the backend lowers the alias
//! base as an imported value. Since inlining already put the symbol in the
//! unit, those reads are rewritten to the bare symbol name — the same rewrite
//! the cross-package bridge performs through a module-qualified value alias,
//! except that a same-package symbol needs no alias at all.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use ql_ast::{ItemKind, Module};
use ql_parser::parse_source;
use ql_project::{
    BuildTargetKind, collect_package_sources, discover_package_build_targets,
    load_project_manifest, package_source_root,
};

use crate::package_sibling_merge_rename::{
    SiblingRenamePlan, plan_sibling_renames, rewrite_sibling_item_text,
    rewrite_target_source_for_renames,
};

/// Why a package's own modules could not be inlined into a build unit.
#[derive(Debug)]
pub(crate) enum PackageSiblingMergeError {
    TargetDiscovery {
        manifest_path: PathBuf,
        message: String,
    },
    SourceRead {
        path: PathBuf,
        error: std::io::Error,
    },
}

impl PackageSiblingMergeError {
    pub(crate) fn path(&self) -> &Path {
        match self {
            Self::TargetDiscovery { manifest_path, .. } => manifest_path,
            Self::SourceRead { path, .. } => path,
        }
    }

    pub(crate) fn message(&self) -> String {
        match self {
            Self::TargetDiscovery {
                manifest_path,
                message,
            } => format!(
                "failed to discover build targets of `{}`: {message}",
                crate::cli_utils::normalize_path(manifest_path)
            ),
            Self::SourceRead { path, error } => format!(
                "failed to access `{}`: {error}",
                crate::cli_utils::normalize_path(path)
            ),
        }
    }
}

/// Returns `target_source` with the package's own modules inlined, or `None` when
/// there is nothing to inline for this target.
///
/// `target_path` is the build target being compiled. Only a target under the
/// package's `src/` is merged: a test executable under `tests/` is a separate
/// unit that already reaches its package through the package-under-test bridge,
/// and inlining the library into it would duplicate the symbols that bridge
/// links. Within `src/`, the package's binary targets are separate units of
/// their own, so each of them receives the library modules and no binary module
/// is ever inlined into another unit.
pub(crate) fn render_package_sibling_source_merge(
    manifest_path: &Path,
    target_path: &Path,
    target_source: &str,
) -> Result<Option<String>, PackageSiblingMergeError> {
    let Ok(manifest) = load_project_manifest(manifest_path) else {
        return Ok(None);
    };
    let Ok(source_root) = package_source_root(&manifest) else {
        return Ok(None);
    };
    let normalized_source_root = crate::cli_utils::normalize_path(&source_root);
    if !crate::cli_utils::normalize_path(target_path).starts_with(&normalized_source_root) {
        return Ok(None);
    }

    let sibling_paths = package_sibling_source_paths(&manifest, target_path)?;
    if sibling_paths.is_empty() {
        return Ok(None);
    }

    // A target that does not parse has its syntax error reported by the normal
    // build path, which knows the file and the span.
    let Ok(target_module) = parse_source(target_source) else {
        return Ok(None);
    };

    let package_name = ql_project::package_name(&manifest)
        .map(str::to_owned)
        .unwrap_or_default();
    let sibling_modules =
        read_reached_sibling_modules(&sibling_paths, &target_module, &package_name)?;
    if sibling_modules.is_empty() {
        return Ok(None);
    }
    let package_paths = package_import_paths(&package_name, &sibling_modules);
    let plan = plan_sibling_renames(&target_module, &sibling_modules, &package_name);
    let rewritten = rewrite_target_source_for_renames(
        target_source,
        &target_module,
        &sibling_modules,
        &plan,
        &package_paths,
    );
    Ok(match rewritten {
        Some(source) => match parse_source(&source) {
            Ok(module) => {
                merge_sibling_modules_with_plan(&source, &module, &sibling_modules, &plan)
            }
            Err(_) => merge_sibling_modules_with_plan(
                target_source,
                &target_module,
                &sibling_modules,
                &plan,
            ),
        },
        None => {
            merge_sibling_modules_with_plan(target_source, &target_module, &sibling_modules, &plan)
        }
    })
}

/// Reads the sibling modules this target reaches through its `use` declarations,
/// following the `use` declarations of the modules picked up along the way.
///
/// A module whose source does not parse is left out: the normal build path
/// reports it with a file and a span when a target reads it, and a module this
/// target never reads must not turn into a parse failure of the target.
fn read_reached_sibling_modules(
    sibling_paths: &[PathBuf],
    target_module: &Module,
    package_name: &str,
) -> Result<Vec<(String, Module)>, PackageSiblingMergeError> {
    let mut sources = Vec::new();
    for sibling_path in sibling_paths {
        let sibling_source = fs::read_to_string(sibling_path).map_err(|error| {
            PackageSiblingMergeError::SourceRead {
                path: sibling_path.clone(),
                error,
            }
        })?;
        let Ok(sibling_module) = parse_source(&sibling_source) else {
            continue;
        };
        sources.push((sibling_source, sibling_module));
    }

    let mut wanted = use_prefix_paths(target_module);
    let mut selected = vec![false; sources.len()];
    loop {
        let mut progressed = false;
        for (index, (_, module)) in sources.iter().enumerate() {
            if selected[index] {
                continue;
            }
            if !is_reached_module(module, package_name, &sources, &wanted) {
                continue;
            }
            selected[index] = true;
            progressed = true;
            for prefix in use_prefix_paths(module) {
                if !wanted.contains(&prefix) {
                    wanted.push(prefix);
                }
            }
        }
        if !progressed {
            break;
        }
    }

    let mut reached_modules = Vec::new();
    for (index, (source, module)) in sources.into_iter().enumerate() {
        if selected[index] {
            reached_modules.push((source, module));
        }
    }
    Ok(reached_modules)
}

/// Whether one `use` path of the unit reaches this module.
///
/// A `use` names a path whose segments start with the package path of the
/// module it reads, so the reached module is the one with the longest package
/// path that prefixes the `use` path — not every module below that path, and
/// never a module below a sibling that the `use` does not mention.
fn is_reached_module(
    module: &Module,
    package_name: &str,
    sources: &[(String, Module)],
    wanted: &[Vec<String>],
) -> bool {
    let module_path = module_import_path(module, package_name);
    if module_path.is_empty() {
        return false;
    }
    wanted.iter().any(|prefix| {
        if !prefix.starts_with(&module_path) {
            return false;
        }
        !sources.iter().any(|(_, other)| {
            let other_path = module_import_path(other, package_name);
            other_path.len() > module_path.len() && prefix.starts_with(&other_path)
        })
    })
}

/// The package path a module is imported by.
fn module_import_path(module: &Module, package_name: &str) -> Vec<String> {
    match &module.package {
        Some(package) if !package.path.segments.is_empty() => package.path.segments.clone(),
        _ => package_name.split('.').map(str::to_owned).collect(),
    }
}

/// The package paths a module's `use` declarations name.
fn use_prefix_paths(module: &Module) -> Vec<Vec<String>> {
    let mut paths = Vec::new();
    for use_decl in &module.uses {
        if use_decl.prefix.segments.is_empty() {
            continue;
        }
        if !paths.contains(&use_decl.prefix.segments) {
            paths.push(use_decl.prefix.segments.clone());
        }
    }
    paths
}

/// The import paths that name this package: its own name and the package
/// declaration of each of its own modules.
fn package_import_paths(
    package_name: &str,
    sibling_modules: &[(String, Module)],
) -> Vec<Vec<String>> {
    let mut paths = Vec::new();
    let segments = package_name
        .split('.')
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if !segments.is_empty() && !segments[0].is_empty() {
        paths.push(segments);
    }
    for (_, module) in sibling_modules {
        if let Some(package) = &module.package
            && !package.path.segments.is_empty()
            && !paths.contains(&package.path.segments)
        {
            paths.push(package.path.segments.clone());
        }
    }
    paths
}

/// Rewrites the `<alias>.<symbol>` member reads that reach one of the package's
/// own modules through a module alias of the package into the bare symbol name.
///
/// This is the pre-plan-rewrite behavior; the merge path now performs the same
/// rewrite under [`SiblingRenamePlan`], which can also substitute a renamed
/// sibling item. The function stays as the direct unit-test seam for the alias
/// rewriting rules.
///
/// Returns `None` when there is nothing to rewrite.
#[cfg(test)]
fn rewrite_module_alias_reads(
    target_source: &str,
    target_module: &Module,
    sibling_modules: &[(String, Module)],
    package_paths: &[Vec<String>],
) -> Option<String> {
    let mut aliases = Vec::new();
    for package_path in package_paths {
        for alias in crate::dependency_bridge_package_imports::module_import_aliases(
            target_module,
            package_path,
        ) {
            if !aliases.contains(&alias) {
                aliases.push(alias);
            }
        }
    }
    if aliases.is_empty() {
        return None;
    }

    let mut occupied_names =
        crate::dependency_bridge_imports::collect_top_level_definition_names(target_module);
    let mut spans = Vec::new();
    for (_, sibling_module) in sibling_modules {
        for item in &sibling_module.items {
            let Some(name) = item_definition_name(&item.kind) else {
                continue;
            };
            if !occupied_names.insert(name.to_owned()) {
                // Either a sibling module repeats the name or the target
                // declares it; a rewrite would change what the read binds to.
                continue;
            }
            spans.extend(
                crate::dependency_bridge_package_imports::collect_qualified_symbol_references(
                    target_module,
                    &aliases,
                    name,
                ),
            );
        }
    }
    if spans.is_empty() {
        return None;
    }

    let mut rewritten = target_source.to_owned();
    spans.sort_by_key(|span| std::cmp::Reverse(span.start));
    for span in spans {
        if span.end > rewritten.len()
            || span.start >= span.end
            || !rewritten.is_char_boundary(span.start)
            || !rewritten.is_char_boundary(span.end)
        {
            continue;
        }
        let text = &rewritten[span.start..span.end];
        let Some(symbol) = text.rsplit('.').next() else {
            continue;
        };
        let symbol = symbol.trim().to_owned();
        if symbol.is_empty() {
            continue;
        }
        rewritten.replace_range(span.start..span.end, &symbol);
    }
    Some(rewritten)
}

fn package_sibling_source_paths(
    manifest: &ql_project::ProjectManifest,
    target_path: &Path,
) -> Result<Vec<PathBuf>, PackageSiblingMergeError> {
    let binary_targets = discover_package_build_targets(manifest)
        .map_err(|error| PackageSiblingMergeError::TargetDiscovery {
            manifest_path: manifest.manifest_path.clone(),
            message: error.to_string(),
        })?
        .into_iter()
        .filter(|target| target.kind == BuildTargetKind::Binary)
        .map(|target| crate::cli_utils::normalize_path(&target.path))
        .collect::<BTreeSet<_>>();
    let normalized_target = crate::cli_utils::normalize_path(target_path);

    let Ok(sources) = collect_package_sources(manifest) else {
        return Ok(Vec::new());
    };
    Ok(sources
        .into_iter()
        .filter(|source| {
            let normalized = crate::cli_utils::normalize_path(source);
            normalized != normalized_target && !binary_targets.contains(&normalized)
        })
        .collect())
}

/// Inlines the sibling modules into one unit without collision renaming.
///
/// This is the direct unit-test seam: the build path goes through
/// [`merge_sibling_modules_with_plan`], which always receives the plan that
/// renames colliding sibling items.
#[cfg(test)]
fn merge_sibling_modules(
    target_source: &str,
    target_module: &Module,
    sibling_modules: &[(String, Module)],
) -> Option<String> {
    let plan = plan_sibling_renames(target_module, sibling_modules, "");
    let package_paths = plan.module_paths.clone();
    match rewrite_target_source_for_renames(
        target_source,
        target_module,
        sibling_modules,
        &plan,
        &package_paths,
    ) {
        Some(source) => match parse_source(&source) {
            Ok(module) => merge_sibling_modules_with_plan(&source, &module, sibling_modules, &plan),
            Err(_) => merge_sibling_modules_with_plan(
                target_source,
                target_module,
                sibling_modules,
                &plan,
            ),
        },
        None => {
            merge_sibling_modules_with_plan(target_source, target_module, sibling_modules, &plan)
        }
    }
}

fn merge_sibling_modules_with_plan(
    target_source: &str,
    target_module: &Module,
    sibling_modules: &[(String, Module)],
    plan: &SiblingRenamePlan,
) -> Option<String> {
    let mut known_uses = target_module
        .uses
        .iter()
        .map(|use_decl| plan.render_use_decl(use_decl))
        .collect::<BTreeSet<_>>();
    let mut hoisted_uses = Vec::new();
    let mut inlined_items = Vec::new();

    for (index, (sibling_source, sibling_module)) in sibling_modules.iter().enumerate() {
        for use_decl in &sibling_module.uses {
            let rendered = plan.render_use_decl(use_decl);
            if known_uses.insert(rendered.clone()) {
                hoisted_uses.push(rendered);
            }
        }
        let mut visible = plan.renames(index).clone();
        visible.extend(plan.visible_bindings(sibling_module));
        for item in &sibling_module.items {
            let Some(text) =
                rewrite_sibling_item_text(sibling_source, item, &visible, plan.module_path(index))
            else {
                continue;
            };
            inlined_items.push(text);
        }
    }

    if hoisted_uses.is_empty() && inlined_items.is_empty() {
        return None;
    }

    let insertion_point = target_module
        .items
        .first()
        .map(|item| item.span.start)
        .unwrap_or(target_source.len());
    if insertion_point > target_source.len() || !target_source.is_char_boundary(insertion_point) {
        return None;
    }

    let mut merged = String::with_capacity(target_source.len() + 512);
    merged.push_str(&target_source[..insertion_point]);
    for use_decl in &hoisted_uses {
        merged.push_str(use_decl);
        merged.push('\n');
    }
    merged.push_str(&target_source[insertion_point..]);

    if !inlined_items.is_empty() {
        let mut trimmed = merged.trim_end_matches(['\r', '\n']).to_owned();
        trimmed.push_str("\n\n");
        trimmed.push_str(&inlined_items.join("\n\n"));
        if !trimmed.ends_with('\n') {
            trimmed.push('\n');
        }
        merged = trimmed;
    }

    Some(merged)
}

pub(crate) fn item_source_text(source: &str, span: ql_span::Span) -> Option<String> {
    if span.end > source.len() || span.start > span.end {
        return None;
    }
    if !source.is_char_boundary(span.start) || !source.is_char_boundary(span.end) {
        return None;
    }
    let text = source[span.start..span.end].trim();
    if text.is_empty() {
        return None;
    }
    Some(text.to_owned())
}

pub(crate) fn item_definition_name(kind: &ItemKind) -> Option<&str> {
    match kind {
        ItemKind::Function(function) => Some(function.name.as_str()),
        ItemKind::Const(global) | ItemKind::Static(global) => Some(global.name.as_str()),
        ItemKind::Struct(struct_decl) => Some(struct_decl.name.as_str()),
        ItemKind::Enum(enum_decl) => Some(enum_decl.name.as_str()),
        ItemKind::Trait(trait_decl) => Some(trait_decl.name.as_str()),
        ItemKind::TypeAlias(alias) => Some(alias.name.as_str()),
        ItemKind::Impl(_) | ItemKind::Extend(_) | ItemKind::ExternBlock(_) => None,
    }
}

#[cfg(test)]
#[path = "package_sibling_merge_tests.rs"]
mod tests;
