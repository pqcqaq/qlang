//! Project manifest types plus the TOML reader that turns `qlang.toml` into them.

use std::fs;
use std::path::Path;
use std::path::PathBuf;

use toml::Value;

use ql_ast::Module;

use crate::error::ProjectError;
use crate::paths::parse_error;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageManifest {
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManifestBuildProfile {
    Debug,
    Release,
}

impl ManifestBuildProfile {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "debug" => Some(Self::Debug),
            "release" => Some(Self::Release),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Release => "release",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceManifest {
    pub members: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReferencesManifest {
    pub packages: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryTargetManifest {
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BinaryTargetManifest {
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileManifest {
    pub default: ManifestBuildProfile,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectManifest {
    pub manifest_path: PathBuf,
    pub package: Option<PackageManifest>,
    pub workspace: Option<WorkspaceManifest>,
    pub references: ReferencesManifest,
    pub profile: Option<ProfileManifest>,
    pub lib: Option<LibraryTargetManifest>,
    pub bins: Vec<BinaryTargetManifest>,
}

pub const PROJECT_LOCKFILE_NAME: &str = "qlang.lock";

#[derive(Clone, Debug, PartialEq)]
pub struct InterfaceModule {
    pub source_path: String,
    pub contents: String,
    pub syntax: Module,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InterfaceArtifact {
    pub package_name: String,
    pub modules: Vec<InterfaceModule>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildTargetKind {
    Library,
    Binary,
    Source,
}

impl BuildTargetKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Library => "lib",
            Self::Binary => "bin",
            Self::Source => "source",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildTarget {
    pub kind: BuildTargetKind,
    pub path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceBuildTargets {
    pub member_manifest_path: PathBuf,
    pub package_name: String,
    pub default_profile: Option<ManifestBuildProfile>,
    pub targets: Vec<BuildTarget>,
}

pub fn load_project_manifest(path: &Path) -> Result<ProjectManifest, ProjectError> {
    let manifest_path = find_manifest_path(path)?;
    let source = fs::read_to_string(&manifest_path).map_err(|error| ProjectError::Read {
        path: manifest_path.clone(),
        error,
    })?;
    let value = toml::from_str::<Value>(&source).map_err(|error| ProjectError::Parse {
        path: manifest_path.clone(),
        message: error.to_string(),
    })?;
    let Some(root) = value.as_table() else {
        return Err(ProjectError::Parse {
            path: manifest_path.clone(),
            message: "top-level manifest must be a TOML table".to_owned(),
        });
    };

    let package = parse_package(root, &manifest_path)?;
    let workspace = parse_workspace(root, &manifest_path)?;
    let references = parse_references(root, &manifest_path)?;
    let profile = parse_profile(root, &manifest_path)?;
    let lib = parse_lib(root, &manifest_path)?;
    let bins = parse_bins(root, &manifest_path)?;

    if package.is_none() && workspace.is_none() {
        return Err(ProjectError::Parse {
            path: manifest_path.clone(),
            message: "`qlang.toml` requires `[package]` or `[workspace]`".to_owned(),
        });
    }

    if package.is_none() && (lib.is_some() || !bins.is_empty()) {
        return Err(ProjectError::Parse {
            path: manifest_path.clone(),
            message: "`[lib]` and `[[bin]]` require `[package]`".to_owned(),
        });
    }

    Ok(ProjectManifest {
        manifest_path,
        package,
        workspace,
        references,
        profile,
        lib,
        bins,
    })
}

fn find_manifest_path(path: &Path) -> Result<PathBuf, ProjectError> {
    let start = if path.as_os_str().is_empty() {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    } else {
        path.to_path_buf()
    };

    if start.is_file()
        && start
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("qlang.toml"))
    {
        return Ok(start);
    }

    let mut current = if start.is_dir() {
        start.clone()
    } else {
        start
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    };

    loop {
        let candidate = current.join("qlang.toml");
        if candidate.is_file() {
            return Ok(candidate);
        }
        let Some(parent) = current.parent() else {
            break;
        };
        current = parent.to_path_buf();
    }

    Err(ProjectError::ManifestNotFound { start })
}

fn parse_package(
    root: &toml::Table,
    manifest_path: &Path,
) -> Result<Option<PackageManifest>, ProjectError> {
    let Some(package) = root.get("package") else {
        return Ok(None);
    };
    let Some(package) = package.as_table() else {
        return Err(parse_error(
            manifest_path,
            "`[package]` must be a TOML table",
        ));
    };
    let Some(name) = package.get("name") else {
        return Err(parse_error(
            manifest_path,
            "`[package].name` must be present",
        ));
    };
    let Some(name) = name.as_str() else {
        return Err(parse_error(
            manifest_path,
            "`[package].name` must be a string",
        ));
    };

    Ok(Some(PackageManifest {
        name: name.to_owned(),
    }))
}

fn parse_workspace(
    root: &toml::Table,
    manifest_path: &Path,
) -> Result<Option<WorkspaceManifest>, ProjectError> {
    let Some(workspace) = root.get("workspace") else {
        return Ok(None);
    };
    let Some(workspace) = workspace.as_table() else {
        return Err(parse_error(
            manifest_path,
            "`[workspace]` must be a TOML table",
        ));
    };
    let members = parse_string_array(
        workspace.get("members"),
        "`[workspace].members`",
        manifest_path,
    )?
    .unwrap_or_default();
    Ok(Some(WorkspaceManifest { members }))
}

fn parse_profile(
    root: &toml::Table,
    manifest_path: &Path,
) -> Result<Option<ProfileManifest>, ProjectError> {
    let Some(profile) = root.get("profile") else {
        return Ok(None);
    };
    let Some(profile) = profile.as_table() else {
        return Err(parse_error(
            manifest_path,
            "`[profile]` must be a TOML table",
        ));
    };
    if profile.keys().any(|key| key != "default") {
        return Err(parse_error(
            manifest_path,
            "`[profile]` currently only supports `default = \"debug|release\"`",
        ));
    }

    let Some(default) = profile.get("default") else {
        return Err(parse_error(
            manifest_path,
            "`[profile].default` must be present",
        ));
    };
    let Some(default) = default.as_str() else {
        return Err(parse_error(
            manifest_path,
            "`[profile].default` must be a string",
        ));
    };
    let Some(default) = ManifestBuildProfile::parse(default) else {
        return Err(parse_error(
            manifest_path,
            "`[profile].default` must be `debug` or `release`",
        ));
    };

    Ok(Some(ProfileManifest { default }))
}

fn parse_lib(
    root: &toml::Table,
    manifest_path: &Path,
) -> Result<Option<LibraryTargetManifest>, ProjectError> {
    let Some(lib) = root.get("lib") else {
        return Ok(None);
    };
    let Some(lib) = lib.as_table() else {
        return Err(parse_error(manifest_path, "`[lib]` must be a TOML table"));
    };
    let path = parse_declared_target_path_field(lib, manifest_path, "`[lib]`")?;
    Ok(Some(LibraryTargetManifest { path }))
}

fn parse_bins(
    root: &toml::Table,
    manifest_path: &Path,
) -> Result<Vec<BinaryTargetManifest>, ProjectError> {
    let Some(bins) = root.get("bin") else {
        return Ok(Vec::new());
    };
    let Some(bins) = bins.as_array() else {
        return Err(parse_error(
            manifest_path,
            "`[[bin]]` must be an array of TOML tables",
        ));
    };

    let mut parsed = Vec::with_capacity(bins.len());
    for bin in bins {
        let Some(bin) = bin.as_table() else {
            return Err(parse_error(
                manifest_path,
                "`[[bin]]` entries must be TOML tables",
            ));
        };
        let path = parse_declared_target_path_field(bin, manifest_path, "`[[bin]]`")?;
        parsed.push(BinaryTargetManifest { path });
    }
    Ok(parsed)
}

fn parse_declared_target_path_field(
    table: &toml::Table,
    manifest_path: &Path,
    table_name: &str,
) -> Result<String, ProjectError> {
    if table.keys().any(|key| key != "path") {
        return Err(parse_error(
            manifest_path,
            format!("{table_name} currently only supports `path = \"src/...\"`"),
        ));
    }

    let Some(path) = table.get("path") else {
        return Err(parse_error(
            manifest_path,
            format!("{table_name}.path must be present"),
        ));
    };
    let Some(path) = path.as_str() else {
        return Err(parse_error(
            manifest_path,
            format!("{table_name}.path must be a string"),
        ));
    };
    if path.trim().is_empty() {
        return Err(parse_error(
            manifest_path,
            format!("{table_name}.path must not be empty"),
        ));
    }

    Ok(path.to_owned())
}

fn parse_references(
    root: &toml::Table,
    manifest_path: &Path,
) -> Result<ReferencesManifest, ProjectError> {
    let mut packages = parse_legacy_reference_paths(root, manifest_path)?;
    packages.extend(parse_dependency_paths(root, manifest_path)?);
    packages = dedup_manifest_paths(packages);
    Ok(ReferencesManifest { packages })
}

fn parse_legacy_reference_paths(
    root: &toml::Table,
    manifest_path: &Path,
) -> Result<Vec<String>, ProjectError> {
    let Some(references) = root.get("references") else {
        return Ok(Vec::new());
    };
    let Some(references) = references.as_table() else {
        return Err(parse_error(
            manifest_path,
            "`[references]` must be a TOML table",
        ));
    };
    let packages = parse_string_array(
        references.get("packages"),
        "`[references].packages`",
        manifest_path,
    )?
    .unwrap_or_default();
    Ok(packages)
}

fn parse_dependency_paths(
    root: &toml::Table,
    manifest_path: &Path,
) -> Result<Vec<String>, ProjectError> {
    let Some(dependencies) = root.get("dependencies") else {
        return Ok(Vec::new());
    };
    let Some(dependencies) = dependencies.as_table() else {
        return Err(parse_error(
            manifest_path,
            "`[dependencies]` must be a TOML table",
        ));
    };

    let mut packages = Vec::with_capacity(dependencies.len());
    for (dependency_name, value) in dependencies {
        let field_name = format!("`[dependencies].{dependency_name}`");
        let path = parse_dependency_path_value(value, manifest_path, &field_name)?;
        packages.push(path);
    }
    Ok(packages)
}

fn parse_dependency_path_value(
    value: &Value,
    manifest_path: &Path,
    field_name: &str,
) -> Result<String, ProjectError> {
    if let Some(path) = value.as_str() {
        return Ok(path.to_owned());
    }

    let Some(table) = value.as_table() else {
        return Err(parse_error(
            manifest_path,
            format!(
                "{field_name} currently only supports local path dependencies written as a string or `{{ path = \"...\" }}`"
            ),
        ));
    };

    if table.keys().any(|key| key != "path") {
        return Err(parse_error(
            manifest_path,
            format!(
                "{field_name} currently only supports local path dependencies written as a string or `{{ path = \"...\" }}`"
            ),
        ));
    }

    let Some(path) = table.get("path") else {
        return Err(parse_error(
            manifest_path,
            format!(
                "{field_name} currently only supports local path dependencies written as a string or `{{ path = \"...\" }}`"
            ),
        ));
    };
    let Some(path) = path.as_str() else {
        return Err(parse_error(
            manifest_path,
            format!("{field_name}.path must be a string"),
        ));
    };
    Ok(path.to_owned())
}

fn dedup_manifest_paths(paths: Vec<String>) -> Vec<String> {
    let mut unique = Vec::with_capacity(paths.len());
    for path in paths {
        if !unique.contains(&path) {
            unique.push(path);
        }
    }
    unique
}

fn parse_string_array(
    value: Option<&Value>,
    field_name: &str,
    manifest_path: &Path,
) -> Result<Option<Vec<String>>, ProjectError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let Some(items) = value.as_array() else {
        return Err(parse_error(
            manifest_path,
            format!("{field_name} must be an array of strings"),
        ));
    };

    let mut values = Vec::with_capacity(items.len());
    for item in items {
        let Some(item) = item.as_str() else {
            return Err(parse_error(
                manifest_path,
                format!("{field_name} must be an array of strings"),
            ));
        };
        values.push(item.to_owned());
    }
    Ok(Some(values))
}
