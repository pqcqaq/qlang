use std::path::{Path, PathBuf};

use ql_driver::{BuildArtifact, BuildOptions};
use ql_project::{BuildTarget, BuildTargetKind, WorkspaceBuildTargets};

use crate::build_interface_emission::{
    emit_built_package_interface, emit_built_package_interface_quiet,
};
use crate::build_json_report::{BuildJsonReport, emit_build_json_failure};
use crate::build_outputs::{project_dependency_target_build_options, project_target_build_options};
use crate::build_plan::{BuildTargetJsonError, ProjectBuildPlanMember};
use crate::build_reporting::{
    build_json_emit_interface_failure, build_json_preflight_failure, build_json_target_prep_failure,
};
use crate::cli_utils::normalize_path;
use crate::project_target_build::{
    build_project_source_target, build_project_source_target_result,
};

/// The interface and profile emission choices a build invocation was started
/// with. Every target in a plan is built under the same choices, so they travel
/// through preparation as one value instead of three positional booleans.
#[derive(Clone, Copy)]
/// 三个 emit 开关在整条构建路径上同进同出：逐个按位置传递时，每新增一种
/// emit 都要修改调用链上每一层签名，所以合成一个值一次传到底。
pub(crate) struct BuildEmitFlags {
    pub(crate) emit_interface: bool,
    pub(crate) emit_overridden: bool,
    pub(crate) profile_overridden: bool,
}

pub(crate) fn execute_project_build_plan(
    path: &Path,
    members: &[WorkspaceBuildTargets],
    build_plan: &[ProjectBuildPlanMember],
    options: &BuildOptions,
    flags: BuildEmitFlags,
    json_report: &mut Option<BuildJsonReport>,
) -> Result<(), u8> {
    for plan_member in build_plan {
        ensure_required_targets(path, plan_member, json_report)?;
        if plan_member.member.targets.is_empty() {
            continue;
        }

        let mut first_artifact_path = None;
        let mut additional_artifacts = Vec::new();
        for (index, target) in plan_member.member.targets.iter().enumerate() {
            let artifact = build_plan_target(
                members,
                build_plan,
                plan_member,
                target,
                options,
                flags,
                json_report,
            )?;
            if let Some(report) = json_report.as_mut() {
                report.record_project_target(
                    &plan_member.member,
                    target,
                    &artifact,
                    plan_member.require_targets,
                );
            }
            if index == 0 {
                first_artifact_path = Some(artifact.path);
            } else {
                additional_artifacts.push(artifact.path);
            }
        }

        if plan_member.emit_interface {
            emit_plan_member_interface(
                path,
                plan_member,
                options,
                &first_artifact_path.expect("non-empty plan member should have first artifact"),
                &additional_artifacts,
                json_report,
            )?;
        }
    }

    Ok(())
}

fn ensure_required_targets(
    path: &Path,
    plan_member: &ProjectBuildPlanMember,
    json_report: &mut Option<BuildJsonReport>,
) -> Result<(), u8> {
    if !plan_member.require_targets || !plan_member.member.targets.is_empty() {
        return Ok(());
    }

    if json_report.is_some() {
        return emit_build_json_failure(
            json_report,
            build_json_preflight_failure(
                path,
                Some(&plan_member.member.member_manifest_path),
                Some(plan_member.member.package_name.as_str()),
                Some(true),
                "project",
                "build-plan",
                format!(
                    "package `{}` has no discovered build targets",
                    plan_member.member.package_name
                ),
                None,
                None,
                Some(0),
            ),
        );
    }

    eprintln!(
        "error: `ql build` package `{}` has no discovered build targets",
        plan_member.member.package_name
    );
    eprintln!(
        "note: failing package manifest: {}",
        normalize_path(&plan_member.member.member_manifest_path)
    );
    eprintln!(
        "hint: rerun `ql project targets {}` to inspect the discovered build targets",
        normalize_path(&plan_member.member.member_manifest_path)
    );
    Err(1)
}

fn build_plan_target(
    members: &[WorkspaceBuildTargets],
    build_plan: &[ProjectBuildPlanMember],
    plan_member: &ProjectBuildPlanMember,
    target: &BuildTarget,
    options: &BuildOptions,
    flags: BuildEmitFlags,
    json_report: &mut Option<BuildJsonReport>,
) -> Result<BuildArtifact, u8> {
    let target_options = build_options_for_plan_target(
        plan_member,
        target,
        options,
        flags.emit_overridden,
        flags.profile_overridden,
    );
    let library_dependency =
        !plan_member.require_targets && target.kind == BuildTargetKind::Library;

    if json_report.is_some() {
        return match build_project_source_target_result(
            build_plan,
            &plan_member.member.member_manifest_path,
            &target.path,
            &target_options,
            options,
            flags.profile_overridden,
            library_dependency,
        ) {
            Ok(artifact) => Ok(artifact),
            Err(BuildTargetJsonError::Early(error)) => {
                emit_build_json_failure(
                    json_report,
                    build_json_target_prep_failure(
                        &plan_member.member,
                        target,
                        plan_member.require_targets,
                        &error,
                    ),
                )?;
                Err(1)
            }
            Err(BuildTargetJsonError::Build(error)) => {
                let mut report = json_report
                    .take()
                    .expect("json report should exist for `ql build --json`");
                report.record_project_failure(
                    &plan_member.member,
                    target,
                    &error,
                    plan_member.require_targets,
                );
                print!("{}", report.into_json());
                Err(1)
            }
        };
    }

    build_project_source_target(
        members,
        "`ql build`",
        &plan_member.member.member_manifest_path,
        &target.path,
        &target_options,
        options,
        flags.profile_overridden,
        flags.emit_interface,
        library_dependency,
    )
}

fn build_options_for_plan_target(
    plan_member: &ProjectBuildPlanMember,
    target: &BuildTarget,
    options: &BuildOptions,
    emit_overridden: bool,
    profile_overridden: bool,
) -> BuildOptions {
    if plan_member.require_targets {
        project_target_build_options(
            &plan_member.member,
            target,
            options,
            emit_overridden,
            profile_overridden,
        )
    } else {
        project_dependency_target_build_options(
            &plan_member.member,
            target,
            options,
            emit_overridden,
            profile_overridden,
        )
    }
}

fn emit_plan_member_interface(
    path: &Path,
    plan_member: &ProjectBuildPlanMember,
    options: &BuildOptions,
    first_artifact_path: &Path,
    additional_artifacts: &[PathBuf],
    json_report: &mut Option<BuildJsonReport>,
) -> Result<(), u8> {
    if let Some(report) = json_report.as_mut() {
        let interface_result = match emit_built_package_interface_quiet(
            path,
            &plan_member.member.member_manifest_path,
            options,
            first_artifact_path,
            additional_artifacts,
        ) {
            Ok(result) => result,
            Err(error) => {
                return emit_build_json_failure(
                    json_report,
                    build_json_emit_interface_failure(
                        path,
                        Some(&plan_member.member.member_manifest_path),
                        Some(plan_member.member.package_name.as_str()),
                        &error,
                    ),
                );
            }
        };
        report.record_interface_result(
            Some(&plan_member.member.member_manifest_path),
            Some(plan_member.member.package_name.as_str()),
            true,
            interface_result,
        );
        return Ok(());
    }

    emit_built_package_interface(
        path,
        &plan_member.member.member_manifest_path,
        options,
        first_artifact_path,
        additional_artifacts,
    )
}

#[cfg(test)]
#[path = "build_project_execution_tests.rs"]
mod tests;
