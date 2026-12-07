use std::collections::{BTreeMap, BTreeSet};

use ql_ast::{ItemKind, Module};

#[derive(Clone, Debug, Default)]
pub(crate) struct ImportedDependencyExterns {
    whole_paths: BTreeSet<Vec<String>>,
    symbols_by_module_path: BTreeMap<Vec<String>, BTreeSet<String>>,
    /// `use <module>.<Type>.{symbol}` bindings, keyed by module path and symbol,
    /// valued by the scope segments seen. The bridge only uses such a binding when
    /// `<Type>` does not itself provide the symbol as an associated function.
    type_scoped_symbols_by_module_path: BTreeMap<Vec<String>, BTreeMap<String, BTreeSet<String>>>,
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

/// Whether a group import prefix names `module_path` directly or scopes it with
/// one extra trailing segment.
///
/// `use std.option.Option.{is_some, unwrap}` is how a QL consumer spells "the
/// `is_some`/`unwrap` that belongs to `std.option`'s `Option` scope". When those
/// names are module-level functions rather than associated functions of a type,
/// the type segment is only a scope hint: the symbol still resolves against the
/// enclosing module, so the bridge must bind it there.
pub(crate) fn group_import_module_path(use_decl_prefix: &[String], module_path: &[String]) -> bool {
    use_decl_prefix == module_path
        || (use_decl_prefix.len() == module_path.len() + 1
            && use_decl_prefix.starts_with(module_path))
}

pub(crate) fn collect_imported_dependency_externs(
    root_module: &Module,
    module_paths: &BTreeSet<Vec<String>>,
) -> ImportedDependencyExterns {
    let mut imported = ImportedDependencyExterns::default();

    for use_decl in &root_module.uses {
        if let Some(group) = &use_decl.group {
            if module_paths.contains(&use_decl.prefix.segments) {
                let symbols = imported
                    .symbols_by_module_path
                    .entry(use_decl.prefix.segments.clone())
                    .or_default();
                for item in group {
                    symbols.insert(item.name.clone());
                }
                continue;
            }
            // `use <module>.<Type>.{symbol}`: the trailing type segment only
            // scopes the name. If `<Type>` does not provide the symbol as an
            // associated function, the symbol is still the module's own and the
            // module bridge has to bind it (see `group_import_module_path`).
            if use_decl.prefix.segments.len() < 2 {
                continue;
            }
            let (scope, module_path) = use_decl.prefix.segments.split_last().unwrap();
            let Some(module_path) = module_paths
                .iter()
                .find(|candidate| candidate.as_slice() == module_path)
            else {
                continue;
            };
            let scopes = imported
                .type_scoped_symbols_by_module_path
                .entry(module_path.clone())
                .or_default();
            for item in group {
                scopes
                    .entry(item.name.clone())
                    .or_default()
                    .insert(scope.clone());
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

/// The scope segments a `use <module>.<Type>.{symbol}` binding named for
/// `symbol`, or `None` when the consumer bound `symbol` to the module directly.
pub(crate) fn dependency_extern_type_scope_segments<'a>(
    imported_externs: &'a ImportedDependencyExterns,
    module_path: &[String],
    symbol_name: &str,
) -> Option<&'a BTreeSet<String>> {
    imported_externs
        .type_scoped_symbols_by_module_path
        .get(module_path)?
        .get(symbol_name)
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
    dependency_import_local_names_with_type_scope(
        root_module,
        module_path,
        symbol_name,
        required_by_value,
        |_| false,
    )
}

/// The local names a module-level function may bind when type members are
/// bridged too.
///
/// Like [`dependency_import_local_names`], but a type-scoped group import
/// (`use <module>.<Type>.{symbol}`) names `<Type>`'s member, not the
/// module-level function of the same spelling. When `type_scope_claims_symbol`
/// reports that `<Type>` provides `symbol`, that import contributes no local
/// name here: the member's own forwarder already binds the name in the consumer
/// root module (a bare `fn` for a builtin `extend`, an `impl` method for a
/// declared type), so aliasing the module-level function under the same name
/// would render the name twice.
pub(crate) fn dependency_import_local_names_for_module_function(
    root_module: &Module,
    module_path: &[String],
    symbol_name: &str,
    required_by_value: bool,
    type_scope_claims_symbol: impl FnMut(&str) -> bool,
) -> BTreeSet<String> {
    dependency_import_local_names_with_type_scope(
        root_module,
        module_path,
        symbol_name,
        required_by_value,
        type_scope_claims_symbol,
    )
}

fn dependency_import_local_names_with_type_scope(
    root_module: &Module,
    module_path: &[String],
    symbol_name: &str,
    required_by_value: bool,
    mut type_scope_claims_symbol: impl FnMut(&str) -> bool,
) -> BTreeSet<String> {
    let mut local_names = BTreeSet::new();
    // An unaliased type-scoped import binds the member forwarder's local name;
    // the required-by-value fallback below must not claim that spelling again.
    let mut claimed_by_type_member = false;

    for use_decl in &root_module.uses {
        if let Some(group) = &use_decl.group {
            let prefix = &use_decl.prefix.segments;
            // `<module>.<Type>.{symbol}` where `<Type>` provides the symbol:
            // the type member -- not the module function -- owns the name.
            if prefix.len() == module_path.len() + 1
                && prefix.starts_with(module_path)
                && prefix
                    .last()
                    .is_some_and(|scope| type_scope_claims_symbol(scope))
            {
                if group
                    .into_iter()
                    .any(|item| item.name == symbol_name && item.alias.is_none())
                {
                    claimed_by_type_member = true;
                }
                continue;
            }
            if !group_import_module_path(prefix, module_path) {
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

    if local_names.is_empty() && required_by_value && !claimed_by_type_member {
        // No import binds the symbol by name, but a forwarded dependency call
        // reaches it, so it keeps its own name.
        local_names.insert(symbol_name.to_owned());
    }
    local_names
}

#[cfg(test)]
#[path = "dependency_bridge_imports_tests.rs"]
mod tests;
