//! Rendering of the project dependency graph as text and as JSON.

use std::path::Path;

use serde_json::Value as JsonValue;
use serde_json::json;

use crate::error::ProjectError;
use crate::manifest::{ProjectManifest, load_project_manifest};
use crate::paths::{
    default_interface_path, display_path, manifest_dir, package_name, project_manifest_path,
    relative_display_path,
};
use crate::status::{
    InterfaceArtifactStaleReason, InterfaceArtifactStatus, TransitiveReferenceFailure,
    TransitiveReferenceFailureSummary, append_interface_summary,
    append_reference_interface_summaries, interface_artifact_stale_reasons,
    interface_artifact_status, interface_artifact_status_detail,
    summarize_transitive_reference_failures,
};

pub fn render_project_graph(manifest: &ProjectManifest) -> String {
    let mut output = String::new();
    let manifest_dir = manifest_dir(manifest);
    output.push_str(&format!(
        "manifest: {}\n",
        display_path(&manifest.manifest_path)
    ));
    output.push_str(&format!(
        "package: {}\n",
        manifest
            .package
            .as_ref()
            .map(|package| package.name.as_str())
            .unwrap_or("<none>")
    ));

    if let Some(workspace) = &manifest.workspace {
        output.push_str("workspace_members:\n");
        for member in &workspace.members {
            output.push_str(&format!("  - {member}\n"));
        }
    } else {
        output.push_str("workspace_members: []\n");
    }

    if manifest.references.packages.is_empty() {
        output.push_str("references: []\n");
    } else {
        output.push_str("references:\n");
        for package in &manifest.references.packages {
            output.push_str(&format!("  - {package}\n"));
        }
    }

    if manifest.package.is_some() {
        let interface_path =
            default_interface_path(manifest).expect("package manifests have a default interface");
        append_interface_summary(&mut output, manifest_dir, manifest, &interface_path, "");
        append_reference_interface_summaries(&mut output, manifest_dir, manifest, "");
    }

    output
}

pub fn render_project_graph_resolved(manifest: &ProjectManifest) -> Result<String, ProjectError> {
    let mut output = render_project_graph(manifest);

    if manifest.package.is_some() || manifest.workspace.is_none() {
        return Ok(output);
    }

    let manifest_dir = manifest_dir(manifest);
    output.push_str("workspace_packages:\n");
    for member in &manifest
        .workspace
        .as_ref()
        .expect("workspace exists")
        .members
    {
        let member_path = manifest_dir.join(member);
        let member_manifest = match load_project_manifest(&member_path) {
            Ok(manifest) => manifest,
            Err(error) => {
                append_workspace_member_error(
                    &mut output,
                    manifest_dir,
                    member,
                    &project_manifest_path(&member_path),
                    &error,
                );
                continue;
            }
        };
        let package = match package_name(&member_manifest) {
            Ok(package) => package,
            Err(error) => {
                append_workspace_member_error(
                    &mut output,
                    manifest_dir,
                    member,
                    &member_manifest.manifest_path,
                    &error,
                );
                continue;
            }
        };
        let interface_path = match default_interface_path(&member_manifest) {
            Ok(path) => path,
            Err(error) => {
                append_workspace_member_error(
                    &mut output,
                    manifest_dir,
                    member,
                    &member_manifest.manifest_path,
                    &error,
                );
                continue;
            }
        };

        output.push_str(&format!("  - member: {member}\n"));
        output.push_str(&format!(
            "    manifest: {}\n",
            relative_display_path(manifest_dir, &member_manifest.manifest_path)
        ));
        output.push_str(&format!("    package: {package}\n"));
        append_interface_summary(
            &mut output,
            manifest_dir,
            &member_manifest,
            &interface_path,
            "    ",
        );

        if member_manifest.references.packages.is_empty() {
            output.push_str("    references: []\n");
        } else {
            output.push_str("    references:\n");
            for reference in &member_manifest.references.packages {
                output.push_str(&format!("      - {reference}\n"));
            }
        }

        append_reference_interface_summaries(&mut output, manifest_dir, &member_manifest, "    ");
    }

    Ok(output)
}

pub fn render_project_graph_resolved_json(
    manifest: &ProjectManifest,
) -> Result<String, ProjectError> {
    let rendered = serde_json::to_string_pretty(&project_graph_json(manifest))
        .expect("project graph json should serialize");
    Ok(format!("{rendered}\n"))
}

fn project_graph_json(manifest: &ProjectManifest) -> JsonValue {
    let manifest_dir = manifest_dir(manifest);
    let interface = if manifest.package.is_some() {
        let interface_path =
            default_interface_path(manifest).expect("package manifests have a default interface");
        project_graph_interface_summary_json(manifest_dir, manifest, &interface_path)
    } else {
        JsonValue::Null
    };
    let reference_interfaces = if manifest.package.is_some() {
        project_graph_reference_interface_summaries_json(manifest_dir, manifest)
    } else {
        Vec::new()
    };
    let workspace_packages = if manifest.package.is_none() && manifest.workspace.is_some() {
        project_graph_workspace_packages_json(manifest)
    } else {
        Vec::new()
    };

    json!({
        "schema": "ql.project.graph.v1",
        "manifest_path": display_path(&manifest.manifest_path),
        "package_name": manifest.package.as_ref().map(|package| package.name.as_str()),
        "workspace_members": manifest.workspace.as_ref().map(|workspace| workspace.members.clone()).unwrap_or_default(),
        "references": manifest.references.packages.clone(),
        "interface": interface,
        "reference_interfaces": reference_interfaces,
        "workspace_packages": workspace_packages,
    })
}

fn project_graph_workspace_packages_json(manifest: &ProjectManifest) -> Vec<JsonValue> {
    let root = manifest_dir(manifest);
    let mut members = Vec::new();

    for member in &manifest
        .workspace
        .as_ref()
        .expect("workspace exists")
        .members
    {
        let member_path = root.join(member);
        let member_manifest = match load_project_manifest(&member_path) {
            Ok(manifest) => manifest,
            Err(error) => {
                members.push(project_graph_workspace_member_error_json(
                    root,
                    member,
                    &project_manifest_path(&member_path),
                    &error,
                ));
                continue;
            }
        };
        let package = match package_name(&member_manifest) {
            Ok(package) => package.to_owned(),
            Err(error) => {
                members.push(project_graph_workspace_member_error_json(
                    root,
                    member,
                    &member_manifest.manifest_path,
                    &error,
                ));
                continue;
            }
        };
        let interface_path = match default_interface_path(&member_manifest) {
            Ok(path) => path,
            Err(error) => {
                members.push(project_graph_workspace_member_error_json(
                    root,
                    member,
                    &member_manifest.manifest_path,
                    &error,
                ));
                continue;
            }
        };

        members.push(json!({
            "member": member,
            "manifest_path": relative_display_path(root, &member_manifest.manifest_path),
            "package_name": package,
            "member_status": JsonValue::Null,
            "member_error": JsonValue::Null,
            "interface": project_graph_interface_summary_json(root, &member_manifest, &interface_path),
            "references": member_manifest.references.packages.clone(),
            "reference_interfaces": project_graph_reference_interface_summaries_json(root, &member_manifest),
        }));
    }

    members
}

fn project_graph_workspace_member_error_json(
    root: &Path,
    member: &str,
    manifest_path: &Path,
    error: &ProjectError,
) -> JsonValue {
    json!({
        "member": member,
        "manifest_path": relative_display_path(root, manifest_path),
        "package_name": JsonValue::Null,
        "member_status": project_graph_member_status(error),
        "member_error": project_graph_error_display_relative(root, error),
        "interface": JsonValue::Null,
        "references": Vec::<String>::new(),
        "reference_interfaces": Vec::<JsonValue>::new(),
    })
}

fn project_graph_interface_summary_json(
    root: &Path,
    manifest: &ProjectManifest,
    interface_path: &Path,
) -> JsonValue {
    let status = interface_artifact_status(manifest, interface_path);
    let stale_reasons = if status == InterfaceArtifactStatus::Stale {
        interface_artifact_stale_reasons(manifest, interface_path)
    } else {
        Vec::new()
    };

    json!({
        "path": relative_display_path(root, interface_path),
        "status": status.label(),
        "detail": interface_artifact_status_detail(interface_path, status),
        "stale_reasons": project_graph_stale_reasons_json(root, &stale_reasons),
    })
}

fn project_graph_reference_interface_summaries_json(
    root: &Path,
    manifest: &ProjectManifest,
) -> Vec<JsonValue> {
    let manifest_dir = manifest_dir(manifest);
    let mut references = Vec::new();

    for reference in &manifest.references.packages {
        let reference_manifest_path = project_manifest_path(&manifest_dir.join(reference));
        match load_project_manifest(&manifest_dir.join(reference)) {
            Ok(reference_manifest) => match default_interface_path(&reference_manifest) {
                Ok(interface_path) => {
                    let status = interface_artifact_status(&reference_manifest, &interface_path);
                    let stale_reasons = if status == InterfaceArtifactStatus::Stale {
                        interface_artifact_stale_reasons(&reference_manifest, &interface_path)
                    } else {
                        Vec::new()
                    };
                    let transitive_reference_failures =
                        summarize_transitive_reference_failures(root, &reference_manifest);

                    references.push(json!({
                        "reference": reference,
                        "manifest_path": relative_display_path(root, &reference_manifest_path),
                        "package_name": reference_manifest.package.as_ref().map(|package| package.name.as_str()),
                        "path": relative_display_path(root, &interface_path),
                        "status": status.label(),
                        "detail": interface_artifact_status_detail(&interface_path, status),
                        "stale_reasons": project_graph_stale_reasons_json(root, &stale_reasons),
                        "transitive_reference_failures": project_graph_transitive_reference_failures_json(
                            root,
                            &transitive_reference_failures,
                        ),
                    }));
                }
                Err(error) => {
                    references.push(json!({
                        "reference": reference,
                        "manifest_path": relative_display_path(root, &reference_manifest_path),
                        "package_name": JsonValue::Null,
                        "path": JsonValue::Null,
                        "status": "unresolved-package",
                        "detail": project_graph_error_display_relative(root, &error),
                        "stale_reasons": Vec::<JsonValue>::new(),
                        "transitive_reference_failures": project_graph_transitive_reference_failures_json(
                            root,
                            &TransitiveReferenceFailureSummary {
                                count: 0,
                                first_failure: None,
                            },
                        ),
                    }));
                }
            },
            Err(error) => {
                references.push(json!({
                    "reference": reference,
                    "manifest_path": relative_display_path(root, &reference_manifest_path),
                    "package_name": JsonValue::Null,
                    "path": JsonValue::Null,
                    "status": "unresolved-manifest",
                    "detail": project_graph_error_display_relative(root, &error),
                    "stale_reasons": Vec::<JsonValue>::new(),
                    "transitive_reference_failures": project_graph_transitive_reference_failures_json(
                        root,
                        &TransitiveReferenceFailureSummary {
                            count: 0,
                            first_failure: None,
                        },
                    ),
                }));
            }
        }
    }

    references
}

fn project_graph_transitive_reference_failures_json(
    root: &Path,
    summary: &TransitiveReferenceFailureSummary,
) -> JsonValue {
    json!({
        "count": summary.count,
        "first_failure": summary
            .first_failure
            .as_ref()
            .map(|failure| project_graph_transitive_reference_failure_json(root, failure)),
    })
}

fn project_graph_transitive_reference_failure_json(
    root: &Path,
    failure: &TransitiveReferenceFailure,
) -> JsonValue {
    json!({
        "manifest_path": relative_display_path(root, &failure.manifest_path),
        "interface_path": failure.interface_path.as_ref().map(|path| relative_display_path(root, path)),
        "status": failure.status,
        "detail": failure.detail,
        "stale_reasons": project_graph_stale_reasons_json(root, &failure.stale_reasons),
    })
}

fn project_graph_stale_reasons_json(
    root: &Path,
    stale_reasons: &[InterfaceArtifactStaleReason],
) -> Vec<JsonValue> {
    stale_reasons
        .iter()
        .map(|reason| {
            json!({
                "kind": reason.label(),
                "path": relative_display_path(root, reason.path()),
            })
        })
        .collect()
}

fn append_workspace_member_error(
    output: &mut String,
    root: &Path,
    member: &str,
    manifest_path: &Path,
    error: &ProjectError,
) {
    output.push_str(&format!("  - member: {member}\n"));
    output.push_str(&format!(
        "    manifest: {}\n",
        relative_display_path(root, manifest_path)
    ));
    output.push_str("    package: <unresolved>\n");
    output.push_str(&format!(
        "    member_status: {}\n",
        project_graph_member_status(error)
    ));
    output.push_str(&format!(
        "    member_error: {}\n",
        project_graph_error_display_relative(root, error)
    ));
}

pub(crate) fn project_graph_error_display_relative(root: &Path, error: &ProjectError) -> String {
    project_graph_error_display_with(error, |path| relative_display_path(root, path))
}

fn project_graph_error_display_with<F>(error: &ProjectError, mut render_path: F) -> String
where
    F: FnMut(&Path) -> String,
{
    if let Some(path) = project_error_missing_package_name_manifest_path(error) {
        return format!(
            "manifest `{}` does not declare `[package].name`",
            render_path(path)
        );
    }
    match error {
        ProjectError::ManifestNotFound { start } => format!(
            "could not find `qlang.toml` starting from `{}`",
            render_path(start)
        ),
        ProjectError::PackageNotDefined { path } => format!(
            "manifest `{}` does not declare `[package].name`",
            render_path(path)
        ),
        ProjectError::PackageSourceRootNotFound { path } => format!(
            "package source directory `{}` does not exist",
            render_path(path)
        ),
        ProjectError::Read { path, error } => {
            format!("failed to read manifest `{}`: {error}", render_path(path))
        }
        ProjectError::Parse { path, message } => {
            format!("invalid manifest `{}`: {message}", render_path(path))
        }
    }
}

fn project_error_missing_package_name_manifest_path(error: &ProjectError) -> Option<&Path> {
    match error {
        ProjectError::PackageNotDefined { path } => Some(path.as_path()),
        ProjectError::Parse { path, message } if message == "`[package].name` must be present" => {
            Some(path.as_path())
        }
        _ => None,
    }
}

fn project_graph_member_status(error: &ProjectError) -> &'static str {
    if project_error_missing_package_name_manifest_path(error).is_some() {
        "unresolved-package"
    } else {
        "unresolved-manifest"
    }
}
