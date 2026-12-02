use std::path::{Path, PathBuf};

use ql_driver::BuildOptions;

use crate::project_targets::{
    ProjectCommandScope, resolve_project_named_package_manifest,
    resolve_project_workspace_member_command_request_root,
};
use crate::test_command::TestCommandOptions;
use crate::test_reporting::TestTarget;

mod direct;
mod filters;
#[cfg(test)]
#[path = "test_discovery/filters_tests.rs"]
mod filters_tests;
mod listing;
#[cfg(test)]
#[path = "test_discovery/listing_tests.rs"]
mod listing_tests;
mod member_targets;
#[cfg(test)]
#[path = "test_discovery/member_targets_tests.rs"]
mod member_targets_tests;
mod members;
mod named_member;
mod no_match;
mod no_match_messages;
#[cfg(test)]
#[path = "test_discovery/no_match_messages_tests.rs"]
mod no_match_messages_tests;
mod package_selector;
mod package_selector_messages;
#[cfg(test)]
#[path = "test_discovery/package_selector_messages_tests.rs"]
mod package_selector_messages_tests;
mod paths;
#[cfg(test)]
#[path = "test_discovery/paths_tests.rs"]
mod paths_tests;
mod project;
mod project_error_messages;
#[cfg(test)]
#[path = "test_discovery/project_error_messages_tests.rs"]
mod project_error_messages_tests;
mod project_errors;
mod selected_member;
mod selected_package;
mod selected_workspace;
mod selection;
mod targets;
mod test_files;
#[cfg(test)]
#[path = "test_discovery/test_files_tests.rs"]
mod test_files_tests;
mod ui;
#[cfg(test)]
#[path = "test_discovery/ui_tests.rs"]
mod ui_tests;
mod workspace_selector;
#[cfg(test)]
#[path = "test_discovery/workspace_selector_tests.rs"]
mod workspace_selector_tests;

use direct::discover_direct_test_targets;
pub(crate) use filters::{filter_test_targets, select_test_targets_by_path};
pub(crate) use listing::list_test_targets;
pub(crate) use no_match::{
    report_no_matching_test_target, report_no_matching_tests, report_no_tests_discovered,
};
pub(crate) use no_match_messages::{
    test_no_matching_filter_message, test_no_matching_target_message, test_no_tests_message,
};
use project::discover_project_test_targets;

/// The tests a `ql test` invocation discovered, together with the project the
/// targets came from.
pub(crate) struct DiscoveredTestTargets {
    pub(crate) targets: Vec<TestTarget>,
    /// The manifest a project-scoped invocation was resolved against; the build
    /// preparation step loads the workspace members from here. `None` means "the
    /// path argument itself".
    pub(crate) project_request_root_manifest_path: Option<PathBuf>,
}

pub(crate) fn discover_test_targets(
    path: &Path,
    options: &BuildOptions,
    command_options: &TestCommandOptions,
    command_scope: &ProjectCommandScope,
) -> Result<DiscoveredTestTargets, u8> {
    match command_scope {
        ProjectCommandScope::Project => {
            let request_root = resolve_project_workspace_member_command_request_root(path);
            let project_path = request_root.clone().unwrap_or_else(|| path.to_path_buf());
            // A package path names one member; a workspace path names all of them.
            let named_member_manifest_path = resolve_project_named_package_manifest(path);
            let targets = discover_project_test_targets(
                path,
                &project_path,
                named_member_manifest_path.as_deref(),
                options,
                command_options,
            )?;
            Ok(DiscoveredTestTargets {
                targets,
                project_request_root_manifest_path: named_member_manifest_path
                    .map(Some)
                    .unwrap_or(request_root),
            })
        }
        ProjectCommandScope::ProjectTestFile(request) => {
            let discovered = discover_project_test_targets(
                path,
                &request.request_root_manifest_path,
                None,
                options,
                command_options,
            )?;
            Ok(DiscoveredTestTargets {
                targets: select_test_targets_by_path(discovered, &request.display_path, None),
                project_request_root_manifest_path: Some(
                    request.request_root_manifest_path.clone(),
                ),
            })
        }
        ProjectCommandScope::ProjectBuildTarget(_) | ProjectCommandScope::DirectSource => {
            Ok(DiscoveredTestTargets {
                targets: discover_direct_test_targets(path, options, command_options)?,
                project_request_root_manifest_path: None,
            })
        }
    }
}
