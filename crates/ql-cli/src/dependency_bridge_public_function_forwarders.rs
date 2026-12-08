use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ql_ast::{ItemKind, Module};
use ql_project::InterfaceModule;

use crate::dependency_bridge_imports::{
    ImportedDependencyExterns, dependency_extern_is_imported,
    dependency_extern_type_scope_segments, dependency_import_local_names_for_module_function,
};
use crate::dependency_bridge_modules::dependency_interface_module_import_path;
use crate::dependency_bridge_names::{
    DependencyExternOwner, claim_dependency_extern_symbol, record_dependency_extern_declaration,
    render_imported_dependency_public_function_export_declaration,
    render_imported_dependency_public_function_local_alias,
    supports_dependency_public_function_import_bridge,
};
use crate::dependency_bridge_package_import_values::collect_package_import_value_aliases;
use crate::dependency_bridge_public_function_errors::DependencyPublicFunctionForwarderError;
use crate::dependency_bridge_public_type_renames::DependencyTypeRenames;
use crate::dependency_bridge_public_types::{
    collect_dependency_public_function_imported_type_dependencies,
    collect_dependency_public_function_type_dependencies, dependency_module_imported_type_owners,
    dependency_public_type_bridge_candidates, dependency_type_scope_claims_symbol,
};
use crate::dependency_bridge_source_modules::collect_dependency_source_module_bridge_items;
use crate::dependency_generic_bridge;

pub(crate) fn collect_dependency_public_function_forwarders_from_modules<E>(
    dependency_package: &str,
    dependency_manifest_path: &Path,
    modules: &[InterfaceModule],
    root_source_module: &Module,
    required_functions_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    occupied_root_names: &BTreeSet<String>,
    specialization_modules: &[dependency_generic_bridge::SpecializationModule<'_>],
    imported_name_modules: &[dependency_generic_bridge::SpecializationModule<'_>],
    required_types_by_module_path: &mut BTreeMap<Vec<String>, BTreeSet<String>>,
    owners_by_symbol: &mut BTreeMap<String, DependencyExternOwner>,
    forwarders: &mut Vec<String>,
    source_rewrites: &mut Vec<dependency_generic_bridge::SourceRewrite>,
    rendered_specializations: &mut BTreeSet<String>,
    read_source: impl FnMut(&Path) -> Result<String, E>,
    parse_source_module: impl FnMut(&Path, &str) -> Result<Module, E>,
    mut map_bridge_error: impl FnMut(DependencyPublicFunctionForwarderError) -> E,
    type_renames: &DependencyTypeRenames,
) -> Result<(), E> {
    collect_dependency_source_module_bridge_items(
        dependency_package,
        dependency_manifest_path,
        modules,
        root_source_module,
        read_source,
        parse_source_module,
        |source_module, dependency_source, imported_externs, module_import_path| {
            collect_dependency_module_public_function_forwarders(
                dependency_package,
                dependency_manifest_path,
                source_module,
                dependency_source,
                root_source_module,
                Some(imported_externs),
                required_functions_by_module_path.get(module_import_path),
                occupied_root_names,
                specialization_modules,
                imported_name_modules,
                required_types_by_module_path,
                owners_by_symbol,
                forwarders,
                source_rewrites,
                rendered_specializations,
                type_renames,
            )
            .map_err(&mut map_bridge_error)
        },
    )
}

pub(crate) fn collect_dependency_module_public_function_forwarders(
    dependency_package: &str,
    dependency_manifest_path: &Path,
    module: &Module,
    contents: &str,
    root_module: &Module,
    imported_externs: Option<&ImportedDependencyExterns>,
    required_function_names: Option<&BTreeSet<String>>,
    occupied_root_names: &BTreeSet<String>,
    specialization_modules: &[dependency_generic_bridge::SpecializationModule<'_>],
    imported_name_modules: &[dependency_generic_bridge::SpecializationModule<'_>],
    required_types_by_module_path: &mut BTreeMap<Vec<String>, BTreeSet<String>>,
    owners_by_symbol: &mut BTreeMap<String, DependencyExternOwner>,
    forwarders: &mut Vec<String>,
    source_rewrites: &mut Vec<dependency_generic_bridge::SourceRewrite>,
    rendered_specializations: &mut BTreeSet<String>,
    type_renames: &DependencyTypeRenames,
) -> Result<(), DependencyPublicFunctionForwarderError> {
    let module_import_path = dependency_interface_module_import_path(dependency_package, module);
    let type_candidates = dependency_public_type_bridge_candidates(module);
    let imported_type_owners = dependency_module_imported_type_owners(module);

    for item in &module.items {
        let ItemKind::Function(function) = &item.kind else {
            continue;
        };
        let imported = imported_externs.is_none_or(|imports| {
            dependency_extern_is_imported(imports, &module_import_path, &function.name)
                || dependency_extern_type_scope_segments(
                    imports,
                    &module_import_path,
                    &function.name,
                )
                .is_some_and(|scopes| {
                    scopes.iter().any(|scope| {
                        !dependency_type_scope_claims_symbol(module, scope, &function.name)
                    })
                })
        });
        let required_by_value = required_function_names.is_some_and(|required_function_names| {
            required_function_names.contains(&function.name)
        });
        if !imported && !required_by_value {
            continue;
        }
        if dependency_generic_bridge::supports_public_function_specialization(function) {
            let status = dependency_generic_bridge::render_public_function_specialization_status_with_context(
                &module_import_path,
                function,
                contents,
                root_module,
                module,
                specialization_modules,
                imported_name_modules,
                rendered_specializations,
            );
            let rendered = match status {
                dependency_generic_bridge::PublicFunctionSpecializationRender::Rendered(
                    rendered,
                ) => rendered,
                dependency_generic_bridge::PublicFunctionSpecializationRender::NotCalled
                    if !required_by_value =>
                {
                    continue;
                }
                dependency_generic_bridge::PublicFunctionSpecializationRender::NotCalled => {
                    return Err(DependencyPublicFunctionForwarderError::UnsupportedGeneric {
                        symbol: function.name.clone(),
                        reason: "no call site in this package reaches it".to_owned(),
                    });
                }
                dependency_generic_bridge::PublicFunctionSpecializationRender::Unsupported(gap) => {
                    return Err(DependencyPublicFunctionForwarderError::UnsupportedGeneric {
                        symbol: function.name.clone(),
                        reason: gap.to_string(),
                    });
                }
            };
            // A generic specialization forwarder declares no bare alias for the
            // symbol: it only renders `__ql_bridge_local_...__generic_<types>`
            // declarations plus call-site rewrites. Keying it on the bare symbol
            // would therefore fabricate a collision with a same-named symbol of
            // another dependency that cannot exist at link time, while two
            // dependencies may legitimately both expose `len` as long as the
            // consumer reaches each through its module alias. The qualified key
            // keeps the check honest for the same package and lets distinct
            // packages coexist.
            //
            // The exception is a consumer that imports the symbol by its bare
            // name (`use dep.symbol` or a group import): that spelling really
            // does name one dependency's symbol in the root module, so the bare
            // key is claimed too and a genuine collision stays reported. Do not
            // collapse this back into the single bare key the non-generic branch
            // below uses: that branch always declares `const <name>` in the
            // consumer's root module, so its bare key is unconditionally true.
            let qualified_symbol =
                dependency_qualified_symbol_name(&module_import_path, &function.name);
            record_dependency_extern_declaration(
                dependency_package,
                dependency_manifest_path,
                &qualified_symbol,
                type_renames.apply(&module_import_path, &rendered.declarations),
                owners_by_symbol,
                forwarders,
            )
            .map_err(|(symbol, owner)| {
                DependencyPublicFunctionForwarderError::DependencyConflict { symbol, owner }
            })?;
            for bare_symbol in dependency_generic_bridge::dependency_imported_bare_local_names(
                root_module,
                &module_import_path,
                &function.name,
            ) {
                claim_dependency_extern_symbol(
                    dependency_package,
                    dependency_manifest_path,
                    &bare_symbol,
                    owners_by_symbol,
                )
                .map_err(|(symbol, owner)| {
                    DependencyPublicFunctionForwarderError::DependencyConflict { symbol, owner }
                })?;
            }
            let type_dependencies =
                collect_dependency_public_function_type_dependencies(function, &type_candidates);
            if !type_dependencies.is_empty() {
                required_types_by_module_path
                    .entry(module_import_path.clone())
                    .or_default()
                    .extend(type_dependencies);
            }
            extend_imported_type_requirements(
                function,
                &imported_type_owners,
                required_types_by_module_path,
            );
            for (helper_name, helper_forwarder) in rendered.helper_forwarders {
                // The copied body spells the helper by its bare name, so the
                // declaration is a real root-module definition and collides on
                // that bare name. A name the consumer already declares (its own
                // definition, or the forwarder of an explicit bare or group
                // import) is left alone: the copied body resolves to that
                // existing definition.
                if occupied_root_names.contains(&helper_name)
                    || owners_by_symbol.contains_key(&helper_name)
                {
                    continue;
                }
                // A module the consumer imports by its path (`use std.memory as
                // memory`) is not the same thing as naming one of its symbols:
                // the non-generic branch above emitted the export declaration,
                // but the bare name the pasted body calls still needs its
                // `const` alias. `HelperForwarder::render` decides what is new.
                let imported = imported_externs.is_some_and(|imports| {
                    dependency_extern_is_imported(imports, &module_import_path, &helper_name)
                });
                let export_declaration_emitted = owners_by_symbol.contains_key(
                    &dependency_qualified_symbol_name(&module_import_path, &helper_name),
                );
                let Some(helper_text) =
                    helper_forwarder.render(imported, export_declaration_emitted)
                else {
                    continue;
                };
                record_dependency_extern_declaration(
                    dependency_package,
                    dependency_manifest_path,
                    &helper_name,
                    type_renames.apply(&module_import_path, &helper_text),
                    owners_by_symbol,
                    forwarders,
                )
                .map_err(|(symbol, owner)| {
                    DependencyPublicFunctionForwarderError::DependencyConflict { symbol, owner }
                })?;
            }
            source_rewrites.extend(rendered.call_rewrites);
            continue;
        }
        if !supports_dependency_public_function_import_bridge(function) {
            continue;
        }
        let type_dependencies =
            collect_dependency_public_function_type_dependencies(function, &type_candidates);
        // The exporting symbol name alone is not a root-module declaration: this
        // branch declares `extern "c" fn <module-qualified export name>` plus one
        // `const` per *local* name the consumer imports the symbol under (see
        // below), so a root top-level item that shares the exporting name only
        // collides when one of those local names is that same name. A package
        // root may define its own `same_name` and import `dep.same_name as
        // dep_same_name`; the bridge must render `const dep_same_name` and let
        // both coexisting definitions resolve on their own names. Checking
        // `function.name` here would reject exactly that case (and did: the
        // cross-package same-name re-export regression). Keep the check on the
        // rendered local names below -- that is what the linked module declares.
        // The bridge declares one `const` per local name the consumer imports
        // the symbol under, so those local names -- not the exporting symbol
        // name -- are what a second dependency really can collide on. A renamed
        // import (`use depa.describe as describe_a` next to
        // `use depb.describe as describe_b`) therefore declares both aliases,
        // while two imports that both bind the same local name still conflict.
        // A type-scoped import (`use dep.Type.{describe}`) is not one of these
        // names when `Type` provides its own `describe`: the method forwarder
        // owns that local name, and aliasing the module function here would
        // declare it twice.
        let local_names = dependency_import_local_names_for_module_function(
            root_module,
            &module_import_path,
            &function.name,
            required_by_value || imported_externs.is_none(),
            |scope| dependency_type_scope_claims_symbol(module, scope, &function.name),
        );
        for local_name in &local_names {
            if occupied_root_names.contains(local_name) {
                return Err(DependencyPublicFunctionForwarderError::LocalConflict {
                    symbol: local_name.clone(),
                });
            }
        }
        // One declaration block per exporting symbol: the `extern "c"` symbol
        // plus one `const` per local name, so the common single-import case
        // renders exactly the declaration it always did.
        let Some(export_declaration) =
            render_imported_dependency_public_function_export_declaration(
                &module_import_path,
                function,
                contents,
            )
        else {
            continue;
        };
        let mut declaration = export_declaration;
        for local_name in &local_names {
            let Some(local_alias) = render_imported_dependency_public_function_local_alias(
                &module_import_path,
                function,
                contents,
                local_name,
            ) else {
                continue;
            };
            declaration.push_str("\n\n");
            declaration.push_str(&local_alias);
        }
        // The local aliases are the consumer-visible names, so those are what two
        // packages collide on; the exporting symbol is additionally keyed by its
        // module-qualified name, which is unique per owning module.
        let qualified_symbol_name =
            dependency_qualified_symbol_name(&module_import_path, &function.name);
        claim_dependency_extern_symbol(
            dependency_package,
            dependency_manifest_path,
            &qualified_symbol_name,
            owners_by_symbol,
        )
        .map_err(|(symbol, owner)| {
            DependencyPublicFunctionForwarderError::DependencyConflict { symbol, owner }
        })?;
        for local_name in &local_names {
            claim_dependency_extern_symbol(
                dependency_package,
                dependency_manifest_path,
                local_name,
                owners_by_symbol,
            )
            .map_err(|(symbol, owner)| {
                DependencyPublicFunctionForwarderError::DependencyConflict { symbol, owner }
            })?;
        }
        forwarders.push(
            type_renames
                .apply(&module_import_path, declaration.trim())
                .to_owned(),
        );
        if !type_dependencies.is_empty() {
            required_types_by_module_path
                .entry(module_import_path.clone())
                .or_default()
                .extend(type_dependencies);
        }
        extend_imported_type_requirements(
            function,
            &imported_type_owners,
            required_types_by_module_path,
        );
        collect_package_import_value_aliases(
            dependency_package,
            dependency_manifest_path,
            &module_import_path,
            function,
            contents,
            root_module,
            occupied_root_names,
            owners_by_symbol,
            forwarders,
            source_rewrites,
            type_renames,
        )?;
    }

    Ok(())
}

/// The spelling a bridged symbol is registered under when the bridge emits no bare
/// alias for it: the owning module path joined with dots plus the symbol name.
fn dependency_qualified_symbol_name(module_import_path: &[String], symbol_name: &str) -> String {
    let mut rendered = module_import_path.join(".");
    if !rendered.is_empty() {
        rendered.push('.');
    }
    rendered.push_str(symbol_name);
    rendered
}

/// Requires the declaration of every type name the bridged signature imported
/// rather than declared from the importing module itself.
pub(crate) fn extend_imported_type_requirements(
    function: &ql_ast::FunctionDecl,
    imported_type_owners: &BTreeMap<String, Vec<String>>,
    required_types_by_module_path: &mut BTreeMap<Vec<String>, BTreeSet<String>>,
) {
    for (owner_module_path, type_names) in
        collect_dependency_public_function_imported_type_dependencies(
            function,
            imported_type_owners,
        )
    {
        required_types_by_module_path
            .entry(owner_module_path)
            .or_default()
            .extend(type_names);
    }
}

#[cfg(test)]
#[path = "dependency_bridge_public_function_forwarders_tests.rs"]
mod tests;
