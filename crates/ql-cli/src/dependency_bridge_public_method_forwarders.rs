use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ql_ast::Module;

use crate::dependency_bridge_generic_method_forwarders::render_dependency_generic_method_mirror;
use crate::dependency_bridge_imports::{
    collect_imported_dependency_externs, dependency_extern_is_imported,
};
use crate::dependency_bridge_modules::dependency_interface_module_import_path;
use crate::dependency_bridge_names::render_imported_dependency_public_method_forwarder;
use crate::dependency_bridge_public_type_renames::DependencyTypeRenames;
use crate::dependency_bridge_public_types::{
    DependencyPublicTypeDecl, collect_dependency_public_function_type_dependencies,
    dependency_public_struct_method_bridge_candidates, dependency_public_type_bridge_candidates,
};
use crate::dependency_bridge_source_modules::collect_dependency_source_modules;

pub(crate) fn collect_dependency_public_method_forwarders_from_modules<E>(
    dependency_package: &str,
    dependency_manifest_path: &Path,
    modules: &[ql_project::InterfaceModule],
    consumer: &Module,
    required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    discovered_required_types: &mut BTreeMap<Vec<String>, BTreeSet<String>>,
    forwarders: &mut Vec<String>,
    read_source: impl FnMut(&Path) -> Result<String, E>,
    parse_source_module: impl FnMut(&Path, &str) -> Result<Module, E>,
    type_renames: &DependencyTypeRenames,
) -> Result<(), E> {
    collect_dependency_source_modules(
        dependency_manifest_path,
        modules,
        read_source,
        parse_source_module,
        |source_module, dependency_source| {
            collect_dependency_module_public_method_forwarders(
                dependency_package,
                source_module,
                dependency_source,
                consumer,
                required_types_by_module_path,
                discovered_required_types,
                forwarders,
                type_renames,
            );
            Ok(())
        },
    )
}

/// Renders the method forwarders a module's public aggregate types need.
///
/// Shared by the dependency path and the package-under-test path: both hold a
/// module's parsed source and the map of types the consumer requires per module
/// import path, and both need the same `impl` block the consumer's
/// `value.method()` resolves against.
pub(crate) fn collect_dependency_module_public_method_forwarders(
    dependency_package: &str,
    module: &Module,
    contents: &str,
    consumer: &Module,
    required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    discovered_required_types: &mut BTreeMap<Vec<String>, BTreeSet<String>>,
    forwarders: &mut Vec<String>,
    type_renames: &DependencyTypeRenames,
) {
    let module_import_path = dependency_interface_module_import_path(dependency_package, module);
    let type_candidates = dependency_public_type_bridge_candidates(module);
    let mut pending_types = required_types_by_module_path
        .get(&module_import_path)
        .cloned()
        .unwrap_or_default();
    // The signature walk only records the types a bridged function mentions. A
    // consumer that imports the type itself (`use dep.Bag as Bag`) and calls its
    // methods names no function at all, so without this the type never reaches
    // the method pass and `bag.push(...)` resolves to no member.
    let imported_externs = collect_imported_dependency_externs(
        consumer,
        &BTreeSet::from([module_import_path.clone()]),
    );
    for type_name in type_candidates.keys() {
        if dependency_extern_is_imported(&imported_externs, &module_import_path, type_name) {
            pending_types.insert(type_name.clone());
        }
    }
    let mut processed_types = BTreeSet::new();
    let mut emitted_methods = BTreeSet::<(String, String)>::new();

    while let Some(struct_name) = pending_types.iter().next().cloned() {
        pending_types.remove(&struct_name);
        if !processed_types.insert(struct_name.clone())
            || !type_candidates.contains_key(&struct_name)
        {
            continue;
        }
        if let Some(candidate) = type_candidates
            .get(&struct_name)
            .filter(|candidate| candidate.decl.is_generic())
        {
            if let DependencyPublicTypeDecl::Struct(struct_decl) = candidate.decl
                && let Some(mirror) = render_dependency_generic_method_mirror(
                    consumer,
                    module,
                    contents,
                    &struct_name,
                    struct_decl,
                )
            {
                forwarders.push(type_renames.apply(&module_import_path, &mirror));
            }
            // A mirrored signature can return or take another generic type of the
            // same module (`pair_value(self) -> Pair[T]`), and the consumer only
            // ever names the outer one. The block that other type needs has to be
            // rendered too, or `pair.first_value()` has no member even though the
            // outer call resolved. Walking the methods here is what makes the
            // mirror pass reach it; the non-generic branch below does the same for
            // the methods it forwards one by one.
            let mut dependencies = BTreeSet::new();
            for (_, method) in
                dependency_public_struct_method_bridge_candidates(module, &struct_name)
            {
                dependencies.extend(collect_dependency_public_function_type_dependencies(
                    method,
                    &type_candidates,
                ));
            }
            let required_types = discovered_required_types
                .entry(module_import_path.clone())
                .or_default();
            for dependency in dependencies {
                if required_types.insert(dependency.clone()) {
                    pending_types.insert(dependency);
                }
            }
            continue;
        }

        for (method_name, method) in
            dependency_public_struct_method_bridge_candidates(module, &struct_name)
        {
            let type_dependencies =
                collect_dependency_public_function_type_dependencies(method, &type_candidates);
            if !type_dependencies.is_empty() {
                let required_types = discovered_required_types
                    .entry(module_import_path.clone())
                    .or_default();
                for dependency in type_dependencies {
                    if required_types.insert(dependency.clone()) {
                        pending_types.insert(dependency);
                    }
                }
            }

            if !emitted_methods.insert((struct_name.clone(), method_name)) {
                continue;
            }

            if let Some(forwarder) = render_imported_dependency_public_method_forwarder(
                &module_import_path,
                &struct_name,
                method,
                contents,
            ) {
                forwarders.push(type_renames.apply(&module_import_path, &forwarder));
            }
        }
    }
}

#[cfg(test)]
#[path = "dependency_bridge_public_method_forwarders_tests.rs"]
mod tests;
