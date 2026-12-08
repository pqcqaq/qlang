//! Workspace members a `ql test` unit imports without them being declared
//! references of the package under test.
//!
//! `ql test` compiles a test file as a standalone executable whose dependency
//! bridge covers only the package under test plus that package's declared
//! reference closure. A test file may still import a sibling workspace package
//! the package under test does not reference: a test-only dependency cannot be
//! declared when it would close a reference cycle (a `std.string` test importing
//! `std.io` cannot make `std.string` reference `std.io`, since `std.io` already
//! references `std.string`).
//!
//! Such imports resolve in analysis but lower to imported values without a local
//! declaration, which the backend rejects with "imported value lowering ...
//! has no declaration in this module". These helpers expose the imported members
//! so the test-unit build can bridge them and link their libraries, without
//! widening the ordinary `ql build` bridge set (a normal build keeps the
//! declared-reference-only semantics and its diagnostics).

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use ql_ast::Module;
use ql_parser::parse_source;
use ql_project::WorkspaceBuildTargets;

use crate::build_plan::{
    resolve_project_build_plan_members, select_project_build_plan_root_members,
};
use crate::cli_utils::normalize_path;
use crate::test_reporting::{TestTarget, TestTargetKind};

/// Returns the workspace members imported by a test-unit source that are not
/// part of the package under test's declared reference closure.
pub(crate) fn test_unit_imported_dependency_members(
    workspace_members: &[WorkspaceBuildTargets],
    manifest_path: &Path,
    source: &str,
) -> Vec<WorkspaceBuildTargets> {
    let Ok(module) = parse_source(source) else {
        return Vec::new();
    };
    let package_under_test = normalize_path(manifest_path);
    let declared_members = declared_dependency_manifest_paths(workspace_members, manifest_path);
    workspace_members
        .iter()
        .filter(|member| {
            let member_manifest_path = normalize_path(&member.member_manifest_path);
            member_manifest_path != package_under_test
                && !declared_members.contains(&member_manifest_path)
        })
        .filter(|member| source_imports_package(&module, &member.package_name))
        .cloned()
        .collect()
}

/// Returns the union of [`test_unit_imported_dependency_members`] over a test
/// run's targets, deduplicated by manifest path.
pub(crate) fn test_target_imported_dependency_members(
    workspace_members: &[WorkspaceBuildTargets],
    targets: &[TestTarget],
) -> Vec<WorkspaceBuildTargets> {
    let mut members: Vec<WorkspaceBuildTargets> = Vec::new();
    let mut seen = BTreeSet::new();
    for target in targets {
        let TestTargetKind::Smoke {
            source_path,
            package_manifest_path: Some(manifest_path),
            ..
        } = &target.kind
        else {
            continue;
        };
        let Ok(source) = fs::read_to_string(source_path) else {
            continue;
        };
        for member in
            test_unit_imported_dependency_members(workspace_members, manifest_path, &source)
        {
            if seen.insert(normalize_path(&member.member_manifest_path)) {
                members.push(member);
            }
        }
    }
    members
}

fn declared_dependency_manifest_paths(
    workspace_members: &[WorkspaceBuildTargets],
    manifest_path: &Path,
) -> BTreeSet<String> {
    let selected_members =
        select_project_build_plan_root_members(workspace_members, &[manifest_path.to_path_buf()]);
    let Ok(build_plan) =
        resolve_project_build_plan_members(workspace_members, &selected_members, "`ql test`")
    else {
        return BTreeSet::new();
    };
    build_plan
        .iter()
        .map(|plan_member| normalize_path(&plan_member.member.member_manifest_path))
        .collect()
}

/// Whether the source imports anything from the package named `package_name`.
///
/// A plain `use std.memory.alloc_bytes` prefixes the package path and adds the
/// imported item; a `use std.option.Option.{is_some}` group prefixes the module
/// path directly and carries the items in the group.
fn source_imports_package(module: &Module, package_name: &str) -> bool {
    let package_segments: Vec<&str> = package_name.split('.').collect();
    module.uses.iter().any(|use_decl| {
        let prefix = &use_decl.prefix.segments;
        if prefix.len() < package_segments.len() {
            return false;
        }
        let package_prefix_matches = prefix
            .iter()
            .take(package_segments.len())
            .zip(&package_segments)
            .all(|(segment, expected)| segment.as_str() == *expected);
        package_prefix_matches
            && (prefix.len() > package_segments.len() || use_decl.group.is_some())
    })
}
