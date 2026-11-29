//! Path helpers shared by the other project modules.

use std::fs;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;
use std::time::SystemTime;

use crate::error::ProjectError;
use crate::interface::collect_package_sources_recursive;
use crate::manifest::ProjectManifest;

pub(crate) fn project_manifest_path(path: &Path) -> PathBuf {
    if path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("qlang.toml"))
    {
        return path.to_path_buf();
    }

    path.join("qlang.toml")
}

pub(crate) fn file_modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}

pub fn manifest_dir(manifest: &ProjectManifest) -> &Path {
    manifest.manifest_path.parent().unwrap_or(Path::new("."))
}

pub fn package_name(manifest: &ProjectManifest) -> Result<&str, ProjectError> {
    manifest
        .package
        .as_ref()
        .map(|package| package.name.as_str())
        .ok_or_else(|| ProjectError::PackageNotDefined {
            path: manifest.manifest_path.clone(),
        })
}

pub fn package_source_root(manifest: &ProjectManifest) -> Result<PathBuf, ProjectError> {
    let _ = package_name(manifest)?;
    Ok(manifest_dir(manifest).join("src"))
}

pub fn collect_package_sources(manifest: &ProjectManifest) -> Result<Vec<PathBuf>, ProjectError> {
    let source_root = package_source_root(manifest)?;
    if !source_root.is_dir() {
        return Err(ProjectError::PackageSourceRootNotFound { path: source_root });
    }

    let mut files = Vec::new();
    collect_package_sources_recursive(&source_root, &mut files)?;
    files.sort();
    Ok(files)
}

pub fn default_interface_path(manifest: &ProjectManifest) -> Result<PathBuf, ProjectError> {
    let package_name = package_name(manifest)?;
    Ok(manifest_dir(manifest).join(format!("{package_name}.qi")))
}

pub(crate) fn parse_error(manifest_path: &Path, message: impl Into<String>) -> ProjectError {
    ProjectError::Parse {
        path: manifest_path.to_path_buf(),
        message: message.into(),
    }
}

pub(crate) fn display_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

pub(crate) fn relative_display_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .map(normalize_display_path)
        .unwrap_or_else(|_| display_path(path))
}

pub(crate) fn normalize_display_path(path: &Path) -> String {
    display_path(&normalize_path(path))
}

pub(crate) fn normalize_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            Component::RootDir => normalized.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() {
                    normalized.push(component.as_os_str());
                }
            }
            Component::Normal(part) => normalized.push(part),
        }
    }

    if normalized.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        normalized
    }
}
