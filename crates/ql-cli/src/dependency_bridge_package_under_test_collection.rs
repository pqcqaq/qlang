use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ql_ast::Module;

use crate::dependency_bridge_imports::{
    collect_imported_dependency_externs, collect_top_level_definition_names,
    dependency_extern_is_imported, extend_dependency_bridge_name_requirements,
};
use crate::dependency_bridge_modules::{
    PackageBridgeModule, dependency_interface_module_import_path,
};
use crate::dependency_bridge_names::DependencyExternOwner;
use crate::dependency_bridge_public_function_errors::DependencyPublicFunctionForwarderError;
use crate::dependency_bridge_public_function_forwarders::collect_dependency_module_public_function_forwarders;
use crate::dependency_bridge_public_method_forwarders::collect_dependency_module_public_method_forwarders;
use crate::dependency_bridge_public_type_declaration_collection::collect_dependency_module_public_type_declarations;
use crate::dependency_bridge_public_type_errors::DependencyPublicTypeBridgeError;
use crate::dependency_bridge_public_types::dependency_public_type_bridge_candidates;
use crate::dependency_generic_bridge;

pub(crate) struct CollectedPackageUnderTestBridgeItems {
    pub(crate) function_forwarders: Vec<String>,
    pub(crate) method_forwarders: Vec<String>,
    pub(crate) builtin_method_forwarders: Vec<String>,
    pub(crate) type_declarations: Vec<String>,
    pub(crate) drop_forwarders: Vec<String>,
    pub(crate) source_rewrites: Vec<dependency_generic_bridge::SourceRewrite>,
}

pub(crate) enum PackageUnderTestBridgeCollectionError {
    Function(DependencyPublicFunctionForwarderError),
    Type(DependencyPublicTypeBridgeError),
}

pub(crate) fn collect_package_under_test_bridge_items(
    package_name: &str,
    manifest_path: &Path,
    root_source_module: &Module,
    bridge_modules: &[PackageBridgeModule],
    specialization_modules: &[dependency_generic_bridge::SpecializationModule<'_>],
) -> Result<CollectedPackageUnderTestBridgeItems, PackageUnderTestBridgeCollectionError> {
    let module_import_paths = bridge_modules
        .iter()
        .map(|module| dependency_interface_module_import_path(package_name, &module.module))
        .collect::<BTreeSet<_>>();
    let imported_externs =
        collect_imported_dependency_externs(root_source_module, &module_import_paths);
    let occupied_root_names = collect_top_level_definition_names(root_source_module);

    let mut function_forwarders = Vec::new();
    let mut source_rewrites = Vec::new();
    let mut required_types_by_module_path = BTreeMap::<Vec<String>, BTreeSet<String>>::new();
    let mut function_owners = BTreeMap::<String, DependencyExternOwner>::new();
    let mut rendered_specializations = BTreeSet::new();
    for module in bridge_modules {
        collect_dependency_module_public_function_forwarders(
            package_name,
            manifest_path,
            &module.module,
            &module.source,
            root_source_module,
            Some(&imported_externs),
            None,
            &occupied_root_names,
            specialization_modules,
            &[],
            &mut required_types_by_module_path,
            &mut function_owners,
            &mut function_forwarders,
            &mut source_rewrites,
            &mut rendered_specializations,
            &crate::dependency_bridge_public_type_renames::DependencyTypeRenames::empty(),
        )
        .map_err(PackageUnderTestBridgeCollectionError::Function)?;
    }

    seed_imported_method_required_types(
        bridge_modules,
        package_name,
        &imported_externs,
        &mut required_types_by_module_path,
    );

    let mut method_forwarders = Vec::new();
    let excluded_traits = crate::dependency_bridge_public_types::owned_public_trait_names(
        &bridge_modules
            .iter()
            .map(|module| module.module.clone())
            .collect::<Vec<_>>(),
    );
    for module in bridge_modules {
        let mut discovered_required_types = BTreeMap::<Vec<String>, BTreeSet<String>>::new();
        collect_dependency_module_public_method_forwarders(
            package_name,
            &module.module,
            &module.source,
            root_source_module,
            &required_types_by_module_path,
            &mut discovered_required_types,
            &mut method_forwarders,
            &crate::dependency_bridge_public_type_renames::DependencyTypeRenames::empty(),
            &excluded_traits,
        );
        extend_dependency_bridge_name_requirements(
            &mut required_types_by_module_path,
            &discovered_required_types,
        );
    }

    let mut type_declarations = Vec::new();
    let mut type_owners = BTreeMap::<String, DependencyExternOwner>::new();
    // The package's own `extend <builtin>` methods stay in `lib.lib` and are
    // not callable across the boundary either: the test module's method lookup
    // scans only the `extend` blocks it holds, so the test module needs the
    // same forwarding `extend` block a dependency's methods get. The copied
    // signatures spell the package's own type names, so they are collected
    // before the type declarations that have to make those names resolvable.
    let builtin_method_forwarders =
        crate::dependency_bridge_builtin_method_forwarders::collect_package_under_test_builtin_method_forwarders(
            package_name,
            manifest_path,
            root_source_module,
            bridge_modules,
            &mut required_types_by_module_path,
        );
    for module in bridge_modules {
        let module_import_path =
            dependency_interface_module_import_path(package_name, &module.module);
        collect_dependency_module_public_type_declarations(
            package_name,
            manifest_path,
            &module.module,
            &module.source,
            Some(&imported_externs),
            required_types_by_module_path.get(&module_import_path),
            &occupied_root_names,
            // A sibling library module of the package under test is the same
            // package, so its declarations stay plain `struct`s and keep every
            // field reachable here.
            false,
            &mut type_owners,
            &mut type_declarations,
            &crate::dependency_bridge_public_type_renames::DependencyTypeRenames::empty(),
        )
        .map_err(PackageUnderTestBridgeCollectionError::Type)?;
    }

    // The package's own `impl Drop` blocks stay in `lib.lib` and are not
    // callable across the boundary, so the test module needs the same
    // forwarding `impl Drop` a dependency's types get.
    let drop_forwarders =
        crate::dependency_bridge_drop_forwarders::collect_package_under_test_drop_forwarders(
            package_name,
            manifest_path,
            root_source_module,
            bridge_modules,
            &required_types_by_module_path,
        );

    Ok(CollectedPackageUnderTestBridgeItems {
        function_forwarders,
        method_forwarders,
        builtin_method_forwarders,
        type_declarations,
        drop_forwarders,
        source_rewrites,
    })
}

/// Adds the package's own public aggregate types the test module imports directly
/// to the required-type map the method collector reads.
///
/// The function forwarder pass records the types its signatures mention, and a
/// method whose receiver type the test never passes to a bridged function would
/// otherwise stay invisible. `use minipkg.Thing as Thing` plus `thing.peek()`
/// names no function, so only the import says which type needs the method bridge.
fn seed_imported_method_required_types(
    bridge_modules: &[PackageBridgeModule],
    package_name: &str,
    imported_externs: &crate::dependency_bridge_imports::ImportedDependencyExterns,
    required_types_by_module_path: &mut BTreeMap<Vec<String>, BTreeSet<String>>,
) {
    for module in bridge_modules {
        let module_import_path =
            dependency_interface_module_import_path(package_name, &module.module);
        let type_candidates = dependency_public_type_bridge_candidates(&module.module);
        let required_types = required_types_by_module_path
            .entry(module_import_path.clone())
            .or_default();
        for (type_name, candidate) in &type_candidates {
            if candidate.decl.is_generic() {
                continue;
            }
            if dependency_extern_is_imported(imported_externs, &module_import_path, type_name) {
                required_types.insert(type_name.clone());
            }
        }
    }
}

#[cfg(test)]
#[path = "dependency_bridge_package_under_test_collection_tests.rs"]
mod tests;
