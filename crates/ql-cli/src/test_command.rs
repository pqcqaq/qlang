use std::path::{Path, PathBuf};

use ql_driver::{BuildProfile, Platform};

use crate::cli_build_profile::{parse_cli_build_profile, set_cli_build_profile};
use crate::cli_utils::normalize_path;
use crate::project_targets::resolve_project_command_scope;
use crate::test_discovery::{
    discover_test_targets, filter_test_targets, list_test_targets, report_no_matching_test_target,
    report_no_matching_tests, report_no_tests_discovered, select_test_targets_by_path,
    test_no_matching_filter_message, test_no_matching_target_message, test_no_tests_message,
};
use crate::test_pipeline::{execute_test_targets, test_build_options};
use crate::test_reporting::{render_test_json_report, render_test_json_selection_failure_report};

#[derive(Clone, Debug, Default)]
pub(crate) struct TestCommandOptions {
    pub(crate) profile: BuildProfile,
    pub(crate) profile_overridden: bool,
    pub(crate) list_only: bool,
    pub(crate) json: bool,
    pub(crate) filter: Option<String>,
    pub(crate) package_name: Option<String>,
    pub(crate) target_path: Option<String>,
    pub(crate) keep_codegen: bool,
    pub(crate) link_args: Vec<String>,
}

pub(crate) fn test_cli_path(args: &mut impl Iterator<Item = String>) -> Result<(), u8> {
    let options = parse_test_args(args)?;
    // `--stdlib=next` / `QLANG_STDLIB=next` 迁移期开关；默认仍用旧 `stdlib/`。
    crate::cli_stdlib::apply_stdlib_env("`ql test`")?;
    crate::cli_stdlib::validate_selected_stdlib("`ql test`")?;
    crate::cli_link_inputs::set_link_inputs(options.link_inputs.clone());
    test_path(Path::new(&options.path), &options.command_options)
}

fn test_path(path: &Path, command_options: &TestCommandOptions) -> Result<(), u8> {
    let mut build_options =
        test_build_options(command_options.profile, command_options.keep_codegen);
    // `--link-arg` is accepted by `ql test` exactly as by `ql build`: the
    // arguments are forwarded verbatim to the host linker used for the test
    // executables, and the same options object drives project test builds.
    build_options
        .toolchain
        .link_args
        .extend(command_options.link_args.iter().cloned());
    let command_scope = resolve_project_command_scope(path);
    let discovered = discover_test_targets(path, &build_options, command_options, &command_scope)?;
    let project_request_root = discovered.project_request_root_manifest_path.clone();
    let discovered_targets = discovered.targets;
    let discovered_total = discovered_targets.len();

    if discovered_targets.is_empty() {
        if command_options.json {
            print!(
                "{}",
                render_test_json_selection_failure_report(
                    path,
                    command_options,
                    "no-tests",
                    discovered_total,
                    "test-discovery",
                    test_no_tests_message(path, command_options.package_name.as_deref()),
                    command_options
                        .package_name
                        .as_deref()
                        .map(|package_name| format!("package `{package_name}`")),
                )
            );
        } else {
            report_no_tests_discovered(path, command_options.package_name.as_deref());
        }
        return Err(1);
    }

    let targets = if let Some(target_path) = command_options.target_path.as_deref() {
        let selected = select_test_targets_by_path(
            discovered_targets,
            target_path,
            command_options.package_name.as_deref(),
        );
        if selected.is_empty() {
            if command_options.json {
                print!(
                    "{}",
                    render_test_json_selection_failure_report(
                        path,
                        command_options,
                        "no-match",
                        discovered_total,
                        "target-selection",
                        test_no_matching_target_message(
                            path,
                            target_path,
                            command_options.package_name.as_deref(),
                        ),
                        Some(format!("target `{target_path}`")),
                    )
                );
            } else {
                report_no_matching_test_target(
                    path,
                    target_path,
                    command_options.package_name.as_deref(),
                );
            }
            return Err(1);
        }
        selected
    } else {
        discovered_targets
    };

    let targets = filter_test_targets(targets, command_options.filter.as_deref());
    if targets.is_empty() {
        if command_options.json {
            print!(
                "{}",
                render_test_json_selection_failure_report(
                    path,
                    command_options,
                    "no-match",
                    discovered_total,
                    "filter-selection",
                    test_no_matching_filter_message(
                        path,
                        command_options.filter.as_deref().unwrap_or_default(),
                        command_options.package_name.as_deref(),
                    ),
                    command_options
                        .filter
                        .as_deref()
                        .map(|filter| format!("filter `{filter}`")),
                )
            );
        } else {
            report_no_matching_tests(
                path,
                command_options.filter.as_deref().unwrap_or_default(),
                command_options.package_name.as_deref(),
            );
        }
        return Err(1);
    }

    if command_options.list_only {
        if command_options.json {
            print!(
                "{}",
                render_test_json_report(
                    path,
                    command_options,
                    "listed",
                    discovered_total,
                    &targets,
                    None,
                )
            );
        } else {
            list_test_targets(&targets);
        }
        return Ok(());
    }

    let execution_report = execute_test_targets(
        path,
        project_request_root.as_deref(),
        &targets,
        command_options.json,
        &build_options,
        command_options.profile_overridden,
    )?;
    if command_options.json {
        print!(
            "{}",
            render_test_json_report(
                path,
                command_options,
                execution_report.status(),
                discovered_total,
                &targets,
                Some(&execution_report),
            )
        );
    }

    if execution_report.is_success() {
        Ok(())
    } else {
        Err(1)
    }
}

struct TestCliOptions {
    path: String,
    command_options: TestCommandOptions,
    link_inputs: Vec<PathBuf>,
}

fn parse_test_args(args: &mut impl Iterator<Item = String>) -> Result<TestCliOptions, u8> {
    let remaining = args.collect::<Vec<_>>();
    let mut path = None;
    let mut command_options = TestCommandOptions::default();
    let mut profile_override = None;
    let mut link_inputs = Vec::new();
    let mut index = 0;

    while index < remaining.len() {
        match remaining[index].as_str() {
            "--release" => {
                set_cli_build_profile("`ql test`", &mut profile_override, BuildProfile::Release)?;
            }
            "--profile" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!("error: `ql test --profile` expects `debug` or `release`");
                    return Err(1);
                };
                let parsed = parse_cli_build_profile("`ql test`", value)?;
                set_cli_build_profile("`ql test`", &mut profile_override, parsed)?;
            }
            "--package" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!("error: `ql test --package` expects a package name");
                    return Err(1);
                };
                if command_options.package_name.is_some() {
                    eprintln!("error: `ql test` received multiple `--package` selectors");
                    return Err(1);
                }
                command_options.package_name = Some(value.to_owned());
            }
            "--list" => {
                command_options.list_only = true;
            }
            "--platform" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!("error: `ql test --platform` expects a platform name");
                    return Err(1);
                };
                let Some(platform) = Platform::from_name(value) else {
                    eprintln!(
                        "error: unknown platform `{value}`; known platforms: {}",
                        Platform::known_names().join(", ")
                    );
                    return Err(1);
                };
                if platform != Platform::host() {
                    // 交叉目标产物无法在宿主机上直接执行；runner 留给后续切片。
                    eprintln!(
                        "error: `ql test` cannot run a cross-target executable on the host: platform `{value}`"
                    );
                    return Err(1);
                }
            }
            "--json" => {
                command_options.json = true;
            }
            "--link-arg" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!("error: `ql test --link-arg` expects one linker argument");
                    return Err(1);
                };
                command_options.link_args.push(value.clone());
            }
            other if other.starts_with("--link-arg=") => {
                command_options
                    .link_args
                    .push(other["--link-arg=".len()..].to_owned());
            }
            "--link-input" => {
                crate::cli_link_inputs::parse_link_input_option(
                    "`ql test`",
                    &remaining,
                    &mut index,
                    &mut link_inputs,
                )?;
            }
            "--filter" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!("error: `ql test --filter` expects a substring");
                    return Err(1);
                };
                command_options.filter = Some(value.to_owned());
            }
            "--target" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!("error: `ql test --target` expects a test path");
                    return Err(1);
                };
                if command_options.target_path.is_some() {
                    eprintln!("error: `ql test` received multiple `--target` selectors");
                    return Err(1);
                }
                command_options.target_path = Some(normalize_path(Path::new(value)));
            }
            "--keep-codegen" => {
                command_options.keep_codegen = true;
            }
            "--stdlib" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!("error: `ql test --stdlib` expects `next`");
                    return Err(1);
                };
                crate::cli_stdlib::set_cli_stdlib_value("`ql test`", value)?;
            }
            other if other.starts_with("--stdlib=") => {
                crate::cli_stdlib::set_cli_stdlib_value("`ql test`", &other["--stdlib=".len()..])?;
            }
            other if other.starts_with('-') => {
                eprintln!("error: unknown `ql test` option `{other}`");
                return Err(1);
            }
            other => {
                if path.is_some() {
                    eprintln!("error: unknown `ql test` argument `{other}`");
                    return Err(1);
                }
                path = Some(other.to_owned());
            }
        }

        index += 1;
    }

    let Some(path) = path else {
        eprintln!("error: `ql test` expects a file or directory path");
        return Err(1);
    };

    command_options.profile = profile_override.unwrap_or_default();
    command_options.profile_overridden = profile_override.is_some();

    Ok(TestCliOptions {
        path,
        command_options,
        link_inputs,
    })
}

#[cfg(test)]
#[path = "test_command_tests.rs"]
mod tests;
