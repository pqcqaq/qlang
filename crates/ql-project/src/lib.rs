//! Project manifests, build targets, interface artifacts, and the lockfile.
//!
//! The public surface of this crate is exactly what is re-exported here. `mod`
//! declarations stay private and every submodule contributes an explicit list.

mod edit;
mod error;
mod graph;
mod interface;
mod interface_visibility;
mod lock;
mod manifest;
mod paths;
mod render;
mod status;
mod targets;

pub use edit::{
    render_manifest_with_added_binary_target, render_manifest_with_added_local_dependency,
    render_manifest_with_removed_local_dependency,
};
pub use error::{InterfaceError, ProjectError};
pub use graph::{
    render_project_graph, render_project_graph_resolved, render_project_graph_resolved_json,
};
pub use interface::{load_interface_artifact, load_reference_manifests};
pub use interface_visibility::module_interface_violations;
pub use lock::{project_lockfile_path, render_project_lockfile};
pub use manifest::{
    BinaryTargetManifest, BuildTarget, BuildTargetKind, InterfaceArtifact, InterfaceModule,
    LibraryTargetManifest, ManifestBuildProfile, PROJECT_LOCKFILE_NAME, PackageManifest,
    PackagePreprocessConfig, ProfileManifest, ProjectManifest, ReferencesManifest,
    WorkspaceBuildTargets, WorkspaceManifest, load_package_preprocess_config,
    load_project_manifest,
};
pub use paths::{
    collect_package_sources, default_interface_path, manifest_dir, package_name,
    package_source_root,
};
pub use render::render_module_interface;
pub use status::{
    InterfaceArtifactStaleReason, InterfaceArtifactStatus, interface_artifact_stale_reasons,
    interface_artifact_status, interface_artifact_status_detail,
};
pub use targets::{discover_package_build_targets, discover_workspace_build_targets};
