use std::path::Path;

use ql_ast::ItemKind;
use ql_parser::parse_source;
use ql_project::{load_project_manifest, package_name};

use crate::build_plan::{PrepareProjectTargetBuildError, target_prep_dependency_manifest_failure};
use crate::dependency_bridge_builtin_types::dependency_bridge_builtin_type_name;
use crate::dependency_bridge_modules::dependency_interface_module_import_path;
use crate::dependency_bridge_names::{
    render_dependency_drop_export_wrapper, render_dependency_public_function_export_wrapper,
    render_dependency_public_method_export_wrapper,
};
use crate::dependency_bridge_public_types::{
    dependency_public_struct_method_bridge_candidates, dependency_public_type_bridge_candidates,
};
use crate::dependency_bridge_reporting::report_dependency_bridge_prep_error;

pub(crate) fn render_public_dependency_function_export_wrappers(
    command_label: &str,
    manifest_path: &Path,
    source: &str,
    report_failure: bool,
) -> Result<String, u8> {
    let manifest = load_project_manifest(manifest_path).map_err(|error| {
        if report_failure {
            report_dependency_bridge_prep_error(command_label, &error);
        }
        1
    })?;
    let package_name = package_name(&manifest).map_err(|error| {
        if report_failure {
            report_dependency_bridge_prep_error(command_label, &error);
        }
        1
    })?;
    Ok(render_public_dependency_function_export_wrappers_for_package(package_name, source))
}

pub(crate) fn render_public_dependency_function_export_wrappers_quiet(
    manifest_path: &Path,
    source: &str,
) -> Result<String, PrepareProjectTargetBuildError> {
    let manifest = load_project_manifest(manifest_path)
        .map_err(|error| target_prep_dependency_manifest_failure(None, &error))?;
    let package_name = package_name(&manifest)
        .map_err(|error| target_prep_dependency_manifest_failure(Some(manifest_path), &error))?;
    Ok(render_public_dependency_function_export_wrappers_for_package(package_name, source))
}

fn render_public_dependency_function_export_wrappers_for_package(
    package_name: &str,
    source: &str,
) -> String {
    let Ok(module) = parse_source(source) else {
        return String::new();
    };

    let mut wrappers = Vec::new();
    let module_import_path = dependency_interface_module_import_path(package_name, &module);
    let type_candidates = dependency_public_type_bridge_candidates(&module);
    for item in &module.items {
        let ItemKind::Function(function) = &item.kind else {
            continue;
        };
        if let Some(wrapper) =
            render_dependency_public_function_export_wrapper(&module_import_path, function, source)
        {
            wrappers.push(wrapper);
        }
    }
    for item in &module.items {
        let ItemKind::Extend(extend_block) = &item.kind else {
            continue;
        };
        let Some(builtin_name) = dependency_bridge_builtin_type_name(&extend_block.target) else {
            continue;
        };
        for method in &extend_block.methods {
            if let Some(wrapper) = render_dependency_public_method_export_wrapper(
                &module_import_path,
                builtin_name,
                method,
                source,
            ) {
                wrappers.push(wrapper);
            }
        }
    }
    for struct_name in type_candidates.keys() {
        if type_candidates
            .get(struct_name)
            .is_some_and(|candidate| candidate.decl.is_generic())
        {
            continue;
        }
        for method in
            dependency_public_struct_method_bridge_candidates(&module, struct_name).values()
        {
            if let Some(wrapper) = render_dependency_public_method_export_wrapper(
                &module_import_path,
                struct_name,
                method,
                source,
            ) {
                wrappers.push(wrapper);
            }
        }
    }
    for type_name in destructor_types(&module) {
        if let Some(wrapper) =
            render_dependency_drop_export_wrapper(&module_import_path, &type_name)
        {
            wrappers.push(wrapper);
        }
    }

    wrappers.join("\n\n")
}

/// Every type this module gives a destructor to, in declaration order.
fn destructor_types(module: &ql_ast::Module) -> Vec<String> {
    let mut types = Vec::new();
    for item in &module.items {
        let ItemKind::Impl(impl_block) = &item.kind else {
            continue;
        };
        let Some(type_name) =
            crate::dependency_bridge_drop_forwarders::drop_impl_target_name(impl_block)
        else {
            continue;
        };
        if !types.contains(&type_name) {
            types.push(type_name);
        }
    }
    types
}

#[cfg(test)]
#[path = "dependency_bridge_public_export_wrappers_tests.rs"]
mod tests;
