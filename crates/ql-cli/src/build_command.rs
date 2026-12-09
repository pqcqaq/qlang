use std::path::{Path, PathBuf};

use ql_driver::{
    BuildCHeaderOptions, BuildEmit, BuildFrontend, BuildOptions, BuildProfile, CHeaderSurface,
    Platform, ProgramInvocation,
};

use crate::build_pipeline::build_path;
use crate::cli_build_profile::{parse_cli_build_profile, set_cli_build_profile};
use crate::project_targets::{
    ProjectTargetSelector, list_build_targets_path, parse_project_target_selector_option,
};

pub(crate) fn build_cli_path(args: &mut impl Iterator<Item = String>) -> Result<(), u8> {
    let Some(path) = args.next() else {
        eprintln!("error: `ql build` expects a file or directory path");
        return Err(1);
    };

    let options = parse_build_args(args)?;
    // `--stdlib=next` / `QLANG_STDLIB=next` 是 M1–M5 迁移期的显式开关；校验在校验
    // 通过前不改变默认（旧 `stdlib/`）行为。
    crate::cli_stdlib::apply_stdlib_env("`ql build`")?;
    crate::cli_stdlib::validate_selected_stdlib("`ql build`")?;
    // `--link-input` 在命令入口统一登记，构建出口再合并进链接输入。
    crate::cli_link_inputs::set_link_inputs(options.link_inputs.clone());
    if options.list {
        return list_build_targets_path(Path::new(&path), &options.selector, options.json);
    }
    build_path(
        Path::new(&path),
        &options.build_options,
        &options.selector,
        options.emit_interface,
        options.emit_overridden,
        options.profile_overridden,
        options.json,
    )
}

struct BuildCliOptions {
    build_options: BuildOptions,
    selector: ProjectTargetSelector,
    emit_interface: bool,
    emit_overridden: bool,
    profile_overridden: bool,
    json: bool,
    list: bool,
    link_inputs: Vec<PathBuf>,
}

fn parse_build_args(args: &mut impl Iterator<Item = String>) -> Result<BuildCliOptions, u8> {
    let mut build_options = BuildOptions::default();
    let mut profile_override = None;
    let mut emit_overridden = false;
    let mut emit_interface = false;
    let mut json = false;
    let mut list = false;
    let mut link_inputs = Vec::new();
    let mut selector = ProjectTargetSelector::default();
    let remaining = args.collect::<Vec<_>>();
    let mut index = 0;

    while index < remaining.len() {
        if parse_project_target_selector_option(
            "`ql build`",
            &remaining,
            &mut index,
            &mut selector,
        )? {
            index += 1;
            continue;
        }

        match remaining[index].as_str() {
            "--emit" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!("error: `ql build --emit` expects a value");
                    return Err(1);
                };
                emit_overridden = true;
                match value.as_str() {
                    "llvm-ir" => build_options.emit = BuildEmit::LlvmIr,
                    "asm" => build_options.emit = BuildEmit::Assembly,
                    "obj" => build_options.emit = BuildEmit::Object,
                    "exe" => build_options.emit = BuildEmit::Executable,
                    "dylib" => build_options.emit = BuildEmit::DynamicLibrary,
                    "staticlib" => build_options.emit = BuildEmit::StaticLibrary,
                    other => {
                        eprintln!("error: unsupported build emit target `{other}`");
                        return Err(1);
                    }
                }
            }
            "--release" => {
                set_cli_build_profile("`ql build`", &mut profile_override, BuildProfile::Release)?;
            }
            "--profile" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!("error: `ql build --profile` expects `debug` or `release`");
                    return Err(1);
                };
                let parsed = parse_cli_build_profile("`ql build`", value)?;
                set_cli_build_profile("`ql build`", &mut profile_override, parsed)?;
            }
            "-o" | "--output" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!("error: `ql build --output` expects a file path");
                    return Err(1);
                };
                build_options.output = Some(PathBuf::from(value));
            }
            "--header" => {
                build_options
                    .c_header
                    .get_or_insert_with(BuildCHeaderOptions::default);
            }
            "--emit-interface" => {
                emit_interface = true;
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
                    eprintln!("error: `ql build --platform` expects a platform name");
                    return Err(1);
                };
                let Some(platform) = Platform::from_name(value) else {
                    eprintln!(
                        "error: unknown platform `{value}`; known platforms: {}",
                        Platform::known_names().join(", ")
                    );
                    return Err(1);
                };
                build_options.toolchain.platform = Some(platform);
            }
            "--linker-script" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!("error: `ql build --linker-script` expects a file path");
                    return Err(1);
                };
                build_options.toolchain.linker_script = Some(PathBuf::from(value));
            }
            "--link-arg" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!("error: `ql build --link-arg` expects one linker argument");
                    return Err(1);
                };
                build_options.toolchain.link_args.push(value.clone());
            }
            "--stack-size" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!("error: `ql build --stack-size` expects a byte count");
                    return Err(1);
                };
                build_options.toolchain.host_stack_bytes = Some(parse_stack_size(value)?);
            }
            "--ld-path" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!("error: `ql build --ld-path` expects a linker executable path");
                    return Err(1);
                };
                build_options.toolchain.linker = Some(ProgramInvocation::new(value));
            }
            other if other.starts_with("--platform=") => {
                let value = &other["--platform=".len()..];
                let Some(platform) = Platform::from_name(value) else {
                    eprintln!(
                        "error: unknown platform `{value}`; known platforms: {}",
                        Platform::known_names().join(", ")
                    );
                    return Err(1);
                };
                build_options.toolchain.platform = Some(platform);
            }
            other if other.starts_with("--linker-script=") => {
                build_options.toolchain.linker_script =
                    Some(PathBuf::from(&other["--linker-script=".len()..]));
            }
            other if other.starts_with("--link-arg=") => {
                build_options
                    .toolchain
                    .link_args
                    .push(other["--link-arg=".len()..].to_owned());
            }
            other if other.starts_with("--stack-size=") => {
                build_options.toolchain.host_stack_bytes =
                    Some(parse_stack_size(&other["--stack-size=".len()..])?);
            }
            other if other.starts_with("--ld-path=") => {
                build_options.toolchain.linker =
                    Some(ProgramInvocation::new(&other["--ld-path=".len()..]));
            }
            "--link-input" => {
                crate::cli_link_inputs::parse_link_input_option(
                    "`ql build`",
                    &remaining,
                    &mut index,
                    &mut link_inputs,
                )?;
            }
            "--header-surface" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!(
                        "error: `ql build --header-surface` expects `exports`, `imports`, or `both`"
                    );
                    return Err(1);
                };
                let Some(surface) = CHeaderSurface::parse(value) else {
                    eprintln!("error: unsupported `ql build` header surface `{value}`");
                    return Err(1);
                };
                let header = build_options
                    .c_header
                    .get_or_insert_with(BuildCHeaderOptions::default);
                header.surface = surface;
            }
            "--header-output" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!("error: `ql build --header-output` expects a file path");
                    return Err(1);
                };
                let header = build_options
                    .c_header
                    .get_or_insert_with(BuildCHeaderOptions::default);
                header.output = Some(PathBuf::from(value));
            }
            "--keep-codegen" => {
                build_options.keep_codegen = true;
            }
            "--frontend" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!("error: `ql build --frontend` expects `rust` or `selfhost`");
                    return Err(1);
                };
                let Some(frontend) = BuildFrontend::parse(value) else {
                    eprintln!(
                        "error: unknown `ql build` frontend `{value}`; expected `rust` or `selfhost`"
                    );
                    return Err(1);
                };
                build_options.frontend.kind = frontend;
            }
            other if other.starts_with("--frontend=") => {
                let value = &other["--frontend=".len()..];
                let Some(frontend) = BuildFrontend::parse(value) else {
                    eprintln!(
                        "error: unknown `ql build` frontend `{value}`; expected `rust` or `selfhost`"
                    );
                    return Err(1);
                };
                build_options.frontend.kind = frontend;
            }
            "--qlf" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!("error: `ql build --qlf` expects the path of the `qlf` executable");
                    return Err(1);
                };
                build_options.frontend.kind = BuildFrontend::Selfhost;
                build_options.frontend.qlf = Some(PathBuf::from(value));
            }
            other if other.starts_with("--qlf=") => {
                build_options.frontend.kind = BuildFrontend::Selfhost;
                build_options.frontend.qlf = Some(PathBuf::from(&other["--qlf=".len()..]));
            }
            "--stdlib" => {
                index += 1;
                let Some(value) = remaining.get(index) else {
                    eprintln!("error: `ql build --stdlib` expects `next`");
                    return Err(1);
                };
                crate::cli_stdlib::set_cli_stdlib_value("`ql build`", value)?;
            }
            other if other.starts_with("--stdlib=") => {
                crate::cli_stdlib::set_cli_stdlib_value("`ql build`", &other["--stdlib=".len()..])?;
            }
            other => {
                eprintln!("error: unknown `ql build` option `{other}`");
                return Err(1);
            }
        }

        index += 1;
    }

    let profile_overridden = profile_override.is_some();
    if let Some(profile) = profile_override {
        build_options.profile = profile;
    }

    Ok(BuildCliOptions {
        build_options,
        selector,
        emit_interface,
        emit_overridden,
        profile_overridden,
        json,
        list,
        link_inputs,
    })
}

/// 解析 `ql build --stack-size` 的字节数。
///
/// 只接受十进制字节数（例如 `16777216`）；`0` 表示不覆盖链接器默认栈
/// （Windows PE 上是 2 MiB），供需要还原旧行为的场景使用。
fn parse_stack_size(value: &str) -> Result<u64, u8> {
    value.parse::<u64>().map_err(|_| {
        eprintln!("error: `ql build --stack-size` expects a decimal byte count, got `{value}`");
        1
    })
}

#[cfg(test)]
#[path = "build_command_tests.rs"]
mod tests;
