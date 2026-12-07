use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::build_plan::PrepareProjectTargetBuildError;
use crate::build_source_rewrites::{
    RenderedDependencyBridgeItems, join_dependency_bridge_sections,
};
use crate::dependency_bridge_builtin_method_forwarders::{
    render_direct_dependency_extend_method_forwarders,
    render_direct_dependency_extend_method_forwarders_quiet,
};
use crate::dependency_bridge_drop_forwarders::{
    render_direct_dependency_drop_forwarders, render_direct_dependency_drop_forwarders_quiet,
};
use crate::dependency_bridge_externs::{
    render_direct_dependency_extern_declarations,
    render_direct_dependency_extern_declarations_quiet,
};
use crate::dependency_bridge_imports::extend_dependency_bridge_name_requirements;
use crate::dependency_bridge_public_functions::{
    render_direct_dependency_public_function_forwarders,
    render_direct_dependency_public_function_forwarders_quiet,
};
use crate::dependency_bridge_public_methods::{
    render_direct_dependency_public_method_forwarders,
    render_direct_dependency_public_method_forwarders_quiet,
};
use crate::dependency_bridge_public_type_declarations::{
    render_direct_dependency_public_type_declarations,
    render_direct_dependency_public_type_declarations_quiet,
};
use crate::dependency_bridge_public_values::{
    render_direct_dependency_public_value_declarations,
    render_direct_dependency_public_value_declarations_quiet,
};
use crate::dependency_bridge_trait_default_methods::{
    render_direct_dependency_trait_default_methods,
    render_direct_dependency_trait_default_methods_quiet,
};

pub(crate) fn render_direct_dependency_bridge_items(
    command_label: &str,
    manifest_path: &Path,
    source: &str,
    report_failure: bool,
) -> Result<RenderedDependencyBridgeItems, u8> {
    render_direct_dependency_bridge_items_with_requirements(
        command_label,
        manifest_path,
        source,
        &BTreeMap::new(),
        report_failure,
    )
}

/// Renders the direct dependency bridge, seeded with type requirements the
/// caller derives from sources other than the compiled unit.
///
/// The package-under-test bridge copies declarations of the package's own types
/// into the test unit, and a copied declaration's field may name a type that is
/// not mentioned in the test source at all (`Vec` used only inside a copied
/// struct's field). Those declarations still need the dependency's extern type
/// declaration in the unit, so the caller collects the field-type leaves and
/// hands them over as `extra_type_requirements`, keyed exactly like the bridge's
/// own requirement map: owner module path to type names.
pub(crate) fn render_direct_dependency_bridge_items_with_requirements(
    command_label: &str,
    manifest_path: &Path,
    source: &str,
    extra_type_requirements: &BTreeMap<Vec<String>, BTreeSet<String>>,
    report_failure: bool,
) -> Result<RenderedDependencyBridgeItems, u8> {
    let value_declarations = render_direct_dependency_public_value_declarations(
        command_label,
        manifest_path,
        source,
        report_failure,
    )?;
    let function_forwarders = render_direct_dependency_public_function_forwarders(
        command_label,
        manifest_path,
        source,
        &value_declarations.required_functions_by_module_path,
        report_failure,
    )?;
    let mut required_types_by_module_path = value_declarations.required_types_by_module_path;
    extend_dependency_bridge_name_requirements(
        &mut required_types_by_module_path,
        extra_type_requirements,
    );
    extend_dependency_bridge_name_requirements(
        &mut required_types_by_module_path,
        &function_forwarders.required_types_by_module_path,
    );
    let method_forwarders = render_direct_dependency_public_method_forwarders(
        command_label,
        manifest_path,
        source,
        &required_types_by_module_path,
        report_failure,
    )?;
    extend_dependency_bridge_name_requirements(
        &mut required_types_by_module_path,
        &method_forwarders.required_types_by_module_path,
    );
    let trait_default_methods = render_direct_dependency_trait_default_methods(
        command_label,
        manifest_path,
        source,
        &required_types_by_module_path,
        report_failure,
    )?;
    extend_dependency_bridge_name_requirements(
        &mut required_types_by_module_path,
        &trait_default_methods.required_types_by_module_path,
    );
    let type_renames =
        crate::dependency_bridge_public_type_renames::direct_dependency_type_renames_for_source(
            manifest_path,
            source,
        );
    let extend_method_forwarders = render_direct_dependency_extend_method_forwarders(
        command_label,
        manifest_path,
        source,
        &type_renames,
        report_failure,
    )?;
    extend_dependency_bridge_name_requirements(
        &mut required_types_by_module_path,
        &extend_method_forwarders.required_types_by_module_path,
    );
    let type_declarations = render_direct_dependency_public_type_declarations(
        command_label,
        manifest_path,
        source,
        &required_types_by_module_path,
        report_failure,
    )?;
    let extern_declarations = render_direct_dependency_extern_declarations(
        command_label,
        manifest_path,
        source,
        report_failure,
    )?;
    let drop_forwarders = render_direct_dependency_drop_forwarders(
        command_label,
        manifest_path,
        source,
        &required_types_by_module_path,
        report_failure,
    )?;
    let declarations =
        join_dependency_bridge_sections(&type_declarations, &value_declarations.declarations);
    let declarations = join_dependency_bridge_sections(&declarations, &extern_declarations);
    let declarations = join_dependency_bridge_sections(&declarations, &drop_forwarders);
    let declarations =
        join_dependency_bridge_sections(&declarations, &function_forwarders.forwarders);
    let declarations =
        join_dependency_bridge_sections(&declarations, &method_forwarders.forwarders);
    let declarations =
        join_dependency_bridge_sections(&declarations, &trait_default_methods.declarations);
    let declarations =
        join_dependency_bridge_sections(&declarations, &extend_method_forwarders.forwarders);
    let mut source_rewrites = function_forwarders.source_rewrites;
    source_rewrites.extend(type_renames.consumer_rewrites(source));
    Ok(RenderedDependencyBridgeItems {
        declarations,
        source_rewrites,
    })
}

pub(crate) fn render_direct_dependency_bridge_items_quiet(
    manifest_path: &Path,
    source: &str,
) -> Result<RenderedDependencyBridgeItems, PrepareProjectTargetBuildError> {
    let value_declarations =
        render_direct_dependency_public_value_declarations_quiet(manifest_path, source)?;
    let function_forwarders = render_direct_dependency_public_function_forwarders_quiet(
        manifest_path,
        source,
        &value_declarations.required_functions_by_module_path,
    )?;
    let mut required_types_by_module_path = value_declarations.required_types_by_module_path;
    extend_dependency_bridge_name_requirements(
        &mut required_types_by_module_path,
        &function_forwarders.required_types_by_module_path,
    );
    let method_forwarders = render_direct_dependency_public_method_forwarders_quiet(
        manifest_path,
        source,
        &required_types_by_module_path,
    )?;
    extend_dependency_bridge_name_requirements(
        &mut required_types_by_module_path,
        &method_forwarders.required_types_by_module_path,
    );
    let trait_default_methods = render_direct_dependency_trait_default_methods_quiet(
        manifest_path,
        source,
        &required_types_by_module_path,
    )?;
    extend_dependency_bridge_name_requirements(
        &mut required_types_by_module_path,
        &trait_default_methods.required_types_by_module_path,
    );
    let type_renames =
        crate::dependency_bridge_public_type_renames::direct_dependency_type_renames_for_source(
            manifest_path,
            source,
        );
    let extend_method_forwarders = render_direct_dependency_extend_method_forwarders_quiet(
        manifest_path,
        source,
        &type_renames,
    )?;
    extend_dependency_bridge_name_requirements(
        &mut required_types_by_module_path,
        &extend_method_forwarders.required_types_by_module_path,
    );
    let type_declarations = render_direct_dependency_public_type_declarations_quiet(
        manifest_path,
        source,
        &required_types_by_module_path,
    )?;
    let extern_declarations =
        render_direct_dependency_extern_declarations_quiet(manifest_path, source)?;
    let drop_forwarders = render_direct_dependency_drop_forwarders_quiet(
        manifest_path,
        source,
        &required_types_by_module_path,
    )?;
    let declarations =
        join_dependency_bridge_sections(&type_declarations, &value_declarations.declarations);
    let declarations = join_dependency_bridge_sections(&declarations, &extern_declarations);
    let declarations = join_dependency_bridge_sections(&declarations, &drop_forwarders);
    let declarations =
        join_dependency_bridge_sections(&declarations, &function_forwarders.forwarders);
    let declarations =
        join_dependency_bridge_sections(&declarations, &method_forwarders.forwarders);
    let declarations =
        join_dependency_bridge_sections(&declarations, &trait_default_methods.declarations);
    let declarations =
        join_dependency_bridge_sections(&declarations, &extend_method_forwarders.forwarders);
    let mut source_rewrites = function_forwarders.source_rewrites;
    source_rewrites.extend(type_renames.consumer_rewrites(source));
    Ok(RenderedDependencyBridgeItems {
        declarations,
        source_rewrites,
    })
}

#[cfg(test)]
#[path = "dependency_bridge_direct_tests.rs"]
mod tests;
