use std::collections::BTreeSet;

use ql_project::{ProjectError, ProjectManifest, load_project_manifest};

use crate::cli_utils::normalize_path;
use crate::project_manifest_paths::reference_manifest_path;

/// Loads every manifest reachable from `manifest` through `references`, nearest
/// first.
///
/// The bridge forwards a type declaration into the consumer whenever a bridged
/// signature names it. A dependency may name a type it imported from its own
/// dependency instead of one it declares, so the declaration can live one package
/// further out than the direct references. Walking the whole reference closure
/// keeps that lookup independent of how many edges separate the two packages.
pub(crate) fn load_reference_manifest_closure(
    manifest: &ProjectManifest,
) -> Result<Vec<ProjectManifest>, ProjectError> {
    let mut closure = Vec::new();
    let mut visited = BTreeSet::new();
    visited.insert(normalize_path(&manifest.manifest_path));

    let mut pending = reference_manifests(manifest)?;
    while !pending.is_empty() {
        let mut next = Vec::new();
        for dependency in pending {
            if !visited.insert(normalize_path(&dependency.manifest_path)) {
                continue;
            }
            next.extend(reference_manifests(&dependency)?);
            closure.push(dependency);
        }
        pending = next;
    }

    Ok(closure)
}

fn reference_manifests(manifest: &ProjectManifest) -> Result<Vec<ProjectManifest>, ProjectError> {
    manifest
        .references
        .packages
        .iter()
        .map(|reference| load_project_manifest(&reference_manifest_path(manifest, reference)))
        .collect()
}
