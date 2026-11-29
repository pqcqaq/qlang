//! Discovery of build targets for a single package and for every workspace member.

use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;

use crate::error::ProjectError;
use crate::interface::collect_bin_targets_recursive;
use crate::manifest::{
    BuildTarget, BuildTargetKind, ProjectManifest, WorkspaceBuildTargets, load_project_manifest,
};
use crate::paths::{
    collect_package_sources, manifest_dir, normalize_display_path, normalize_path, package_name,
    package_source_root, parse_error, project_manifest_path,
};

pub fn discover_package_build_targets(
    manifest: &ProjectManifest,
) -> Result<Vec<BuildTarget>, ProjectError> {
    let _ = package_name(manifest)?;
    let source_root = package_source_root(manifest)?;
    if !source_root.is_dir() {
        return Err(ProjectError::PackageSourceRootNotFound { path: source_root });
    }

    let mut targets = Vec::new();
    if let Some(lib) = &manifest.lib {
        targets.push(BuildTarget {
            kind: BuildTargetKind::Library,
            path: resolve_declared_target_path(manifest, &lib.path, "`[lib].path`")?,
        });
    } else {
        let lib_path = source_root.join("lib.ql");
        if lib_path.is_file() {
            targets.push(BuildTarget {
                kind: BuildTargetKind::Library,
                path: lib_path,
            });
        }
    }

    if !manifest.bins.is_empty() {
        let mut seen = BTreeSet::new();
        for bin in &manifest.bins {
            let path = resolve_declared_target_path(manifest, &bin.path, "`[[bin]].path`")?;
            if seen.insert(path.clone()) {
                targets.push(BuildTarget {
                    kind: BuildTargetKind::Binary,
                    path,
                });
            }
        }
    } else {
        let main_path = source_root.join("main.ql");
        if main_path.is_file() {
            targets.push(BuildTarget {
                kind: BuildTargetKind::Binary,
                path: main_path,
            });
        }

        let bin_root = source_root.join("bin");
        if bin_root.is_dir() {
            let mut bin_targets = Vec::new();
            collect_bin_targets_recursive(&bin_root, &mut bin_targets)?;
            bin_targets.sort_by(|left, right| left.path.cmp(&right.path));
            targets.extend(bin_targets);
        }
    }

    if targets.is_empty() {
        let sources = collect_package_sources(manifest)?;
        if sources.len() == 1 {
            targets.push(BuildTarget {
                kind: BuildTargetKind::Source,
                path: sources[0].clone(),
            });
        }
    }

    Ok(targets)
}

fn resolve_declared_target_path(
    manifest: &ProjectManifest,
    relative_path: &str,
    field_name: &str,
) -> Result<PathBuf, ProjectError> {
    let raw_path = Path::new(relative_path);
    if raw_path.is_absolute() {
        return Err(parse_error(
            &manifest.manifest_path,
            format!("{field_name} must be a package-relative `.ql` path under `src/`"),
        ));
    }

    let package_root = normalize_path(manifest_dir(manifest));
    let source_root = normalize_path(&package_root.join("src"));
    let target_path = normalize_path(&package_root.join(raw_path));
    if !target_path.starts_with(&source_root) {
        return Err(parse_error(
            &manifest.manifest_path,
            format!("{field_name} must stay under `src/`"),
        ));
    }

    if target_path.extension().and_then(|ext| ext.to_str()) != Some("ql") {
        return Err(parse_error(
            &manifest.manifest_path,
            format!("{field_name} must point to a `.ql` source file under `src/`"),
        ));
    }

    if !target_path.is_file() {
        return Err(parse_error(
            &manifest.manifest_path,
            format!(
                "{field_name} declares missing target `{}`",
                normalize_display_path(&target_path)
            ),
        ));
    }

    Ok(target_path)
}

pub fn discover_workspace_build_targets(
    manifest: &ProjectManifest,
) -> Result<Vec<WorkspaceBuildTargets>, ProjectError> {
    if manifest.workspace.is_none() {
        return Ok(vec![WorkspaceBuildTargets {
            member_manifest_path: manifest.manifest_path.clone(),
            package_name: package_name(manifest)?.to_owned(),
            default_profile: manifest.profile.as_ref().map(|profile| profile.default),
            targets: discover_package_build_targets(manifest)?,
        }]);
    }

    let workspace_default_profile = manifest.profile.as_ref().map(|profile| profile.default);
    let member_manifests = ordered_workspace_member_manifests(manifest)?;
    let mut members = Vec::with_capacity(member_manifests.len());
    for member_manifest in &member_manifests {
        members.push(WorkspaceBuildTargets {
            member_manifest_path: member_manifest.manifest_path.clone(),
            package_name: package_name(member_manifest)?.to_owned(),
            default_profile: member_manifest
                .profile
                .as_ref()
                .map(|profile| profile.default)
                .or(workspace_default_profile),
            targets: discover_package_build_targets(member_manifest)?,
        });
    }
    Ok(members)
}

fn ordered_workspace_member_manifests(
    workspace_manifest: &ProjectManifest,
) -> Result<Vec<ProjectManifest>, ProjectError> {
    let manifest_dir = manifest_dir(workspace_manifest);
    let mut member_manifests = Vec::new();
    for member in &workspace_manifest
        .workspace
        .as_ref()
        .expect("workspace presence checked above")
        .members
    {
        let member_path = manifest_dir.join(member);
        member_manifests.push(load_project_manifest(&member_path)?);
    }

    let ordered_member_indexes =
        workspace_member_dependency_order(workspace_manifest, &member_manifests)?;
    Ok(ordered_member_indexes
        .into_iter()
        .map(|index| member_manifests[index].clone())
        .collect())
}

fn workspace_member_dependency_order(
    workspace_manifest: &ProjectManifest,
    member_manifests: &[ProjectManifest],
) -> Result<Vec<usize>, ProjectError> {
    let mut member_indexes = std::collections::HashMap::with_capacity(member_manifests.len());
    for (index, manifest) in member_manifests.iter().enumerate() {
        member_indexes.insert(normalize_path(&manifest.manifest_path), index);
    }

    let mut indegrees = vec![0usize; member_manifests.len()];
    let mut dependents = vec![Vec::new(); member_manifests.len()];

    for (member_index, manifest) in member_manifests.iter().enumerate() {
        let member_dir = manifest_dir(manifest);
        let mut local_dependencies = BTreeSet::new();
        for reference in &manifest.references.packages {
            let dependency_manifest_path =
                normalize_path(&project_manifest_path(&member_dir.join(reference)));
            let Some(&dependency_index) = member_indexes.get(&dependency_manifest_path) else {
                continue;
            };
            if local_dependencies.insert(dependency_index) {
                indegrees[member_index] += 1;
                dependents[dependency_index].push(member_index);
            }
        }
    }

    let mut ordered = Vec::with_capacity(member_manifests.len());
    let mut processed = vec![false; member_manifests.len()];
    while let Some(next_index) =
        (0..member_manifests.len()).find(|&index| !processed[index] && indegrees[index] == 0)
    {
        processed[next_index] = true;
        ordered.push(next_index);
        for &dependent_index in &dependents[next_index] {
            indegrees[dependent_index] -= 1;
        }
    }

    if ordered.len() == member_manifests.len() {
        return Ok(ordered);
    }

    let cycle_packages = member_manifests
        .iter()
        .enumerate()
        .filter(|(index, _)| !processed[*index])
        .map(|(_, manifest)| {
            manifest
                .package
                .as_ref()
                .map(|package| package.name.clone())
                .unwrap_or_else(|| normalize_display_path(&manifest.manifest_path))
        })
        .collect::<Vec<_>>();
    Err(ProjectError::Parse {
        path: workspace_manifest.manifest_path.clone(),
        message: format!(
            "workspace member local dependencies contain a cycle involving: {}",
            cycle_packages.join(", ")
        ),
    })
}
