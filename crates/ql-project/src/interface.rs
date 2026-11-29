//! Interface artifact (`.qi`) loading and parsing.

use std::fs;
use std::path::Path;
use std::path::PathBuf;

use ql_parser::parse_interface_source;

use ql_ast::Module;

use crate::error::{InterfaceError, ProjectError};
use crate::manifest::{
    BuildTarget, BuildTargetKind, InterfaceArtifact, InterfaceModule, ProjectManifest,
    load_project_manifest,
};
use crate::paths::manifest_dir;

pub fn load_interface_artifact(path: &Path) -> Result<InterfaceArtifact, InterfaceError> {
    let source = fs::read_to_string(path).map_err(|error| InterfaceError::Read {
        path: path.to_path_buf(),
        error,
    })?;
    parse_interface_artifact(path, &source)
}

pub fn load_reference_manifests(
    manifest: &ProjectManifest,
) -> Result<Vec<ProjectManifest>, ProjectError> {
    let manifest_dir = manifest_dir(manifest);
    let mut references = Vec::with_capacity(manifest.references.packages.len());
    for package in &manifest.references.packages {
        references.push(load_project_manifest(&manifest_dir.join(package))?);
    }
    Ok(references)
}

pub(crate) fn collect_package_sources_recursive(
    path: &Path,
    files: &mut Vec<PathBuf>,
) -> Result<(), ProjectError> {
    for entry in fs::read_dir(path).map_err(|error| ProjectError::Read {
        path: path.to_path_buf(),
        error,
    })? {
        let entry = entry.map_err(|error| ProjectError::Read {
            path: path.to_path_buf(),
            error,
        })?;
        let entry_path = entry.path();
        if entry_path.is_dir() {
            collect_package_sources_recursive(&entry_path, files)?;
        } else if entry_path.extension().and_then(|ext| ext.to_str()) == Some("ql") {
            files.push(entry_path);
        }
    }
    Ok(())
}

pub(crate) fn collect_bin_targets_recursive(
    path: &Path,
    targets: &mut Vec<BuildTarget>,
) -> Result<(), ProjectError> {
    for entry in fs::read_dir(path).map_err(|error| ProjectError::Read {
        path: path.to_path_buf(),
        error,
    })? {
        let entry = entry.map_err(|error| ProjectError::Read {
            path: path.to_path_buf(),
            error,
        })?;
        let entry_path = entry.path();
        if entry_path.is_dir() {
            collect_bin_targets_recursive(&entry_path, targets)?;
        } else if entry_path.extension().and_then(|ext| ext.to_str()) == Some("ql") {
            targets.push(BuildTarget {
                kind: BuildTargetKind::Binary,
                path: entry_path,
            });
        }
    }
    Ok(())
}

fn parse_interface_artifact(
    path: &Path,
    source: &str,
) -> Result<InterfaceArtifact, InterfaceError> {
    let normalized = source.replace("\r\n", "\n");
    let lines = normalized.lines().collect::<Vec<_>>();
    let mut index = 0;

    let version_line =
        next_nonempty_line(&lines, &mut index).ok_or_else(|| InterfaceError::Parse {
            path: path.to_path_buf(),
            message: "missing `// qlang interface v1` header".to_owned(),
        })?;
    if version_line != "// qlang interface v1" {
        return Err(InterfaceError::Parse {
            path: path.to_path_buf(),
            message: "expected `// qlang interface v1` header".to_owned(),
        });
    }

    let package_line =
        next_nonempty_line(&lines, &mut index).ok_or_else(|| InterfaceError::Parse {
            path: path.to_path_buf(),
            message: "missing `// package: ...` header".to_owned(),
        })?;
    let Some(package_name) = package_line.strip_prefix("// package: ") else {
        return Err(InterfaceError::Parse {
            path: path.to_path_buf(),
            message: "expected `// package: ...` header".to_owned(),
        });
    };

    let mut modules = Vec::new();
    let mut current_source = None::<String>;
    let mut current_lines = Vec::new();

    while index < lines.len() {
        let line = lines[index];
        index += 1;
        if let Some(source_path) = line.strip_prefix("// source: ") {
            if let Some(source_path) = current_source.take() {
                let contents = finalize_interface_module(&current_lines);
                let syntax = parse_interface_module(path, &source_path, &contents)?;
                modules.push(InterfaceModule {
                    source_path,
                    syntax,
                    contents,
                });
                current_lines.clear();
            }
            current_source = Some(source_path.to_owned());
            continue;
        }

        if current_source.is_none() {
            if line.trim().is_empty() {
                continue;
            }
            return Err(InterfaceError::Parse {
                path: path.to_path_buf(),
                message: "unexpected content before first `// source: ...` section".to_owned(),
            });
        }

        current_lines.push(line);
    }

    if let Some(source_path) = current_source {
        let contents = finalize_interface_module(&current_lines);
        let syntax = parse_interface_module(path, &source_path, &contents)?;
        modules.push(InterfaceModule {
            source_path,
            syntax,
            contents,
        });
    }

    Ok(InterfaceArtifact {
        package_name: package_name.to_owned(),
        modules,
    })
}

fn next_nonempty_line<'a>(lines: &'a [&str], index: &mut usize) -> Option<&'a str> {
    while *index < lines.len() {
        let line = lines[*index];
        *index += 1;
        if !line.trim().is_empty() {
            return Some(line);
        }
    }
    None
}

fn finalize_interface_module(lines: &[&str]) -> String {
    let joined = lines.join("\n");
    joined.trim_start_matches('\n').trim().to_owned()
}

fn parse_interface_module(
    path: &Path,
    source_path: &str,
    contents: &str,
) -> Result<Module, InterfaceError> {
    parse_interface_source(contents).map_err(|errors| InterfaceError::Parse {
        path: path.to_path_buf(),
        message: format!(
            "failed to parse interface section `{source_path}`: {}",
            errors
                .into_iter()
                .map(|error| format!("{} @ {}", error.message, error.span))
                .collect::<Vec<_>>()
                .join("; ")
        ),
    })
}
