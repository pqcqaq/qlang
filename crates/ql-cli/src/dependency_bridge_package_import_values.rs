use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ql_ast::{FunctionDecl, Module};

use crate::dependency_bridge_names::{
    DependencyExternOwner, dependency_public_function_value_alias_name,
    record_dependency_extern_declaration, render_imported_dependency_public_function_value_alias,
};
use crate::dependency_bridge_package_imports::{
    collect_qualified_symbol_references, module_import_aliases,
};
use crate::dependency_bridge_public_function_errors::DependencyPublicFunctionForwarderError;
use crate::dependency_generic_bridge::SourceRewrite;

/// Route the member reads that name one imported symbol through its module alias
/// to a module-qualified local callable.
///
/// A `use <package> as <alias>` import binds the alias, so `<alias>.<symbol>`
/// reaches the resolver as a member expression that it folds back to the package
/// path; the backend has no lowering for that value. Rewriting each such member
/// read to a local alias of the existing bridge forwarder gives the front end a
/// plain local callable, which keeps argument checking and code generation on the
/// already supported path.
pub(crate) fn collect_package_import_value_aliases(
    dependency_package: &str,
    dependency_manifest_path: &Path,
    module_import_path: &[String],
    function: &FunctionDecl,
    contents: &str,
    root_module: &Module,
    occupied_root_names: &BTreeSet<String>,
    owners_by_symbol: &mut BTreeMap<String, DependencyExternOwner>,
    declarations: &mut Vec<String>,
    source_rewrites: &mut Vec<SourceRewrite>,
    type_renames: &crate::dependency_bridge_public_type_renames::DependencyTypeRenames,
) -> Result<(), DependencyPublicFunctionForwarderError> {
    let aliases = module_import_aliases(root_module, module_import_path);
    if aliases.is_empty() {
        return Ok(());
    }
    let references = collect_qualified_symbol_references(root_module, &aliases, &function.name);
    if references.is_empty() {
        return Ok(());
    }
    let Some(value_alias) = render_imported_dependency_public_function_value_alias(
        module_import_path,
        function,
        contents,
    ) else {
        return Ok(());
    };
    let value_alias_name =
        dependency_public_function_value_alias_name(module_import_path, &function.name);
    if occupied_root_names.contains(&value_alias_name) {
        return Err(DependencyPublicFunctionForwarderError::LocalConflict {
            symbol: value_alias_name,
        });
    }
    record_dependency_extern_declaration(
        dependency_package,
        dependency_manifest_path,
        &value_alias_name,
        type_renames.apply(module_import_path, &value_alias),
        owners_by_symbol,
        declarations,
    )
    .map_err(
        |(symbol, owner)| DependencyPublicFunctionForwarderError::DependencyConflict {
            symbol,
            owner,
        },
    )?;
    for span in references {
        source_rewrites.push(SourceRewrite {
            span,
            replacement: value_alias_name.clone(),
        });
    }
    Ok(())
}

#[cfg(test)]
#[path = "dependency_bridge_package_import_values_tests.rs"]
mod tests;
