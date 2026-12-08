use std::fs;
use std::path::{Path, PathBuf};

use ql_driver::BuildOptions;
use ql_project::{BuildTargetKind, WorkspaceBuildTargets};

use crate::bridge_system_call::{BridgeInstallEdition, BridgeInstallSite};
use crate::build_failure_reporting::report_build_input_path_failure;
use crate::build_outputs::project_dependency_target_build_options;
use crate::build_plan::{
    PrepareProjectTargetBuildError, PrepareProjectTargetBuildFailureKind, ProjectBuildPlanMember,
    resolve_project_build_plan_members, select_project_build_plan_root_members,
};
use crate::build_source_rewrites::render_local_generic_function_specializations;
use crate::cli_utils::normalize_path;
use crate::dependency_bridge_direct::{QuietBridgeSink, ReportingBridgeSink};
use crate::dependency_bridge_modules::package_under_test_imported_type_requirements;
use crate::dependency_bridge_package_under_test::render_package_under_test_bridge_items;
use crate::dependency_bridge_public_export_wrappers::{
    render_public_dependency_function_export_wrappers,
    render_public_dependency_function_export_wrappers_quiet,
};
use crate::package_sibling_merge::render_package_sibling_source_merge;
use crate::test_unit_dependency_visibility::test_unit_imported_dependency_members;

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
        failure_kind: Box::new(PrepareProjectTargetBuildFailureKind::SourceRead {
            path: path.to_path_buf(),
            message: format!("failed to access `{}`: {error}", normalize_path(path)),
        }),
    })?;
    let source = merge_package_sibling_source_quiet(manifest_path, path, source)?;
    let source_override = render_project_source_override_quiet(
        manifest_path,
        source.text(),
        include_public_function_exports,
    )?;
    let source_override = source_override.or_else(|| source.merged_source());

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
    let source =
        merge_package_sibling_source(command_label, manifest_path, path, source, report_failure)?;
    let source_override = render_project_source_override(
        command_label,
        manifest_path,
        source.text(),
        include_public_function_exports,
        report_failure,
    )?;
    let source_override = source_override.or_else(|| source.merged_source());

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
    let source = read_project_source_for_build(path, None, false, report_failure)?;
    let mut selected_members =
        select_project_build_plan_root_members(workspace_members, &[manifest_path.to_path_buf()]);
    let imported_dependency_members =
        test_unit_imported_dependency_members(workspace_members, manifest_path, &source);
    selected_members.extend(imported_dependency_members.iter().cloned());
    let build_plan =
        resolve_project_build_plan_members(workspace_members, &selected_members, command_label)?;
    let additional_link_inputs =
        project_test_link_inputs(&build_plan, dependency_options, profile_overridden);
    let extra_type_requirements = match workspace_members.iter().find(|member| {
        normalize_path(&member.member_manifest_path) == normalize_path(manifest_path)
    }) {
        Some(member) => package_under_test_imported_type_requirements(
            command_label,
            member,
            &source,
            report_failure,
        )?,
        None => std::collections::BTreeMap::new(),
    };
    let sink = ReportingBridgeSink::with_requirements(
        command_label,
        report_failure,
        &extra_type_requirements,
    );
    let mut bridge_items = BridgeInstallSite::new(
        &sink,
        BridgeInstallEdition::Reporting,
        manifest_path,
        &source,
    )
    .install()?;
    bridge_items.append_items(render_package_under_test_bridge_items(
        command_label,
        workspace_members,
        manifest_path,
        &source,
        report_failure,
    )?);
    // A test file may import a workspace package the package under test does not
    // reference; the declared-reference bridge above has nothing for it. Mirror
    // those members like the package under test so imported values have local
    // declarations, and link their libraries via the widened plan above.
    for imported_member in &imported_dependency_members {
        bridge_items.append_items(render_package_under_test_bridge_items(
            command_label,
            workspace_members,
            &imported_member.member_manifest_path,
            &source,
            report_failure,
        )?);
    }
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

/// Inlines the package's own modules into a build unit.
///
/// `ql build`/`ql run` compile one source string per target, so a same-package
/// `use` of a sibling module has nothing to lower against. Inlining the package's
/// own modules makes the build unit hold its sibling items as ordinary local
/// declarations — the same shape a single-file package already has — without
/// touching the cross-package bridge.
fn merge_package_sibling_source(
    command_label: &str,
    manifest_path: &Path,
    path: &Path,
    source: String,
    report_failure: bool,
) -> Result<MergedProjectSource, u8> {
    match render_package_sibling_source_merge(manifest_path, path, &source) {
        Ok(Some(merged)) => Ok(MergedProjectSource::Merged(merged)),
        Ok(None) => Ok(MergedProjectSource::Unchanged(source)),
        Err(error) => {
            if report_failure {
                eprintln!("error: {command_label} {}", error.message());
            }
            Err(1)
        }
    }
}

fn merge_package_sibling_source_quiet(
    manifest_path: &Path,
    path: &Path,
    source: String,
) -> Result<MergedProjectSource, PrepareProjectTargetBuildError> {
    match render_package_sibling_source_merge(manifest_path, path, &source) {
        Ok(Some(merged)) => Ok(MergedProjectSource::Merged(merged)),
        Ok(None) => Ok(MergedProjectSource::Unchanged(source)),
        Err(error) => Err(PrepareProjectTargetBuildError {
            failure_kind: Box::new(PrepareProjectTargetBuildFailureKind::SourceRead {
                path: error.path().to_path_buf(),
                message: error.message(),
            }),
        }),
    }
}

/// A build unit's source after the package's own modules were inlined into it.
#[derive(Clone, Debug)]
enum MergedProjectSource {
    Merged(String),
    Unchanged(String),
}

impl MergedProjectSource {
    fn text(&self) -> &str {
        match self {
            Self::Merged(source) | Self::Unchanged(source) => source,
        }
    }

    /// The source override to build, when the bridge renderers produced none of
    /// their own: a build unit whose own modules were inlined must be compiled
    /// from the merged text, or the sibling items are dropped again and the
    /// same-package import has nothing to lower against.
    fn merged_source(self) -> Option<String> {
        match self {
            Self::Merged(source) => Some(source),
            Self::Unchanged(_) => None,
        }
    }
}

fn render_project_source_override_quiet(
    manifest_path: &Path,
    source: &str,
    include_public_function_exports: bool,
) -> Result<Option<String>, PrepareProjectTargetBuildError> {
    let sink = QuietBridgeSink;
    let mut bridge_items =
        BridgeInstallSite::new(&sink, BridgeInstallEdition::Quiet, manifest_path, source)
            .install()?;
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
    let sink = ReportingBridgeSink::new(command_label, report_failure);
    let mut bridge_items = BridgeInstallSite::new(
        &sink,
        BridgeInstallEdition::Reporting,
        manifest_path,
        source,
    )
    .install()?;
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
