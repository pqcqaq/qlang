//! Interface artifact freshness: the status enum, its reasons, and the transitive summary.

use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;

use crate::error::InterfaceError;
use crate::graph::project_graph_error_display_relative;
use crate::interface::load_interface_artifact;
use crate::manifest::{ProjectManifest, load_project_manifest};
use crate::paths::{
    collect_package_sources, default_interface_path, file_modified, manifest_dir, normalize_path,
    project_manifest_path, relative_display_path,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterfaceArtifactStatus {
    Missing,
    Unreadable,
    Invalid,
    Stale,
    Valid,
}

impl InterfaceArtifactStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Unreadable => "unreadable",
            Self::Invalid => "invalid",
            Self::Stale => "stale",
            Self::Valid => "valid",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InterfaceArtifactStaleReason {
    ManifestNewer { path: PathBuf },
    SourceNewer { path: PathBuf },
}

impl InterfaceArtifactStaleReason {
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::ManifestNewer { .. } => "manifest",
            Self::SourceNewer { .. } => "source",
        }
    }

    pub(crate) fn path(&self) -> &Path {
        match self {
            Self::ManifestNewer { path } | Self::SourceNewer { path } => path,
        }
    }
}

pub fn interface_artifact_status_detail(
    path: &Path,
    status: InterfaceArtifactStatus,
) -> Option<String> {
    match load_interface_artifact(path) {
        Err(InterfaceError::Read { error, .. })
            if status == InterfaceArtifactStatus::Unreadable =>
        {
            Some(error.to_string())
        }
        Err(InterfaceError::Parse { message, .. })
            if status == InterfaceArtifactStatus::Invalid =>
        {
            Some(message)
        }
        _ => None,
    }
}

pub(crate) fn append_interface_summary(
    output: &mut String,
    root: &Path,
    manifest: &ProjectManifest,
    interface_path: &Path,
    indent: &str,
) {
    let status = interface_artifact_status(manifest, interface_path);
    output.push_str(&format!("{indent}interface:\n"));
    output.push_str(&format!(
        "{indent}  path: {}\n",
        relative_display_path(root, interface_path)
    ));
    output.push_str(&format!("{indent}  status: {}\n", status.label()));
    if let Some(detail) = interface_artifact_status_detail(interface_path, status) {
        output.push_str(&format!("{indent}  detail: {detail}\n"));
    }
    if status == InterfaceArtifactStatus::Stale {
        let stale_reasons = interface_artifact_stale_reasons(manifest, interface_path);
        let stale_indent = format!("{indent}  ");
        append_stale_reason_summary(output, root, &stale_reasons, &stale_indent);
    }
}

pub(crate) fn append_reference_interface_summaries(
    output: &mut String,
    root: &Path,
    manifest: &ProjectManifest,
    indent: &str,
) {
    if manifest.references.packages.is_empty() {
        output.push_str(&format!("{indent}reference_interfaces: []\n"));
        return;
    }

    let manifest_dir = manifest_dir(manifest);
    output.push_str(&format!("{indent}reference_interfaces:\n"));
    for reference in &manifest.references.packages {
        let reference_manifest_path = project_manifest_path(&manifest_dir.join(reference));
        output.push_str(&format!("{indent}  - reference: {reference}\n"));
        output.push_str(&format!(
            "{indent}    manifest: {}\n",
            relative_display_path(root, &reference_manifest_path)
        ));
        match load_project_manifest(&manifest_dir.join(reference)) {
            Ok(reference_manifest) => match default_interface_path(&reference_manifest) {
                Ok(interface_path) => {
                    let status = interface_artifact_status(&reference_manifest, &interface_path);
                    let package = reference_manifest
                        .package
                        .as_ref()
                        .map(|package| package.name.as_str())
                        .unwrap_or("<unresolved>");
                    output.push_str(&format!("{indent}    package: {package}\n"));
                    output.push_str(&format!(
                        "{indent}    path: {}\n",
                        relative_display_path(root, &interface_path)
                    ));
                    output.push_str(&format!("{indent}    status: {}\n", status.label()));
                    let transitive_reference_failures =
                        summarize_transitive_reference_failures(root, &reference_manifest);
                    if transitive_reference_failures.count > 0 {
                        output.push_str(&format!(
                            "{indent}    transitive_reference_failures: {}\n",
                            transitive_reference_failures.count
                        ));
                        if let Some(first_failure) = &transitive_reference_failures.first_failure {
                            output.push_str(&format!(
                                "{indent}    first_transitive_failure_manifest: {}\n",
                                relative_display_path(root, &first_failure.manifest_path)
                            ));
                            if let Some(interface_path) = &first_failure.interface_path {
                                output.push_str(&format!(
                                    "{indent}    first_transitive_failure_path: {}\n",
                                    relative_display_path(root, interface_path)
                                ));
                            }
                            output.push_str(&format!(
                                "{indent}    first_transitive_failure_status: {}\n",
                                first_failure.status
                            ));
                            if let Some(detail) = &first_failure.detail {
                                output.push_str(&format!(
                                    "{indent}    first_transitive_failure_detail: {detail}\n"
                                ));
                            }
                            if !first_failure.stale_reasons.is_empty() {
                                output.push_str(&format!(
                                    "{indent}    first_transitive_failure_stale_reasons:\n"
                                ));
                                for reason in &first_failure.stale_reasons {
                                    output.push_str(&format!(
                                        "{indent}      - {}: {}\n",
                                        reason.label(),
                                        relative_display_path(root, reason.path())
                                    ));
                                }
                            }
                        }
                    }
                    if let Some(detail) = interface_artifact_status_detail(&interface_path, status)
                    {
                        output.push_str(&format!("{indent}    detail: {detail}\n"));
                    }
                    if status == InterfaceArtifactStatus::Stale {
                        let stale_reasons =
                            interface_artifact_stale_reasons(&reference_manifest, &interface_path);
                        let stale_indent = format!("{indent}    ");
                        append_stale_reason_summary(output, root, &stale_reasons, &stale_indent);
                    }
                }
                Err(error) => {
                    output.push_str(&format!("{indent}    package: <unresolved>\n"));
                    output.push_str(&format!("{indent}    path: <unresolved>\n"));
                    output.push_str(&format!("{indent}    status: unresolved-package\n"));
                    output.push_str(&format!(
                        "{indent}    detail: {}\n",
                        project_graph_error_display_relative(root, &error)
                    ));
                }
            },
            Err(error) => {
                output.push_str(&format!("{indent}    package: <unresolved>\n"));
                output.push_str(&format!("{indent}    path: <unresolved>\n"));
                output.push_str(&format!("{indent}    status: unresolved-manifest\n"));
                output.push_str(&format!(
                    "{indent}    detail: {}\n",
                    project_graph_error_display_relative(root, &error)
                ));
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TransitiveReferenceFailure {
    pub(crate) manifest_path: PathBuf,
    pub(crate) interface_path: Option<PathBuf>,
    pub(crate) status: &'static str,
    pub(crate) detail: Option<String>,
    pub(crate) stale_reasons: Vec<InterfaceArtifactStaleReason>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TransitiveReferenceFailureSummary {
    pub(crate) count: usize,
    pub(crate) first_failure: Option<TransitiveReferenceFailure>,
}

pub(crate) fn summarize_transitive_reference_failures(
    root: &Path,
    manifest: &ProjectManifest,
) -> TransitiveReferenceFailureSummary {
    let mut visited = BTreeSet::new();
    summarize_reference_failures_recursive(root, manifest, &mut visited)
}

fn summarize_reference_failures_recursive(
    root: &Path,
    manifest: &ProjectManifest,
    visited: &mut BTreeSet<PathBuf>,
) -> TransitiveReferenceFailureSummary {
    let manifest_path = manifest.manifest_path.clone();
    let manifest_key = normalize_path(&manifest_path);
    if !visited.insert(manifest_key) {
        return TransitiveReferenceFailureSummary {
            count: 0,
            first_failure: None,
        };
    }

    let manifest_dir = manifest_dir(manifest);
    let mut summary = TransitiveReferenceFailureSummary {
        count: 0,
        first_failure: None,
    };
    for reference in &manifest.references.packages {
        let reference_manifest_path = project_manifest_path(&manifest_dir.join(reference));
        match load_project_manifest(&manifest_dir.join(reference)) {
            Ok(reference_manifest) => {
                let interface_path = default_interface_path(&reference_manifest);
                match interface_path {
                    Ok(interface_path) => {
                        let status =
                            interface_artifact_status(&reference_manifest, &interface_path);
                        if status != InterfaceArtifactStatus::Valid {
                            summary.count += 1;
                            record_first_transitive_reference_failure(
                                &mut summary,
                                reference_manifest.manifest_path.clone(),
                                Some(interface_path.clone()),
                                status.label(),
                                interface_artifact_status_detail(&interface_path, status),
                                if status == InterfaceArtifactStatus::Stale {
                                    interface_artifact_stale_reasons(
                                        &reference_manifest,
                                        &interface_path,
                                    )
                                } else {
                                    Vec::new()
                                },
                            );
                        }
                    }
                    Err(error) => {
                        summary.count += 1;
                        record_first_transitive_reference_failure(
                            &mut summary,
                            reference_manifest.manifest_path.clone(),
                            None,
                            "unresolved-package",
                            Some(project_graph_error_display_relative(root, &error)),
                            Vec::new(),
                        );
                    }
                }
                let nested_summary =
                    summarize_reference_failures_recursive(root, &reference_manifest, visited);
                summary.count += nested_summary.count;
                if summary.first_failure.is_none() {
                    summary.first_failure = nested_summary.first_failure;
                }
            }
            Err(error) => {
                summary.count += 1;
                record_first_transitive_reference_failure(
                    &mut summary,
                    reference_manifest_path,
                    None,
                    "unresolved-manifest",
                    Some(project_graph_error_display_relative(root, &error)),
                    Vec::new(),
                );
            }
        }
    }

    summary
}

fn record_first_transitive_reference_failure(
    summary: &mut TransitiveReferenceFailureSummary,
    manifest_path: PathBuf,
    interface_path: Option<PathBuf>,
    status: &'static str,
    detail: Option<String>,
    stale_reasons: Vec<InterfaceArtifactStaleReason>,
) {
    summary
        .first_failure
        .get_or_insert(TransitiveReferenceFailure {
            manifest_path,
            interface_path,
            status,
            detail,
            stale_reasons,
        });
}

fn append_stale_reason_summary(
    output: &mut String,
    root: &Path,
    stale_reasons: &[InterfaceArtifactStaleReason],
    indent: &str,
) {
    if stale_reasons.is_empty() {
        return;
    }

    output.push_str(&format!("{indent}stale_reasons:\n"));
    for reason in stale_reasons {
        output.push_str(&format!(
            "{indent}  - {}: {}\n",
            reason.label(),
            relative_display_path(root, reason.path())
        ));
    }
}

pub fn interface_artifact_status(
    manifest: &ProjectManifest,
    path: &Path,
) -> InterfaceArtifactStatus {
    if !path.is_file() {
        return InterfaceArtifactStatus::Missing;
    }

    match load_interface_artifact(path) {
        Ok(_) => {
            if interface_artifact_is_stale(manifest, path) {
                InterfaceArtifactStatus::Stale
            } else {
                InterfaceArtifactStatus::Valid
            }
        }
        Err(InterfaceError::Parse { .. }) => InterfaceArtifactStatus::Invalid,
        Err(InterfaceError::Read { .. }) => InterfaceArtifactStatus::Unreadable,
    }
}

pub fn interface_artifact_stale_reasons(
    manifest: &ProjectManifest,
    interface_path: &Path,
) -> Vec<InterfaceArtifactStaleReason> {
    let interface_modified = match file_modified(interface_path) {
        Some(modified) => modified,
        None => return Vec::new(),
    };

    let mut stale_reasons = Vec::new();
    if file_modified(&manifest.manifest_path).is_some_and(|modified| modified > interface_modified)
    {
        stale_reasons.push(InterfaceArtifactStaleReason::ManifestNewer {
            path: manifest.manifest_path.clone(),
        });
    }

    if let Ok(source_paths) = collect_package_sources(manifest)
        && let Some(path) = source_paths
            .into_iter()
            .find(|path| file_modified(path).is_some_and(|modified| modified > interface_modified))
    {
        stale_reasons.push(InterfaceArtifactStaleReason::SourceNewer { path });
    }

    stale_reasons
}

fn interface_artifact_is_stale(manifest: &ProjectManifest, interface_path: &Path) -> bool {
    !interface_artifact_stale_reasons(manifest, interface_path).is_empty()
}
