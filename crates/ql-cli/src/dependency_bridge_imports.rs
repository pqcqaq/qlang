use std::collections::{BTreeMap, BTreeSet};

use ql_ast::{ItemKind, Module};

#[derive(Clone, Debug, Default)]
pub(crate) struct ImportedDependencyExterns {
    whole_paths: BTreeSet<Vec<String>>,
    symbols_by_module_path: BTreeMap<Vec<String>, BTreeSet<String>>,
}

pub(crate) fn collect_top_level_definition_names(module: &Module) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for item in &module.items {
        match &item.kind {
            ItemKind::Function(function) => {
                names.insert(function.name.clone());
            }
            ItemKind::Const(global) | ItemKind::Static(global) => {
                names.insert(global.name.clone());
            }
            ItemKind::Struct(struct_decl) => {
                names.insert(struct_decl.name.clone());
            }
            ItemKind::Enum(enum_decl) => {
                names.insert(enum_decl.name.clone());
            }
            ItemKind::Trait(trait_decl) => {
                names.insert(trait_decl.name.clone());
            }
            ItemKind::TypeAlias(alias) => {
                names.insert(alias.name.clone());
            }
            ItemKind::ExternBlock(extern_block) => {
                for function in &extern_block.functions {
                    names.insert(function.name.clone());
                }
            }
            ItemKind::Impl(_) | ItemKind::Extend(_) => {}
        }
    }
    names
}

pub(crate) fn collect_imported_dependency_externs(
    root_module: &Module,
    module_paths: &BTreeSet<Vec<String>>,
) -> ImportedDependencyExterns {
    let mut imported = ImportedDependencyExterns::default();

    for use_decl in &root_module.uses {
        if let Some(group) = &use_decl.group {
            if !module_paths.contains(&use_decl.prefix.segments) {
                continue;
            }
            let symbols = imported
                .symbols_by_module_path
                .entry(use_decl.prefix.segments.clone())
                .or_default();
            for item in group {
                symbols.insert(item.name.clone());
            }
            continue;
        }

        if module_paths.contains(&use_decl.prefix.segments)
            || module_paths
                .iter()
                .any(|module_path| module_path.starts_with(&use_decl.prefix.segments))
        {
            imported
                .whole_paths
                .insert(use_decl.prefix.segments.clone());
            continue;
        }

        if use_decl.prefix.segments.len() < 2 {
            continue;
        }

        let module_path = use_decl.prefix.segments[..use_decl.prefix.segments.len() - 1].to_vec();
        if !module_paths.contains(&module_path) {
            continue;
        }

        if let Some(symbol_name) = use_decl.prefix.segments.last() {
            imported
                .symbols_by_module_path
                .entry(module_path)
                .or_default()
                .insert(symbol_name.clone());
        }
    }

    imported
}

pub(crate) fn dependency_extern_is_imported(
    imported_externs: &ImportedDependencyExterns,
    module_path: &[String],
    symbol_name: &str,
) -> bool {
    imported_externs
        .whole_paths
        .iter()
        .any(|whole_path| module_path.starts_with(whole_path))
        || imported_externs
            .symbols_by_module_path
            .get(module_path)
            .is_some_and(|symbols| symbols.contains(symbol_name))
}

pub(crate) fn extend_dependency_bridge_name_requirements(
    destination: &mut BTreeMap<Vec<String>, BTreeSet<String>>,
    source: &BTreeMap<Vec<String>, BTreeSet<String>>,
) {
    for (module_path, symbols) in source {
        destination
            .entry(module_path.clone())
            .or_default()
            .extend(symbols.iter().cloned());
    }
}

/// The local names the root module binds one dependency symbol to.
///
/// A consumer names an imported symbol three ways: a group import
/// (`use dep.{describe}`), a single-symbol import
/// (`use dep.describe` / `use dep.describe as describe_a`), and a bare
/// whole-module import (`use dep`) that leaves the symbol reachable by its own
/// name. Each one may rename the binding, and a rename is what lets two
/// dependencies that both export `describe` be imported side by side -- the
/// bridge declares one local `const` per name listed here.
pub(crate) fn dependency_import_local_names(
    root_module: &Module,
    module_path: &[String],
    symbol_name: &str,
    required_by_value: bool,
) -> BTreeSet<String> {
    let mut local_names = BTreeSet::new();

    for use_decl in &root_module.uses {
        if let Some(group) = &use_decl.group {
            if use_decl.prefix.segments != module_path {
                continue;
            }
            for item in group {
                if item.name == symbol_name {
                    local_names.insert(item.alias.clone().unwrap_or_else(|| item.name.clone()));
                }
            }
            continue;
        }

        if module_path.starts_with(&use_decl.prefix.segments) {
            if use_decl.alias.is_none() {
                local_names.insert(symbol_name.to_owned());
            }
            continue;
        }

        let mut symbol_path = module_path.to_vec();
        symbol_path.push(symbol_name.to_owned());
        if use_decl.prefix.segments == symbol_path {
            local_names.insert(
                use_decl
                    .alias
                    .clone()
                    .unwrap_or_else(|| symbol_name.to_owned()),
            );
        }
    }

    if local_names.is_empty() && required_by_value {
        // No import binds the symbol by name, but a forwarded dependency call
        // reaches it, so it keeps its own name.
        local_names.insert(symbol_name.to_owned());
    }
    local_names
}

#[cfg(test)]
#[path = "dependency_bridge_imports_tests.rs"]
mod tests;
