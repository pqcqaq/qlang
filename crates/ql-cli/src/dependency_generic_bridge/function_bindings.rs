use std::collections::{BTreeMap, BTreeSet};

use ql_ast::{Expr, ExprKind, FunctionDecl, ItemKind, Module};

use crate::dependency_bridge_imports::group_import_module_path;

pub(super) type FunctionTypeBindings = BTreeMap<String, FunctionDecl>;

pub(super) fn collect_imported_function_type_bindings(
    root_module: &Module,
    module_import_path: &[String],
    dependency_module: &Module,
) -> FunctionTypeBindings {
    let mut bindings = FunctionTypeBindings::new();
    for item in &dependency_module.items {
        let ItemKind::Function(function) = &item.kind else {
            continue;
        };
        for local_name in
            dependency_imported_local_names(root_module, module_import_path, function.name.as_str())
        {
            bindings.insert(local_name, function.clone());
        }
    }
    bindings
}

pub(super) fn collect_local_function_type_bindings(root_module: &Module) -> FunctionTypeBindings {
    let mut bindings = FunctionTypeBindings::new();
    for item in &root_module.items {
        let ItemKind::Function(function) = &item.kind else {
            continue;
        };
        bindings.insert(function.name.clone(), function.clone());
    }
    bindings
}

/// Key that names one imported symbol reached through a whole-module import alias,
/// i.e. `alias.symbol` for `use dep as alias`.
///
/// A module-qualified call such as `arr.len(values)` is not a bare name, so the
/// generic bridge has to key its function bindings and call sites by this spelling.
pub(super) fn dependency_qualified_local_name(module_alias: &str, symbol_name: &str) -> String {
    format!("{module_alias}.{symbol_name}")
}

/// The binding key a call site refers to, or `None` when the callee is not a
/// name-shaped callee (method calls, fields, and so on).
pub(super) fn dependency_call_callee_name(callee: &Expr) -> Option<String> {
    match &callee.kind {
        ExprKind::Name(name) => Some(name.clone()),
        ExprKind::Member { object, field, .. } => {
            let ExprKind::Name(module_alias) = &object.kind else {
                return None;
            };
            Some(dependency_qualified_local_name(module_alias, field))
        }
        _ => None,
    }
}

/// The names a bare (not module-qualified) spelling of one imported symbol binds
/// to, i.e. the group and direct-import branches of
/// `dependency_imported_local_names` only.
///
/// A `use dep.symbol` import makes the bare symbol name mean that package's
/// symbol in the consumer's root module, so two dependencies both imported that
/// way really do collide on it. A whole-module `use dep as alias` import never
/// binds the bare name through an alias declaration, so it does not.
pub(crate) fn dependency_imported_bare_local_names(
    root_module: &Module,
    module_import_path: &[String],
    symbol_name: &str,
) -> BTreeSet<String> {
    let mut local_names = BTreeSet::new();
    let mut full_symbol_path = module_import_path.to_vec();
    full_symbol_path.push(symbol_name.to_owned());

    for use_decl in &root_module.uses {
        if let Some(group) = &use_decl.group {
            if !group_import_module_path(&use_decl.prefix.segments, module_import_path) {
                continue;
            }
            for item in group {
                if item.name == symbol_name {
                    local_names.insert(item.alias.clone().unwrap_or_else(|| item.name.clone()));
                }
            }
            continue;
        }

        if use_decl.prefix.segments == full_symbol_path {
            local_names.insert(
                use_decl
                    .alias
                    .clone()
                    .unwrap_or_else(|| symbol_name.to_owned()),
            );
        }
    }

    local_names
}

pub(super) fn dependency_imported_local_names(
    root_module: &Module,
    module_import_path: &[String],
    symbol_name: &str,
) -> BTreeSet<String> {
    let mut local_names = BTreeSet::new();
    let mut full_symbol_path = module_import_path.to_vec();
    full_symbol_path.push(symbol_name.to_owned());

    for use_decl in &root_module.uses {
        if let Some(group) = &use_decl.group {
            if !group_import_module_path(&use_decl.prefix.segments, module_import_path) {
                continue;
            }
            for item in group {
                if item.name == symbol_name {
                    local_names.insert(item.alias.clone().unwrap_or_else(|| item.name.clone()));
                }
            }
            continue;
        }

        if use_decl.prefix.segments == full_symbol_path {
            local_names.insert(
                use_decl
                    .alias
                    .clone()
                    .unwrap_or_else(|| symbol_name.to_owned()),
            );
        } else if use_decl.prefix.segments == module_import_path {
            local_names.insert(symbol_name.to_owned());
            if let Some(module_alias) = &use_decl.alias {
                local_names.insert(dependency_qualified_local_name(module_alias, symbol_name));
            }
        }
    }

    local_names
}

#[cfg(test)]
#[path = "function_bindings_tests.rs"]
mod function_bindings_tests;
