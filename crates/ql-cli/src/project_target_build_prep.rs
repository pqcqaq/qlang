use std::fs;
use std::path::{Path, PathBuf};

use ql_driver::BuildOptions;
use ql_project::{BuildTargetKind, WorkspaceBuildTargets};

use crate::build_failure_reporting::report_build_input_path_failure;
use crate::build_outputs::project_dependency_target_build_options;
use crate::build_plan::{
    PrepareProjectTargetBuildError, PrepareProjectTargetBuildFailureKind, ProjectBuildPlanMember,
    resolve_project_build_plan_members, select_project_build_plan_root_members,
};
use crate::build_source_rewrites::render_local_generic_function_specializations;
use crate::cli_utils::normalize_path;
use crate::dependency_bridge_direct::{
    render_direct_dependency_bridge_items, render_direct_dependency_bridge_items_quiet,
};
use crate::dependency_bridge_package_under_test::render_package_under_test_bridge_items;
use crate::dependency_bridge_public_export_wrappers::{
    render_public_dependency_function_export_wrappers,
    render_public_dependency_function_export_wrappers_quiet,
};

#[derive(Clone, Debug, Default)]
pub(crate) struct PreparedProjectTargetBuild {
    pub(crate) source_override: Option<String>,
    pub(crate) additional_link_inputs: Vec<PathBuf>,
}

pub(crate) fn prepare_project_target_build_quiet(
    build_plan: &[ProjectBuildPlanMember],
    manifest_path: &Path,
    path: &Path,
    dependency_options: &BuildOptions,
    profile_overridden: bool,
    include_public_function_exports: bool,
) -> Result<PreparedProjectTargetBuild, PrepareProjectTargetBuildError> {
    let additional_link_inputs =
        project_dependency_link_inputs(build_plan, dependency_options, profile_overridden);
    let source = fs::read_to_string(path).map_err(|error| PrepareProjectTargetBuildError {
        failure_kind: PrepareProjectTargetBuildFailureKind::SourceRead {
            path: path.to_path_buf(),
            message: format!("failed to access `{}`: {error}", normalize_path(path)),
        },
    })?;
    let source_override = render_project_source_override_quiet(
        manifest_path,
        &source,
        include_public_function_exports,
    )?;

    Ok(PreparedProjectTargetBuild {
        source_override,
        additional_link_inputs,
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare_project_target_build(
    workspace_members: &[WorkspaceBuildTargets],
    command_label: &str,
    manifest_path: &Path,
    path: &Path,
    options: &BuildOptions,
    dependency_options: &BuildOptions,
    profile_overridden: bool,
    emit_interface: bool,
    include_public_function_exports: bool,
    report_failure: bool,
) -> Result<PreparedProjectTargetBuild, u8> {
    let selected_members =
        select_project_build_plan_root_members(workspace_members, &[manifest_path.to_path_buf()]);
    let build_plan =
        resolve_project_build_plan_members(workspace_members, &selected_members, command_label)?;
    let additional_link_inputs =
        project_dependency_link_inputs(&build_plan, dependency_options, profile_overridden);
    let source =
        read_project_source_for_build(path, Some(options), emit_interface, report_failure)?;
    let source_override = render_project_source_override(
        command_label,
        manifest_path,
        &source,
        include_public_function_exports,
        report_failure,
    )?;

    Ok(PreparedProjectTargetBuild {
        source_override,
        additional_link_inputs,
    })
}

pub(crate) fn prepare_project_test_target_build(
    workspace_members: &[WorkspaceBuildTargets],
    command_label: &str,
    manifest_path: &Path,
    path: &Path,
    dependency_options: &BuildOptions,
    profile_overridden: bool,
    report_failure: bool,
) -> Result<PreparedProjectTargetBuild, u8> {
    let selected_members =
        select_project_build_plan_root_members(workspace_members, &[manifest_path.to_path_buf()]);
    let build_plan =
        resolve_project_build_plan_members(workspace_members, &selected_members, command_label)?;
    let additional_link_inputs =
        project_test_link_inputs(&build_plan, dependency_options, profile_overridden);
    let source = read_project_source_for_build(path, None, false, report_failure)?;
    let mut bridge_items = render_direct_dependency_bridge_items(
        command_label,
        manifest_path,
        &source,
        report_failure,
    )?;
    bridge_items.append_items(render_package_under_test_bridge_items(
        command_label,
        workspace_members,
        manifest_path,
        &source,
        report_failure,
    )?);
    bridge_items.append_items(render_local_generic_function_specializations(&source));

    Ok(PreparedProjectTargetBuild {
        source_override: bridge_items.into_source_override(&source),
        additional_link_inputs,
    })
}

fn read_project_source_for_build(
    path: &Path,
    options: Option<&BuildOptions>,
    emit_interface: bool,
    report_failure: bool,
) -> Result<String, u8> {
    fs::read_to_string(path).map_err(|error| {
        if report_failure {
            eprintln!(
                "error: failed to access `{}`: {error}",
                normalize_path(path)
            );
            if emit_interface && let Some(options) = options {
                report_build_input_path_failure(path, options, true);
            }
        }
        1
    })
}

fn render_project_source_override_quiet(
    manifest_path: &Path,
    source: &str,
    include_public_function_exports: bool,
) -> Result<Option<String>, PrepareProjectTargetBuildError> {
    let mut bridge_items = render_direct_dependency_bridge_items_quiet(manifest_path, source)?;
    bridge_items.append_items(render_local_generic_function_specializations(source));
    let public_function_exports = if include_public_function_exports {
        render_public_dependency_function_export_wrappers_quiet(manifest_path, source)?
    } else {
        String::new()
    };
    bridge_items.append_declarations(&public_function_exports);
    Ok(bridge_items.into_source_override(source))
}

fn render_project_source_override(
    command_label: &str,
    manifest_path: &Path,
    source: &str,
    include_public_function_exports: bool,
    report_failure: bool,
) -> Result<Option<String>, u8> {
    let mut bridge_items = render_direct_dependency_bridge_items(
        command_label,
        manifest_path,
        source,
        report_failure,
    )?;
    bridge_items.append_items(render_local_generic_function_specializations(source));
    let public_function_exports = if include_public_function_exports {
        render_public_dependency_function_export_wrappers(
            command_label,
            manifest_path,
            source,
            report_failure,
        )?
    } else {
        String::new()
    };
    bridge_items.append_declarations(&public_function_exports);
    Ok(bridge_items.into_source_override(source))
}

pub(crate) fn project_dependency_link_inputs(
    build_plan: &[ProjectBuildPlanMember],
    dependency_options: &BuildOptions,
    profile_overridden: bool,
) -> Vec<PathBuf> {
    let mut outputs = Vec::new();
    for plan_member in build_plan.iter().rev() {
        if plan_member.require_targets {
            continue;
        }
        collect_library_link_inputs(
            &mut outputs,
            plan_member,
            dependency_options,
            profile_overridden,
        );
    }
    outputs
}

/// Collects every library artifact needed by a test executable in one pass.
///
/// Static archives are scanned once and in order, so every consumer archive must
/// precede the archives providing the symbols it references. The build plan is
/// post-ordered (dependencies first), so a single reversed pass yields exactly
/// that order: the package under test first, then its transitive dependencies.
pub(crate) fn project_test_link_inputs(
    build_plan: &[ProjectBuildPlanMember],
    dependency_options: &BuildOptions,
    profile_overridden: bool,
) -> Vec<PathBuf> {
    let mut outputs = Vec::new();
    for plan_member in build_plan.iter().rev() {
        collect_library_link_inputs(
            &mut outputs,
            plan_member,
            dependency_options,
            profile_overridden,
        );
    }
    outputs
}

fn collect_library_link_inputs(
    outputs: &mut Vec<PathBuf>,
    plan_member: &ProjectBuildPlanMember,
    dependency_options: &BuildOptions,
    profile_overridden: bool,
) {
    for target in &plan_member.member.targets {
        if target.kind != BuildTargetKind::Library {
            continue;
        }
        let target_options = project_dependency_target_build_options(
            &plan_member.member,
            target,
            dependency_options,
            false,
            profile_overridden,
        );
        if let Some(path) = target_options.output {
            outputs.push(path);
        }
    }
}

#[cfg(test)]
#[path = "project_target_build_prep_tests.rs"]
mod tests;
