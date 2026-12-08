use std::fs;
use std::path::{Path, PathBuf};

use crate::check_files_context::{CheckFilePackageContext, CheckFilePackageContexts};
use crate::check_json_report::CheckJsonReport;
use crate::check_reporting::report_check_package_selector_requires_workspace_context;
use crate::cli_analysis::analyze_source;
use crate::cli_diagnostics::print_diagnostics;
use crate::cli_scan::{ScanOptions, collect_ql_files_with_options};
use crate::project_targets::{
    ProjectCheckCommandScope, resolve_project_check_command_scope,
    resolve_project_named_check_package_manifest,
};

mod project;

use project::{CheckProjectPathOutcome, check_project_path};

pub(crate) fn check_cli_path(args: impl Iterator<Item = String>) -> Result<(), u8> {
    let options = parse_check_args(args)?;
    check_path(
        Path::new(&options.path),
        options.sync_interfaces,
        options.json,
        options.package_name.as_deref(),
        options.include_ui_negatives,
    )
}

struct CheckCliOptions {
    path: String,
    sync_interfaces: bool,
    json: bool,
    package_name: Option<String>,
    include_ui_negatives: bool,
}

fn parse_check_args(args: impl Iterator<Item = String>) -> Result<CheckCliOptions, u8> {
    let remaining = args.collect::<Vec<_>>();
    let mut path = None;
    let mut sync_interfaces = false;
    let mut json = false;
    let mut package_name = None;
    let mut include_ui_negatives = false;
    let mut index = 0;

    while index < remaining.len() {
        match remaining[index].as_str() {
            "--sync-interfaces" => {
                sync_interfaces = true;
            }
            "--json" => {
                json = true;
            }
            "--include-ui-negatives" => {
                include_ui_negatives = true;
            }
            "--package" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!("error: `ql check --package` expects a package name");
                    return Err(1);
                };
                if package_name.is_some() {
                    eprintln!("error: `ql check` received multiple `--package` selectors");
                    return Err(1);
                }
                package_name = Some(value.to_owned());
            }
            other if other.starts_with('-') => {
                eprintln!("error: unknown `ql check` option `{other}`");
                return Err(1);
            }
            other => {
                if path.is_some() {
                    eprintln!("error: unknown `ql check` argument `{other}`");
                    return Err(1);
                }
                path = Some(other.to_owned());
            }
        }

        index += 1;
    }

    let Some(path) = path else {
        eprintln!("error: `ql check` expects a file or directory path");
        return Err(1);
    };

    Ok(CheckCliOptions {
        path,
        sync_interfaces,
        json,
        package_name,
        include_ui_negatives,
    })
}

fn check_path(
    path: &Path,
    sync_interfaces: bool,
    json: bool,
    package_name: Option<&str>,
    include_ui_negatives: bool,
) -> Result<(), u8> {
    let command_scope = resolve_project_check_command_scope(path);
    match command_scope {
        ProjectCheckCommandScope::Project {
            request_root_manifest_path,
        } => {
            let manifest_request_path = resolve_check_request_manifest_path(
                path,
                request_root_manifest_path.as_deref(),
                package_name,
            );
            let manifest_request_path = manifest_request_path.as_deref().unwrap_or(path);
            match check_project_path(
                path,
                manifest_request_path,
                sync_interfaces,
                json,
                package_name,
            )? {
                CheckProjectPathOutcome::Checked => Ok(()),
                CheckProjectPathOutcome::FallbackToFiles => {
                    check_files_path(path, sync_interfaces, json, include_ui_negatives)
                }
            }
        }
        ProjectCheckCommandScope::DirectSource => {
            if let Some(package_name) = package_name {
                report_check_package_selector_requires_workspace_context(package_name);
                return Err(1);
            }
            check_files_path(path, sync_interfaces, json, include_ui_negatives)
        }
    }
}

/// The manifest `check_project_path` should resolve its target set from.
///
/// `ql check <workspace>` analyses every member, but `ql check <member>` must
/// analyse only that member — the same rule `ql build` and `ql test` follow. The
/// project check scope resolves a member path up to its enclosing workspace
/// manifest so that workspace-wide checks work; a named package manifest replaces
/// that widened root, exactly as `ql test` does via
/// `resolve_project_named_package_manifest`. A `--package` selector is a workspace
/// selector, so it keeps the widened root.
fn resolve_check_request_manifest_path(
    path: &Path,
    request_root_manifest_path: Option<&Path>,
    package_name: Option<&str>,
) -> Option<PathBuf> {
    if package_name.is_some() {
        return request_root_manifest_path.map(Path::to_path_buf);
    }

    resolve_project_named_check_package_manifest(path)
        .or_else(|| request_root_manifest_path.map(Path::to_path_buf))
}

fn check_files_path(
    path: &Path,
    sync_interfaces: bool,
    json: bool,
    include_ui_negatives: bool,
) -> Result<(), u8> {
    // File-mode checks skip `tests/ui` negative fixtures by default: they are
    // intentional compiler errors, so including them would widen the check
    // baseline with failures that no source change can fix.
    let scan_options = ScanOptions {
        skip_ui_negatives: !include_ui_negatives,
    };
    let files = collect_ql_files_with_options(path, scan_options).map_err(|error| {
        eprintln!("error: {error}");
        1
    })?;

    if files.is_empty() {
        eprintln!("error: no `.ql` files found under `{}`", path.display());
        return Err(1);
    }

    let mut has_errors = false;
    let mut json_report = json.then(|| CheckJsonReport::new("files", sync_interfaces, None));
    let mut package_contexts = CheckFilePackageContexts::default();

    for file in files {
        let source = match fs::read_to_string(&file) {
            Ok(source) => source,
            Err(error) => {
                has_errors = true;
                let message = format!("failed to read `{}`: {error}", file.display());
                if let Some(report) = json_report.as_mut() {
                    report.record_unreadable_file(&file, &message);
                } else {
                    eprintln!("error: {message}");
                }
                continue;
            }
        };

        let diagnostics = check_file_in_package_context(&mut package_contexts, &file, &source);
        match diagnostics {
            None => {
                if let Some(report) = json_report.as_mut() {
                    report.record_checked_file(&file);
                } else {
                    println!("ok: {}", file.display());
                }
            }
            Some(diagnostics) => {
                has_errors = true;
                if let Some(report) = json_report.as_mut() {
                    report.record_source_diagnostics(&file, &source, &diagnostics, None);
                } else {
                    print_diagnostics(&file, &source, &diagnostics);
                }
            }
        }
    }

    if let Some(report) = json_report {
        print!("{}", report.into_json());
    }

    if has_errors { Err(1) } else { Ok(()) }
}

/// Check one file: `None` when it is clean, its diagnostics otherwise.
///
/// A file that belongs to a package is analyzed on the bridge-injected copy of
/// its source and accepted when that copy is clean — the same trade the package
/// check makes (§ `cli_analysis::analyze_package_behind_panic_boundary`). A
/// file with no package above it, and a negative fixture, keep the plain
/// analysis they always had, and so does a package file the bridge does not
/// rescue: it reports the plain diagnostics, on the plain spans, exactly as
/// before.
fn check_file_in_package_context(
    package_contexts: &mut CheckFilePackageContexts,
    file: &Path,
    source: &str,
) -> Option<Vec<ql_diagnostics::Diagnostic>> {
    let plain = analyze_source(source);
    if plain.is_ok() {
        return None;
    }

    if let Some(context) = package_contexts.context_for(file)
        && bridged_analysis_is_clean(&context, file, source)
    {
        return None;
    }

    plain.err()
}

fn bridged_analysis_is_clean(context: &CheckFilePackageContext, file: &Path, source: &str) -> bool {
    let Some(bridged) = context.bridged_source(file, source) else {
        return false;
    };
    if bridged == source {
        return false;
    }

    analyze_source(&bridged).is_ok()
}

#[cfg(test)]
#[path = "check_command_tests.rs"]
mod tests;
