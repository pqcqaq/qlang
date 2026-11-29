//! Lockfile rendering: resolving the reference graph once and freezing it to `qlang.lock`.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;

use serde_json::Value as JsonValue;
use serde_json::json;

use crate::error::ProjectError;
use crate::interface::load_reference_manifests;
use crate::manifest::{
    BuildTarget, ManifestBuildProfile, PROJECT_LOCKFILE_NAME, ProjectManifest,
    load_project_manifest,
};
use crate::paths::{
    manifest_dir, normalize_display_path, normalize_path, package_name, relative_display_path,
};
use crate::targets::{discover_package_build_targets, discover_workspace_build_targets};

#[derive(Clone, Debug, PartialEq, Eq)]
struct ProjectLockRoot {
    manifest_path: PathBuf,
    default_profile: Option<ManifestBuildProfile>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ProjectLockPackage {
    manifest_path: PathBuf,
    package_name: String,
    selected: bool,
    default_profile: Option<ManifestBuildProfile>,
    dependencies: Vec<PathBuf>,
    targets: Vec<BuildTarget>,
}

pub fn project_lockfile_path(manifest: &ProjectManifest) -> PathBuf {
    manifest_dir(manifest).join(PROJECT_LOCKFILE_NAME)
}

pub fn render_project_lockfile(manifest: &ProjectManifest) -> Result<String, ProjectError> {
    let rendered = serde_json::to_string_pretty(&project_lock_json(manifest)?)
        .expect("project lock json should serialize");
    Ok(format!("{rendered}\n"))
}

fn project_lock_json(manifest: &ProjectManifest) -> Result<JsonValue, ProjectError> {
    let root = manifest_dir(manifest);
    let lock_roots = project_lock_roots(manifest)?;
    let workspace_members = if manifest.workspace.is_some() {
        lock_roots
            .iter()
            .map(|root_package| relative_display_path(root, &root_package.manifest_path))
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let packages = collect_project_lock_packages(manifest, &lock_roots)?;

    Ok(json!({
        "schema": "ql.project.lock.v1",
        "root": {
            "kind": if manifest.workspace.is_some() { "workspace" } else { "package" },
            "manifest_path": relative_display_path(root, &manifest.manifest_path),
        },
        "workspace_members": workspace_members,
        "packages": packages
            .iter()
            .map(|package| project_lock_package_json(root, package))
            .collect::<Vec<_>>(),
    }))
}

fn project_lock_roots(manifest: &ProjectManifest) -> Result<Vec<ProjectLockRoot>, ProjectError> {
    if manifest.workspace.is_none() {
        return Ok(vec![ProjectLockRoot {
            manifest_path: manifest.manifest_path.clone(),
            default_profile: manifest.profile.as_ref().map(|profile| profile.default),
        }]);
    }

    Ok(discover_workspace_build_targets(manifest)?
        .into_iter()
        .map(|member| ProjectLockRoot {
            manifest_path: member.member_manifest_path,
            default_profile: member.default_profile,
        })
        .collect())
}

fn collect_project_lock_packages(
    root_manifest: &ProjectManifest,
    roots: &[ProjectLockRoot],
) -> Result<Vec<ProjectLockPackage>, ProjectError> {
    let mut selected_profiles = BTreeMap::new();
    for root in roots {
        selected_profiles.insert(normalize_path(&root.manifest_path), root.default_profile);
    }

    let mut manifest_cache = BTreeMap::new();
    manifest_cache.insert(
        normalize_path(&root_manifest.manifest_path),
        root_manifest.clone(),
    );

    let mut visiting = Vec::new();
    let mut visited = BTreeSet::new();
    let mut packages = Vec::new();

    for root in roots {
        visit_project_lock_package(
            &normalize_path(&root.manifest_path),
            root_manifest,
            &selected_profiles,
            &mut manifest_cache,
            &mut visiting,
            &mut visited,
            &mut packages,
        )?;
    }

    Ok(packages)
}

fn visit_project_lock_package(
    manifest_path: &Path,
    root_manifest: &ProjectManifest,
    selected_profiles: &BTreeMap<PathBuf, Option<ManifestBuildProfile>>,
    manifest_cache: &mut BTreeMap<PathBuf, ProjectManifest>,
    visiting: &mut Vec<PathBuf>,
    visited: &mut BTreeSet<PathBuf>,
    packages: &mut Vec<ProjectLockPackage>,
) -> Result<(), ProjectError> {
    let manifest_path = normalize_path(manifest_path);
    if visited.contains(&manifest_path) {
        return Ok(());
    }

    if let Some(cycle_start) = visiting.iter().position(|path| path == &manifest_path) {
        let cycle_packages = visiting[cycle_start..]
            .iter()
            .map(|path| project_lock_cycle_label(manifest_cache, path))
            .collect::<Vec<_>>();
        return Err(ProjectError::Parse {
            path: root_manifest.manifest_path.clone(),
            message: format!(
                "local dependencies contain a cycle involving: {}",
                cycle_packages.join(", ")
            ),
        });
    }

    let manifest = load_cached_project_manifest(manifest_cache, &manifest_path)?;
    let package_name = package_name(&manifest)?.to_owned();
    let targets = discover_package_build_targets(&manifest)?;
    let references = load_reference_manifests(&manifest)?;
    let dependency_paths = references
        .iter()
        .map(|reference| normalize_path(&reference.manifest_path))
        .collect::<Vec<_>>();

    for reference in references {
        manifest_cache.insert(normalize_path(&reference.manifest_path), reference);
    }

    visiting.push(manifest_path.clone());
    for dependency_path in &dependency_paths {
        visit_project_lock_package(
            dependency_path,
            root_manifest,
            selected_profiles,
            manifest_cache,
            visiting,
            visited,
            packages,
        )?;
    }
    visiting.pop();
    visited.insert(manifest_path.clone());

    packages.push(ProjectLockPackage {
        selected: selected_profiles.contains_key(&manifest_path),
        default_profile: selected_profiles
            .get(&manifest_path)
            .copied()
            .flatten()
            .or_else(|| manifest.profile.as_ref().map(|profile| profile.default)),
        manifest_path,
        package_name,
        dependencies: dependency_paths,
        targets,
    });

    Ok(())
}

fn load_cached_project_manifest(
    manifest_cache: &mut BTreeMap<PathBuf, ProjectManifest>,
    manifest_path: &Path,
) -> Result<ProjectManifest, ProjectError> {
    let manifest_path = normalize_path(manifest_path);
    if let Some(manifest) = manifest_cache.get(&manifest_path) {
        return Ok(manifest.clone());
    }

    let manifest = load_project_manifest(&manifest_path)?;
    manifest_cache.insert(manifest_path, manifest.clone());
    Ok(manifest)
}

fn project_lock_cycle_label(
    manifest_cache: &BTreeMap<PathBuf, ProjectManifest>,
    manifest_path: &Path,
) -> String {
    manifest_cache
        .get(&normalize_path(manifest_path))
        .and_then(|manifest| {
            manifest
                .package
                .as_ref()
                .map(|package| package.name.clone())
        })
        .unwrap_or_else(|| normalize_display_path(manifest_path))
}

fn project_lock_package_json(root: &Path, package: &ProjectLockPackage) -> JsonValue {
    json!({
        "manifest_path": relative_display_path(root, &package.manifest_path),
        "package_name": package.package_name,
        "selected": package.selected,
        "default_profile": package.default_profile.map(|profile| profile.as_str()),
        "dependencies": package
            .dependencies
            .iter()
            .map(|path| relative_display_path(root, path))
            .collect::<Vec<_>>(),
        "targets": package
            .targets
            .iter()
            .map(|target| json!({
                "kind": target.kind.as_str(),
                "path": relative_display_path(root, &target.path),
            }))
            .collect::<Vec<_>>(),
    })
}
