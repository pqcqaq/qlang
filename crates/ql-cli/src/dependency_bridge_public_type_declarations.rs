use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use ql_parser::parse_source;
use ql_project::load_project_manifest;

use crate::build_plan::{
    PrepareProjectTargetBuildError, report_project_build_dependency_error,
    target_prep_dependency_interface_failure, target_prep_dependency_manifest_failure,
    target_prep_dependency_source_parse_failure, target_prep_dependency_source_read_failure,
};
use crate::dependency_bridge_imports::collect_top_level_definition_names;
use crate::dependency_bridge_names::DependencyExternOwner;
use crate::dependency_bridge_public_type_declaration_collection::collect_dependency_module_public_type_declarations;
use crate::dependency_bridge_public_type_errors::{
    dependency_type_bridge_target_prep_error, report_direct_dependency_type_bridge_error,
};
use crate::dependency_bridge_reporting::{
    report_dependency_interface_load_failure, report_dependency_source_parse_failure,
    report_dependency_source_read_failure,
};
use crate::dependency_bridge_source_modules::collect_direct_dependency_source_module_bridge_items;
use crate::project_reference_closure::load_reference_manifest_closure;

pub(crate) fn render_direct_dependency_public_type_declarations(
    command_label: &str,
    manifest_path: &Path,
    source: &str,
    required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
    report_failure: bool,
) -> Result<String, u8> {
    let type_renames =
        crate::dependency_bridge_public_type_renames::direct_dependency_type_renames_for_source(
            manifest_path,
            source,
        );
    let manifest = load_project_manifest(manifest_path).map_err(|error| {
        if report_failure {
            report_project_build_dependency_error(command_label, None, &error);
        }
        1
    })?;
    let direct_dependencies = load_reference_manifest_closure(&manifest).map_err(|error| {
        if report_failure {
            report_project_build_dependency_error(command_label, Some(manifest_path), &error);
        }
        1
    })?;
    let root_source_module = match parse_source(source) {
        Ok(module) => module,
        Err(_) => return Ok(String::new()),
    };
    let occupied_root_names = collect_top_level_definition_names(&root_source_module);

    let mut declarations = Vec::new();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();

    collect_direct_dependency_source_module_bridge_items(
        &direct_dependencies,
        &root_source_module,
        |_dependency, error| {
            if report_failure {
                report_project_build_dependency_error(command_label, Some(manifest_path), error);
            }
            1
        },
        |_dependency, error| {
            if report_failure {
                report_project_build_dependency_error(command_label, Some(manifest_path), error);
            }
            1
        },
        |_dependency, _dependency_package, interface_path, error| {
            if report_failure {
                report_dependency_interface_load_failure(
                    command_label,
                    manifest_path,
                    "dependency public type bridges",
                    interface_path,
                    error,
                );
            }
            1
        },
        |_dependency, _dependency_package, dependency_source_path| {
            fs::read_to_string(dependency_source_path).map_err(|error| {
                if report_failure {
                    report_dependency_source_read_failure(
                        command_label,
                        manifest_path,
                        "dependency public type bridges",
                        dependency_source_path,
                        error,
                    );
                }
                1
            })
        },
        |_dependency, dependency_package, dependency_source_path, dependency_source| {
            parse_source(dependency_source).map_err(|_| {
                if report_failure {
                    report_dependency_source_parse_failure(
                        command_label,
                        dependency_package,
                        dependency_source_path,
                        "public type bridges",
                    );
                }
                1
            })
        },
        |dependency,
         dependency_package,
         source_module,
         dependency_source,
         imported_externs,
         module_import_path| {
            collect_dependency_module_public_type_declarations(
                dependency_package,
                &dependency.manifest_path,
                source_module,
                dependency_source,
                Some(imported_externs),
                required_types_by_module_path.get(module_import_path),
                &occupied_root_names,
                true,
                &mut owners_by_symbol,
                &mut declarations,
                &type_renames,
            )
            .map_err(|error| {
                if report_failure {
                    report_direct_dependency_type_bridge_error(
                        command_label,
                        dependency_package,
                        error,
                    );
                }
                1
            })
        },
    )?;

    Ok(declarations.join("\n\n"))
}

pub(crate) fn render_direct_dependency_public_type_declarations_quiet(
    manifest_path: &Path,
    source: &str,
    required_types_by_module_path: &BTreeMap<Vec<String>, BTreeSet<String>>,
) -> Result<String, PrepareProjectTargetBuildError> {
    let type_renames =
        crate::dependency_bridge_public_type_renames::direct_dependency_type_renames_for_source(
            manifest_path,
            source,
        );
    let manifest = load_project_manifest(manifest_path)
        .map_err(|error| target_prep_dependency_manifest_failure(None, &error))?;
    let root_source_module = match parse_source(source) {
        Ok(module) => module,
        Err(_) => return Ok(String::new()),
    };
    let occupied_root_names = collect_top_level_definition_names(&root_source_module);
    // A bridged signature may name a type its package imported rather than
    // declared, so the declaration can live beyond the direct references. Walk
    // the whole reference closure and let the required-type filter decide which
    // declarations are actually forwarded.
    let dependencies = load_reference_manifest_closure(&manifest)
        .map_err(|error| target_prep_dependency_manifest_failure(None, &error))?;

    let mut declarations = Vec::new();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();

    collect_direct_dependency_source_module_bridge_items(
        &dependencies,
        &root_source_module,
        |dependency_manifest, error| {
            target_prep_dependency_manifest_failure(Some(&dependency_manifest.manifest_path), error)
        },
        |dependency_manifest, error| {
            target_prep_dependency_manifest_failure(Some(&dependency_manifest.manifest_path), error)
        },
        |dependency_manifest, dependency_package, interface_path, error| {
            target_prep_dependency_interface_failure(
                &dependency_manifest.manifest_path,
                dependency_package,
                interface_path,
                error,
            )
        },
        |dependency_manifest, dependency_package, dependency_source_path| {
            fs::read_to_string(dependency_source_path).map_err(|error| {
                target_prep_dependency_source_read_failure(
                    &dependency_manifest.manifest_path,
                    dependency_package,
                    dependency_source_path,
                    error,
                )
            })
        },
        |dependency_manifest, dependency_package, dependency_source_path, dependency_source| {
            parse_source(dependency_source).map_err(|_| {
                target_prep_dependency_source_parse_failure(
                    &dependency_manifest.manifest_path,
                    dependency_package,
                    dependency_source_path,
                    "public type bridges",
                )
            })
        },
        |dependency_manifest,
         dependency_package,
         source_module,
         dependency_source,
         imported_externs,
         module_import_path| {
            collect_dependency_module_public_type_declarations(
                dependency_package,
                &dependency_manifest.manifest_path,
                source_module,
                dependency_source,
                Some(imported_externs),
                required_types_by_module_path.get(module_import_path),
                &occupied_root_names,
                true,
                &mut owners_by_symbol,
                &mut declarations,
                &type_renames,
            )
            .map_err(|error| {
                dependency_type_bridge_target_prep_error(
                    error,
                    dependency_package,
                    &dependency_manifest.manifest_path,
                )
            })
        },
    )?;

    Ok(declarations.join("\n\n"))
}
