use std::path::{Path, PathBuf};

use ql_driver::{
    BuildArtifact, BuildError, BuildOptions, build_source_with_link_inputs_and_runtime,
};

use crate::build_single_source_input::prepare_single_source;
use crate::build_single_source_reporting::{
    report_single_source_build_error, report_single_source_build_success,
};

pub(crate) fn build_single_source_target(
    path: &Path,
    options: &BuildOptions,
    emit_interface: bool,
) -> Result<BuildArtifact, u8> {
    build_single_source_target_impl(path, options, emit_interface, true, true)
}

pub(crate) fn build_single_source_target_silent(
    path: &Path,
    options: &BuildOptions,
    emit_interface: bool,
) -> Result<BuildArtifact, u8> {
    build_single_source_target_impl(path, options, emit_interface, false, true)
}

pub(crate) fn build_single_source_target_result(
    path: &Path,
    options: &BuildOptions,
) -> Result<BuildArtifact, BuildError> {
    build_single_source_target_with_inputs_result(path, options, None, &[])
}

pub(crate) fn build_single_source_target_quiet(
    path: &Path,
    options: &BuildOptions,
    emit_interface: bool,
) -> Result<BuildArtifact, u8> {
    build_single_source_target_impl(path, options, emit_interface, false, false)
}

fn build_single_source_target_impl(
    path: &Path,
    options: &BuildOptions,
    emit_interface: bool,
    report_success: bool,
    report_failure: bool,
) -> Result<BuildArtifact, u8> {
    build_single_source_target_with_inputs_impl(
        path,
        options,
        emit_interface,
        report_success,
        report_failure,
        None,
        &[],
    )
}

pub(crate) fn build_single_source_target_with_inputs_impl(
    path: &Path,
    options: &BuildOptions,
    emit_interface: bool,
    report_success: bool,
    report_failure: bool,
    source_override: Option<&str>,
    additional_link_inputs: &[PathBuf],
) -> Result<BuildArtifact, u8> {
    match build_single_source_target_with_inputs_result(
        path,
        options,
        source_override,
        additional_link_inputs,
    ) {
        Ok(artifact) => {
            if report_success {
                report_single_source_build_success(&artifact);
            }
            Ok(artifact)
        }
        Err(error) if report_failure => Err(report_single_source_build_error(
            path,
            options,
            emit_interface,
            error,
        )),
        Err(_) => Err(1),
    }
}

pub(crate) fn build_single_source_target_with_inputs_result(
    path: &Path,
    options: &BuildOptions,
    source_override: Option<&str>,
    additional_link_inputs: &[PathBuf],
) -> Result<BuildArtifact, BuildError> {
    let prepared_source = prepare_single_source(path, source_override, options)?;
    // 依赖产物（additional_link_inputs）保持既有顺序在前，命令行 `--link-input`
    // 追加在后，避免影响项目内已有依赖库的链接顺序契约。
    let mut link_inputs = additional_link_inputs.to_vec();
    link_inputs.extend(crate::cli_link_inputs::link_inputs());
    // 链接输入（依赖库、--link-input）之后，由运行时解析器按分析出的 fiber/chan/
    // atomic/thread 能力补 ql-runtime 静态库；不链接的 emit 由驱动侧跳过。目标平台
    // 决定要哪份静态库（宿主 vs thumbv7m 裸机），裸机即使没有并发调用也要链接它。
    let platform = options.toolchain.platform.unwrap_or_default();
    let result = build_source_with_link_inputs_and_runtime(
        path,
        prepared_source.source(),
        options,
        &link_inputs,
        &|capabilities, stage| {
            crate::runtime_link::resolve_runtime_link_inputs(platform, capabilities, stage)
        },
    );
    // A failed build keeps the driver's codegen intermediates for inspection.
    // Move them into the OS temp directory so a failed `ql build` never leaves
    // build residue inside the project tree (see `build_intermediates`).
    result
        .map_err(|error| {
            crate::build_intermediates::relocate_failed_build_artifacts(error, options.keep_codegen)
        })
        // 预处理成功后再出现的编译诊断，按源映射补「展开前来源」提示；
        // `preprocess=false` 时 `sourcemap` 为 `None`，诊断原样返回。
        .map_err(|error| {
            crate::build_preprocess::annotate_preprocessed_diagnostics(
                error,
                prepared_source.sourcemap(),
            )
        })
}
