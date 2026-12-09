use std::path::{Path, PathBuf};

use ql_driver::{BuildProfile, Platform};

use crate::cli_build_profile::{parse_cli_build_profile, set_cli_build_profile};
use crate::project_targets::{
    ProjectTargetSelector, list_runnable_targets_path, parse_project_target_selector_option,
};
use crate::run_pipeline::run_path;

pub(crate) fn run_cli_path(args: &mut impl Iterator<Item = String>) -> Result<(), u8> {
    let options = parse_run_args(args)?;
    // `--stdlib=next` / `QLANG_STDLIB=next` 迁移期开关；默认仍用旧 `stdlib/`。
    crate::cli_stdlib::apply_stdlib_env("`ql run`")?;
    crate::cli_stdlib::validate_selected_stdlib("`ql run`")?;
    crate::cli_link_inputs::set_link_inputs(options.link_inputs.clone());

    if options.list {
        return list_runnable_targets_path(
            Path::new(&options.path),
            &options.selector,
            options.json,
        );
    }
    run_path(
        Path::new(&options.path),
        options.profile,
        options.profile_overridden,
        &options.selector,
        &options.program_args,
        options.json,
        options.keep_codegen,
    )
}

struct RunCliOptions {
    path: String,
    profile: BuildProfile,
    profile_overridden: bool,
    selector: ProjectTargetSelector,
    program_args: Vec<String>,
    json: bool,
    list: bool,
    keep_codegen: bool,
    link_inputs: Vec<PathBuf>,
}

fn parse_run_args(args: &mut impl Iterator<Item = String>) -> Result<RunCliOptions, u8> {
    let remaining = args.collect::<Vec<_>>();
    let mut path = None;
    let mut profile_override = None;
    let mut selector = ProjectTargetSelector::default();
    let mut program_args = Vec::new();
    let mut json = false;
    let mut list = false;
    let mut keep_codegen = false;
    let mut link_inputs = Vec::new();
    let mut passthrough = false;
    let mut index = 0;

    while index < remaining.len() {
        let argument = &remaining[index];
        if passthrough {
            program_args.push(argument.clone());
            index += 1;
            continue;
        }

        if parse_project_target_selector_option("`ql run`", &remaining, &mut index, &mut selector)?
        {
            index += 1;
            continue;
        }

        match argument.as_str() {
            "--" => {
                passthrough = true;
            }
            "--json" => {
                json = true;
            }
            "--list" => {
                list = true;
            }
            "--platform" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!("error: `ql run --platform` expects a platform name");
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
                        "error: `ql run` cannot run a cross-target executable on the host: platform `{value}`"
                    );
                    return Err(1);
                }
            }
            "--link-input" => {
                crate::cli_link_inputs::parse_link_input_option(
                    "`ql run`",
                    &remaining,
                    &mut index,
                    &mut link_inputs,
                )?;
            }
            "--keep-codegen" => {
                keep_codegen = true;
            }
            "--release" => {
                set_cli_build_profile("`ql run`", &mut profile_override, BuildProfile::Release)?;
            }
            "--profile" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!("error: `ql run --profile` expects `debug` or `release`");
                    return Err(1);
                };
                let parsed = parse_cli_build_profile("`ql run`", value)?;
                set_cli_build_profile("`ql run`", &mut profile_override, parsed)?;
            }
            "--stdlib" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!("error: `ql run --stdlib` expects `next`");
                    return Err(1);
                };
                crate::cli_stdlib::set_cli_stdlib_value("`ql run`", value)?;
            }
            other if other.starts_with("--stdlib=") => {
                crate::cli_stdlib::set_cli_stdlib_value("`ql run`", &other["--stdlib=".len()..])?;
            }
            other if other.starts_with('-') => {
                eprintln!("error: unknown `ql run` option `{other}`");
                return Err(1);
            }
            other => {
                if path.is_some() {
                    eprintln!("error: unknown `ql run` argument `{other}`");
                    eprintln!(
                        "hint: use `ql run <file-or-dir> -- <args...>` to pass arguments to the built executable"
                    );
                    return Err(1);
                }
                path = Some(other.to_owned());
            }
        }

        index += 1;
    }

    let Some(path) = path else {
        eprintln!("error: `ql run` expects a file or directory path");
        return Err(1);
    };

    let profile_overridden = profile_override.is_some();
    Ok(RunCliOptions {
        path,
        profile: profile_override.unwrap_or_default(),
        profile_overridden,
        selector,
        program_args,
        json,
        list,
        keep_codegen,
        link_inputs,
    })
}

#[cfg(test)]
#[path = "run_command_tests.rs"]
mod tests;
