//! Package context for `ql check <dir>` in file mode.
//!
//! A directory check that is not itself a package (the repository root, a plain
//! folder of `.ql` files) walks every file and used to analyze each one on its
//! own. A file's own analysis resolves no dependency declaration and sees no
//! `extend <builtin>` method a package attaches to a builtin receiver type, so
//! a perfectly good file inside a package reported `unknown member` here while
//! `ql check <package>` accepted it.
//!
//! File mode therefore gives each file the context of the package it belongs to:
//! the nearest ancestor `qlang.toml`, the same direct-dependency bridge
//! `ql build` and the package check use, and — for a file under the package's
//! own `tests/` — the package-under-test bridge `ql test` uses, because that
//! module calls the package's own `extend` methods.
//!
//! Negative fixtures stay exactly as they were. `tests/ui/` and
//! `tests/codegen/fail/` files are *supposed* to fail; bridging them would
//! let a fixture pass for the wrong reason, so they are analyzed plain.
//!
//! The context is per package, not per file: the manifest, the workspace
//! member list and the package-under-test bridge inputs are loaded once and
//! shared by every file of that package.

use std::cell::OnceCell;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use ql_project::{
    ProjectManifest, WorkspaceBuildTargets, discover_workspace_build_targets, load_project_manifest,
};

use crate::bridge_system_call::{BridgeInstallEdition, BridgeInstallSite};
use crate::build_source_rewrites::render_local_generic_function_specializations;
use crate::dependency_bridge_direct::QuietBridgeSink;
use crate::dependency_bridge_package_under_test::render_package_under_test_bridge_items;

/// Label the bridge renderers report under when they have to report. File-mode
/// checking never asks them to: it only asks whether the bridge clears the
/// errors, so a dependency missing its interface stays the plain-analysis error
/// it always was instead of turning into a second, differently worded one.
const CHECK_FILES_COMMAND_LABEL: &str = "check";

/// One package a directory check found files for.
pub(crate) struct CheckFilePackageContext {
    manifest: ProjectManifest,
    package_tests_root: PathBuf,
    workspace_members: OnceCell<Option<Vec<WorkspaceBuildTargets>>>,
}

impl CheckFilePackageContext {
    fn new(manifest: ProjectManifest) -> Self {
        let package_root = manifest
            .manifest_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        Self {
            package_tests_root: package_root.join("tests"),
            manifest,
            workspace_members: OnceCell::new(),
        }
    }

    /// The copy of `source` that carries the declarations a file of this package
    /// needs, or `None` when it needs none.
    ///
    /// `file` decides between the two bridges: a package's own `tests/` module
    /// calls the package's own `extend` methods, so it needs the
    /// package-under-test bridge on top of the dependency bridge every file of
    /// the package gets.
    pub(crate) fn bridged_source(&self, file: &Path, source: &str) -> Option<String> {
        let sink = QuietBridgeSink;
        let mut items = BridgeInstallSite::new(
            &sink,
            BridgeInstallEdition::Quiet,
            &self.manifest.manifest_path,
            source,
        )
        .install()
        .ok()?;
        items.append_items(render_local_generic_function_specializations(source));

        if self.is_package_test_file(file)
            && let Some(members) = self.workspace_members()
        {
            let package_under_test = render_package_under_test_bridge_items(
                CHECK_FILES_COMMAND_LABEL,
                members,
                &self.manifest.manifest_path,
                source,
                false,
            )
            .ok()?;
            items.append_items(package_under_test);
        }

        items.into_source_override(source)
    }

    fn is_package_test_file(&self, file: &Path) -> bool {
        file.starts_with(&self.package_tests_root)
    }

    /// The workspace this package belongs to, loaded on first use, or `None`
    /// when its target list could not be discovered.
    fn workspace_members(&self) -> Option<&[WorkspaceBuildTargets]> {
        self.workspace_members
            .get_or_init(|| discover_workspace_build_targets(&self.manifest).ok())
            .as_deref()
    }
}

/// The package contexts one directory check resolved, keyed by a package's
/// `qlang.toml`, so a package's bridge inputs are loaded once however many of
/// its files the directory holds.
#[derive(Default)]
pub(crate) struct CheckFilePackageContexts {
    by_package: HashMap<PathBuf, Rc<CheckFilePackageContext>>,
}

impl CheckFilePackageContexts {
    /// The context `file` belongs to, or `None` when it has none: no
    /// `qlang.toml` above it, or a negative fixture — those report exactly
    /// what plain analysis reports.
    pub(crate) fn context_for(&mut self, file: &Path) -> Option<Rc<CheckFilePackageContext>> {
        if is_negative_fixture_file(file) {
            return None;
        }

        let manifest = load_project_manifest(file).ok()?;
        let package_key = manifest.manifest_path.clone();
        if let Some(cached) = self.by_package.get(&package_key) {
            return Some(Rc::clone(cached));
        }

        let context = Rc::new(CheckFilePackageContext::new(manifest));
        self.by_package.insert(package_key, Rc::clone(&context));
        Some(context)
    }
}

/// Whether `path` is a negative fixture, i.e. a file under `tests/ui/` or
/// `tests/codegen/fail/`. Those are supposed to fail; bridging them would let
/// them pass for the wrong reason.
pub(crate) fn is_negative_fixture_file(path: &Path) -> bool {
    let components = path
        .components()
        .filter_map(|component| match component {
            Component::Normal(segment) => segment.to_str(),
            _ => None,
        })
        .collect::<Vec<_>>();

    components
        .windows(2)
        .any(|window| window == ["tests", "ui"] || window == ["codegen", "fail"])
}

#[cfg(test)]
#[path = "check_files_context_tests.rs"]
mod tests;
