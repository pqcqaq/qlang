use std::any::Any;
use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ql_analysis::analyze_source;
use ql_codegen_llvm::{CodegenInput, CodegenMode, emit_module};
use ql_diagnostics::{Diagnostic, Label};
use ql_runtime::RuntimeCapability;

use crate::ffi::{
    CHeaderArtifact, CHeaderError, CHeaderOptions, CHeaderSurface, emit_c_header_from_analysis,
    exported_c_symbol_names,
};
use crate::platform::{Platform, write_boot_sources};
use crate::toolchain::{
    DiscoveredToolchain, ToolchainError, ToolchainOptions, discover_bare_linker, discover_toolchain,
};
use crate::{replace_file_atomically, write_file_atomically};

const BUILD_OUTPUT_LOCK_TIMEOUT: Duration = Duration::from_secs(120);
const BUILD_OUTPUT_LOCK_RETRY: Duration = Duration::from_millis(25);

#[derive(Debug)]
struct BuildCodegenPreparation {
    source: String,
    analysis: ql_analysis::Analysis,
    ir: String,
    exported_symbols: Vec<String>,
}

#[derive(Debug)]
struct BuildOutputResolution {
    output_path: PathBuf,
    c_header_options: Option<CHeaderOptions>,
    locked_paths: Vec<PathBuf>,
}

#[derive(Clone, Debug)]
struct ToolchainEmissionWorkspace {
    intermediate_ir: PathBuf,
    intermediate_object: Option<PathBuf>,
    temp_output_path: PathBuf,
}

impl ToolchainEmissionWorkspace {
    fn without_object(output_path: &Path) -> Self {
        Self {
            intermediate_ir: intermediate_ir_path(output_path),
            intermediate_object: None,
            temp_output_path: final_artifact_temp_path(output_path),
        }
    }

    fn with_object(output_path: &Path) -> Self {
        Self {
            intermediate_ir: intermediate_ir_path(output_path),
            intermediate_object: Some(intermediate_object_path(output_path)),
            temp_output_path: final_artifact_temp_path(output_path),
        }
    }

    fn intermediate_object(&self) -> &PathBuf {
        self.intermediate_object
            .as_ref()
            .expect("object-based emission should have an intermediate object path")
    }

    fn preserved_ir(&self) -> Vec<PathBuf> {
        vec![self.intermediate_ir.clone()]
    }

    fn preserved_ir_and_object(&self) -> Vec<PathBuf> {
        vec![
            self.intermediate_ir.clone(),
            self.intermediate_object().clone(),
        ]
    }

    fn cleanup_ir(&self) -> Vec<PathBuf> {
        self.preserved_ir()
    }

    fn cleanup_ir_and_object(&self) -> Vec<PathBuf> {
        self.preserved_ir_and_object()
    }

    fn cleanup_after_success(&self) -> Vec<PathBuf> {
        if self.intermediate_object.is_some() {
            self.cleanup_ir_and_object()
        } else {
            self.cleanup_ir()
        }
    }

    fn toolchain_failure_with_ir(&self, error: ToolchainError) -> BuildError {
        toolchain_failure(error, self.preserved_ir())
    }

    fn toolchain_failure_with_ir_and_object(&self, error: ToolchainError) -> BuildError {
        toolchain_failure(error, self.preserved_ir_and_object())
    }

    fn remove_temp_output(&self) {
        let _ = fs::remove_file(&self.temp_output_path);
    }

    fn remove_intermediate_object(&self) {
        if let Some(path) = self.intermediate_object.as_ref() {
            let _ = fs::remove_file(path);
        }
    }

    fn promote_to_output(&self, output_path: &Path) -> Result<(), BuildError> {
        let cleanup = self.cleanup_after_success();
        promote_final_artifact(output_path, &self.temp_output_path, &cleanup)?;
        cleanup_artifacts(&cleanup);
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BuildEmit {
    #[default]
    LlvmIr,
    Assembly,
    Object,
    Executable,
    DynamicLibrary,
    StaticLibrary,
}

impl BuildEmit {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LlvmIr => "llvm-ir",
            Self::Assembly => "assembly",
            Self::Object => "object",
            Self::Executable => "executable",
            Self::DynamicLibrary => "dylib",
            Self::StaticLibrary => "staticlib",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BuildProfile {
    #[default]
    Debug,
    Release,
}

impl BuildProfile {
    pub fn dir_name(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Release => "release",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildOptions {
    pub emit: BuildEmit,
    pub profile: BuildProfile,
    pub output: Option<PathBuf>,
    pub c_header: Option<BuildCHeaderOptions>,
    pub toolchain: ToolchainOptions,
    /// Identity of the module being lowered into LLVM IR symbols.
    ///
    /// Every object file of one program is its own translation unit whose item
    /// indexes restart at zero, so the symbols carry this identity to stay apart:
    /// without it a `drop` of `File` in a library and an unrelated `drop` in a
    /// consumer are both `ql_6_drop` and the link fails with `multiple
    /// definition`. Builders that know it set this to the package the source
    /// belongs to, and the driver qualifies it with the source file stem (see
    /// `module_symbol_identity`); left unset the identity is the file stem.
    pub module_identity: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildCHeaderOptions {
    pub output: Option<PathBuf>,
    pub surface: CHeaderSurface,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildArtifact {
    pub emit: BuildEmit,
    pub profile: BuildProfile,
    pub path: PathBuf,
    pub c_header: Option<CHeaderArtifact>,
}

#[derive(Debug)]
pub enum BuildError {
    InvalidInput(String),
    Io {
        path: PathBuf,
        error: io::Error,
    },
    Diagnostics {
        path: PathBuf,
        source: String,
        diagnostics: Vec<Diagnostic>,
    },
    Toolchain {
        error: ToolchainError,
        preserved_artifacts: Vec<PathBuf>,
    },
}

impl BuildError {
    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::InvalidInput(_) | Self::Toolchain { .. } => None,
            Self::Io { path, .. } | Self::Diagnostics { path, .. } => Some(path),
        }
    }

    pub fn source(&self) -> Option<&str> {
        match self {
            Self::Diagnostics { source, .. } => Some(source),
            Self::InvalidInput(_) | Self::Io { .. } | Self::Toolchain { .. } => None,
        }
    }

    pub fn diagnostics(&self) -> Option<&[Diagnostic]> {
        match self {
            Self::Diagnostics { diagnostics, .. } => Some(diagnostics),
            Self::InvalidInput(_) | Self::Io { .. } | Self::Toolchain { .. } => None,
        }
    }

    pub fn toolchain_error(&self) -> Option<&ToolchainError> {
        match self {
            Self::Toolchain { error, .. } => Some(error),
            Self::InvalidInput(_) | Self::Io { .. } | Self::Diagnostics { .. } => None,
        }
    }

    pub fn preserved_artifacts(&self) -> Option<&[PathBuf]> {
        match self {
            Self::Toolchain {
                preserved_artifacts,
                ..
            } if !preserved_artifacts.is_empty() => Some(preserved_artifacts),
            Self::InvalidInput(_)
            | Self::Io { .. }
            | Self::Diagnostics { .. }
            | Self::Toolchain { .. } => None,
        }
    }

    pub fn intermediate_ir(&self) -> Option<&Path> {
        self.preserved_artifacts()?
            .iter()
            .find(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.contains(".codegen.ll"))
            })
            .map(PathBuf::as_path)
    }
}

pub fn build_file(path: &Path, options: &BuildOptions) -> Result<BuildArtifact, BuildError> {
    build_file_with_link_inputs(path, options, &[])
}

pub fn build_file_with_link_inputs(
    path: &Path,
    options: &BuildOptions,
    additional_link_inputs: &[PathBuf],
) -> Result<BuildArtifact, BuildError> {
    if !path.is_file() {
        return Err(BuildError::InvalidInput(format!(
            "`{}` is not a file",
            path.display()
        )));
    }

    let source = fs::read_to_string(path).map_err(|error| BuildError::Io {
        path: path.to_path_buf(),
        error,
    })?;

    build_source_with_link_inputs(path, &source, options, additional_link_inputs)
}

/// 构建阶段：产物是否会真正进入链接。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuntimeLinkStage {
    /// 可执行文件/动态库：有链接阶段，需要把运行时静态库放进链接输入。
    Link,
    /// object/llvm-ir/asm/staticlib：没有链接阶段，只把能力上报给调用方记录，
    /// 不追加任何链接输入（IR 与其它不链接产物保持逐字节不变）。
    NoLink,
}

/// 链接产物需要 ql-runtime 并发 ABI 时，驱动向调用方索取静态库链接输入的回调。
///
/// 驱动不知道 `ql-runtime` 静态库在哪里（开发树、发行包、临时 target 目录各不相同），
/// 也不该在构建里自己调 cargo：定位/构建/缓存属于 CLI 的打包知识。回调收到的是按
/// 首次出现顺序去重后的能力列表与当前阶段；返回的路径追加在既有链接输入之后。
/// 返回 `Err` 的文本会成为诊断的 note，所以必须可操作（缺什么、该跑哪条命令）。
///
/// `NoLink` 阶段的返回值会被驱动忽略：它存在的意义是让调用方观察到“依赖库编译
/// 单元需要哪些运行时能力”，以便后续链接该库的可执行文件时补齐静态库。
pub type RuntimeLinkInputResolver<'a> =
    dyn Fn(&[RuntimeCapability], RuntimeLinkStage) -> Result<Vec<PathBuf>, String> + 'a;

pub fn build_source_with_link_inputs(
    path: &Path,
    source: &str,
    options: &BuildOptions,
    additional_link_inputs: &[PathBuf],
) -> Result<BuildArtifact, BuildError> {
    // 驱动层自身不自动链接 ql-runtime：没有 resolver 时保持旧行为（只链调用方给的
    // 输入）。CLI 在唯一构建出口按分析出来的能力注入真正的静态库路径。
    build_source_with_link_inputs_and_runtime(
        path,
        source,
        options,
        additional_link_inputs,
        &|_capabilities, _stage| Ok(Vec::new()),
    )
}

/// 与 [`build_source_with_link_inputs`] 相同，但**只在链接产物（可执行文件/动态库）
/// 真的需要 ql-runtime 并发 ABI 时**向 `resolve_runtime_link_inputs` 索取静态库。
///
/// 这是 link-stage-only 的约束点：`.ll`/`.s`/`.o`/`staticlib` 没有链接阶段，不解析
/// 运行时库，因此 IR 金样逐字节不变；普通程序没有 runtime 能力需求，链接命令也不变。
pub fn build_source_with_link_inputs_and_runtime(
    path: &Path,
    source: &str,
    options: &BuildOptions,
    additional_link_inputs: &[PathBuf],
    resolve_runtime_link_inputs: &RuntimeLinkInputResolver<'_>,
) -> Result<BuildArtifact, BuildError> {
    if options.c_header.is_some() && !build_emit_supports_c_header(options.emit) {
        return Err(BuildError::InvalidInput(format!(
            "build-side C header generation only supports `dylib` and `staticlib`, found `{}`",
            options.emit.as_str()
        )));
    }

    let platform = options.toolchain.platform.unwrap_or_default();
    let codegen = prepare_build_codegen(
        path,
        source,
        options.emit,
        options.module_identity.as_deref(),
        platform,
    )?;
    let link_inputs = link_inputs_with_runtime_staticlib(
        path,
        &codegen,
        options,
        additional_link_inputs,
        resolve_runtime_link_inputs,
        platform,
    )?;
    let outputs = resolve_build_outputs(path, options, &link_inputs)?;

    if let Some(parent) = outputs.output_path.parent() {
        fs::create_dir_all(parent).map_err(|error| BuildError::Io {
            path: parent.to_path_buf(),
            error,
        })?;
    }

    let _output_locks = acquire_build_output_locks(outputs.locked_paths.iter().cloned())?;

    emit_build_artifact(
        options.emit,
        &outputs.output_path,
        &codegen.ir,
        &codegen.exported_symbols,
        &link_inputs,
        &options.toolchain,
    )?;

    let c_header = match outputs.c_header_options {
        Some(ref header_options) => {
            let header_path = header_options
                .output
                .clone()
                .expect("build-side C header output path should be resolved");
            match emit_c_header_from_analysis(
                path,
                &codegen.source,
                &codegen.analysis,
                header_options,
            ) {
                Ok(artifact) => Some(artifact),
                Err(error) => {
                    cleanup_artifacts(&[outputs.output_path.clone(), header_path]);
                    return Err(map_c_header_error(error));
                }
            }
        }
        None => None,
    };

    Ok(BuildArtifact {
        emit: options.emit,
        profile: options.profile,
        path: outputs.output_path,
        c_header,
    })
}

/// 把 ql-runtime 静态库补进链接输入：只在“会真正链接”的 emit 上做，且只做一次。
///
/// 不变量：
/// - 只在 `executable`/`dylib` 上追加链接输入（`object`/`llvm-ir`/`asm`/`staticlib`
///   不链接，未定义符号留给最终链接方），所以 IR 金样与 `--emit llvm-ir` 的输出保持
///   不变；不链接的构建仍会上报能力（供调用方记住依赖库的运行时需求）；
/// - 调用方已经通过 `--link-input` 给了 ql-runtime（文件名识别）时不重复添加，
///   避免同一批 `qlrt_*` 符号被链接两次；
/// - 裸机目标没有 ql-runtime 实现，给可操作诊断而不是把宿主静态库塞进裸机链接。
fn link_inputs_with_runtime_staticlib(
    path: &Path,
    codegen: &BuildCodegenPreparation,
    options: &BuildOptions,
    additional_link_inputs: &[PathBuf],
    resolve_runtime_link_inputs: &RuntimeLinkInputResolver<'_>,
    platform: Platform,
) -> Result<Vec<PathBuf>, BuildError> {
    let mut link_inputs = additional_link_inputs.to_vec();
    let capabilities = required_runtime_capabilities(&codegen.analysis);
    let stage = if build_emit_links_artifact(options.emit) {
        RuntimeLinkStage::Link
    } else {
        // 依赖库（staticlib/object）里的 qlrt_* 调用只有链接最终产物时才解析；
        // 这里只上报能力，不追加链接输入，产物保持与改动前逐字节一致。记录失败
        // 不影响依赖库产物：可操作诊断留到链接阶段（或显式 --link-input）再给。
        if !capabilities.is_empty() {
            let _ = resolve_runtime_link_inputs(&capabilities, RuntimeLinkStage::NoLink);
        }
        return Ok(link_inputs);
    };
    if link_inputs
        .iter()
        .any(|input| is_runtime_staticlib_path(input))
    {
        return Ok(link_inputs);
    }
    // 链接阶段即使当前编译单元没有运行时能力也要询问：项目依赖库是单独编译的
    // staticlib，它需要 ql-runtime 时能力记录在调用方，当前单元（HIR）看不到。
    if capabilities.is_empty() {
        let runtime_inputs = match resolve_runtime_link_inputs(&capabilities, stage) {
            Ok(inputs) => inputs,
            Err(detail) => {
                return Err(runtime_link_failure(path, codegen, &capabilities, detail));
            }
        };
        for input in runtime_inputs {
            if !link_inputs.contains(&input) {
                link_inputs.push(input);
            }
        }
        return Ok(link_inputs);
    }
    if platform.is_bare_metal() {
        return Err(runtime_link_failure(
            path,
            codegen,
            &capabilities,
            "the ql-runtime concurrency ABI is host-only today: build this program for the host \
             platform, or keep fiber/channel/atomic/thread code out of bare-metal targets"
                .to_owned(),
        ));
    }
    let runtime_inputs = match resolve_runtime_link_inputs(&capabilities, stage) {
        Ok(inputs) => inputs,
        Err(detail) => return Err(runtime_link_failure(path, codegen, &capabilities, detail)),
    };
    for input in runtime_inputs {
        if !link_inputs.contains(&input) {
            link_inputs.push(input);
        }
    }
    Ok(link_inputs)
}

/// 是否有链接阶段；只有这两类产物会把运行时静态库交给链接器。
fn build_emit_links_artifact(emit: BuildEmit) -> bool {
    matches!(emit, BuildEmit::Executable | BuildEmit::DynamicLibrary)
}

/// 按分析结果收集能力：同一能力在多个调用点出现只算一次，顺序保持首次出现。
fn required_runtime_capabilities(analysis: &ql_analysis::Analysis) -> Vec<RuntimeCapability> {
    let mut capabilities = Vec::new();
    for requirement in analysis.runtime_requirements() {
        if !capabilities.contains(&requirement.capability) {
            capabilities.push(requirement.capability);
        }
    }
    capabilities
}

/// 文件名识别：CLI 的 `--link-input` 与自动注入都以 ql-runtime 的产物名结尾。
fn is_runtime_staticlib_path(path: &Path) -> bool {
    let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let file_name = file_name.to_ascii_lowercase();
    matches!(
        file_name.as_str(),
        "libql_runtime.a" | "libql_runtime.lib" | "ql_runtime.lib"
    )
}

/// 把“需要运行时但没有可链接静态库”变成带调用点标签的可操作诊断，而不是让
/// clang 打一屏 `undefined reference to qlrt_*`。
fn runtime_link_failure(
    path: &Path,
    codegen: &BuildCodegenPreparation,
    capabilities: &[RuntimeCapability],
    detail: String,
) -> BuildError {
    let requirements = codegen.analysis.runtime_requirements();
    let abilities = describe_capabilities(capabilities);
    let summary = if abilities.is_empty() {
        // 当前编译单元没有直接调用 qlrt_*，但项目依赖库需要运行时（能力记录在调用方）。
        "this program's project dependencies need the ql-runtime concurrency ABI, but no runtime \
         static library could be linked"
            .to_owned()
    } else {
        format!(
            "this program needs the ql-runtime concurrency ABI ({abilities}), but no runtime \
             static library could be linked"
        )
    };
    let mut diagnostic = Diagnostic::error(summary);
    for capability in capabilities {
        if let Some(requirement) = requirements
            .iter()
            .find(|requirement| requirement.capability == *capability)
        {
            diagnostic = diagnostic.with_label(
                Label::new(requirement.span)
                    .with_message("this code needs the ql-runtime concurrency ABI"),
            );
        }
    }
    diagnostic = diagnostic.with_note(detail);
    BuildError::Diagnostics {
        path: path.to_path_buf(),
        source: codegen.source.clone(),
        diagnostics: vec![diagnostic],
    }
}

fn describe_capabilities(capabilities: &[RuntimeCapability]) -> String {
    capabilities
        .iter()
        .map(|capability| capability.stable_name())
        .collect::<Vec<_>>()
        .join(", ")
}

fn prepare_build_codegen(
    path: &Path,
    source: &str,
    emit: BuildEmit,
    module_identity: Option<&str>,
    platform: Platform,
) -> Result<BuildCodegenPreparation, BuildError> {
    let source = source.to_owned();
    let analysis = match catch_unwind(AssertUnwindSafe(|| analyze_source(&source))) {
        Ok(Ok(analysis)) => analysis,
        Ok(Err(diagnostics)) => {
            return Err(BuildError::Diagnostics {
                path: path.to_path_buf(),
                source,
                diagnostics,
            });
        }
        Err(payload) => {
            // 与 CLI 的 guarded_analysis 同一策略：构建阶段内部 panic 也转成
            // 头部诊断，让多目标构建能继续处理其余目标并统一汇报，而不是在最
            // 深的 lowering/codegen 处炸掉整个进程。
            return Err(BuildError::Diagnostics {
                path: path.to_path_buf(),
                source: source.clone(),
                diagnostics: vec![internal_compiler_error(&panic_message(payload.as_ref()))],
            });
        }
    };

    if analysis.has_errors() {
        return Err(BuildError::Diagnostics {
            path: path.to_path_buf(),
            source: source.clone(),
            diagnostics: analysis.diagnostics().to_vec(),
        });
    }

    let exported_symbols = exported_symbols_for_emit(&analysis, emit)?;
    let runtime_diagnostics = runtime_requirement_diagnostics(&analysis, emit);
    let module_name = module_symbol_identity(path, module_identity);
    let source_file = default_module_name(path);
    let ir = match catch_unwind(AssertUnwindSafe(|| {
        emit_module(CodegenInput {
            module_name: &module_name,
            source_file: &source_file,
            mode: codegen_mode(emit),
            inline_runtime_support: emit == BuildEmit::DynamicLibrary,
            hir: analysis.hir(),
            mir: analysis.mir(),
            resolution: analysis.resolution(),
            typeck: analysis.typeck(),
            platform: platform.spec(),
        })
    })) {
        Ok(Ok(ir)) => {
            if !runtime_diagnostics.is_empty() {
                return Err(BuildError::Diagnostics {
                    path: path.to_path_buf(),
                    source,
                    diagnostics: runtime_diagnostics,
                });
            }
            ir
        }
        Ok(Err(error)) => {
            return Err(BuildError::Diagnostics {
                path: path.to_path_buf(),
                source,
                diagnostics: merge_unique_diagnostics(
                    error.into_diagnostics(),
                    &runtime_diagnostics,
                ),
            });
        }
        Err(payload) => {
            return Err(BuildError::Diagnostics {
                path: path.to_path_buf(),
                source,
                diagnostics: vec![internal_compiler_error(&panic_message(payload.as_ref()))],
            });
        }
    };

    Ok(BuildCodegenPreparation {
        source,
        analysis,
        ir,
        exported_symbols,
    })
}

/// Report a compiler panic that would otherwise take the whole build process down.
fn internal_compiler_error(detail: &str) -> Diagnostic {
    Diagnostic::error(format!("internal compiler error: {detail}"))
        .with_label(
            Label::new(ql_span::Span::new(0, 0))
                .with_message("internal compiler error triggered here"),
        )
        .with_note(
            "this is a compiler bug: the file above crashed instead of reporting a diagnostic",
        )
}

/// Collapse a panic payload into a single line of diagnostic text.
fn panic_message(payload: &(dyn Any + Send)) -> String {
    let text = if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "panic without a string payload".to_owned()
    };
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        "panic without a message".to_owned()
    } else {
        collapsed
    }
}
fn exported_symbols_for_emit(
    analysis: &ql_analysis::Analysis,
    emit: BuildEmit,
) -> Result<Vec<String>, BuildError> {
    if emit != BuildEmit::DynamicLibrary {
        return Ok(Vec::new());
    }

    let symbols = exported_c_symbol_names(analysis.hir());
    if symbols.is_empty() {
        return Err(BuildError::InvalidInput(
            "dynamic library emission currently requires at least one public top-level `extern \"c\"` function definition"
                .to_owned(),
        ));
    }
    Ok(symbols)
}

fn resolve_build_outputs(
    input_path: &Path,
    options: &BuildOptions,
    additional_link_inputs: &[PathBuf],
) -> Result<BuildOutputResolution, BuildError> {
    let platform = options.toolchain.platform.unwrap_or_default();
    let output_path = match &options.output {
        Some(path) => path.clone(),
        None => {
            let build_root = env::current_dir().map_err(|error| BuildError::Io {
                path: PathBuf::from("."),
                error,
            })?;
            let mut path =
                default_output_path(&build_root, input_path, options.profile, options.emit);
            // 裸机可执行产物是 ELF，不是宿主平台的 .exe/无后缀。
            if let Some(extension) = platform.executable_extension() {
                path.set_extension(extension);
            }
            path
        }
    };
    let c_header_options =
        resolve_build_c_header_options(input_path, &output_path, options.c_header.as_ref());
    validate_build_c_header_output(&output_path, c_header_options.as_ref())?;

    let mut locked_paths = vec![output_path.clone()];
    locked_paths.extend(additional_link_inputs.iter().cloned());
    if let Some(header_options) = c_header_options.as_ref()
        && let Some(header_path) = header_options.output.as_ref()
    {
        locked_paths.push(header_path.clone());
    }

    Ok(BuildOutputResolution {
        output_path,
        c_header_options,
        locked_paths,
    })
}

fn validate_build_c_header_output(
    output_path: &Path,
    c_header_options: Option<&CHeaderOptions>,
) -> Result<(), BuildError> {
    let Some(header_options) = c_header_options else {
        return Ok(());
    };
    let header_path = header_options
        .output
        .as_ref()
        .expect("build-side C header output path should be resolved");
    if header_path == output_path {
        return Err(BuildError::InvalidInput(format!(
            "build-side C header output `{}` must differ from the primary artifact output",
            header_path.display()
        )));
    }
    Ok(())
}

fn emit_build_artifact(
    emit: BuildEmit,
    output_path: &Path,
    ir: &str,
    exported_symbols: &[String],
    additional_link_inputs: &[PathBuf],
    toolchain_options: &ToolchainOptions,
) -> Result<(), BuildError> {
    match emit {
        BuildEmit::LlvmIr => {
            write_file_atomically(output_path, ir).map_err(|error| BuildError::Io {
                path: output_path.to_path_buf(),
                error,
            })
        }
        BuildEmit::Assembly => build_assembly_file(output_path, ir, toolchain_options),
        BuildEmit::Object => build_object_file(output_path, ir, toolchain_options),
        BuildEmit::Executable => {
            build_executable_file(output_path, ir, additional_link_inputs, toolchain_options)
        }
        BuildEmit::DynamicLibrary => build_dynamic_library_file(
            output_path,
            ir,
            exported_symbols,
            additional_link_inputs,
            toolchain_options,
        ),
        BuildEmit::StaticLibrary => build_static_library_file(output_path, ir, toolchain_options),
    }
}

pub struct BuildOutputLock {
    path: PathBuf,
}

impl BuildOutputLock {
    fn acquire(path: PathBuf) -> Result<Self, BuildError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| BuildError::Io {
                path: parent.to_path_buf(),
                error,
            })?;
        }

        let started = Instant::now();
        loop {
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    if started.elapsed() >= BUILD_OUTPUT_LOCK_TIMEOUT {
                        return Err(BuildError::Io {
                            path,
                            error: io::Error::new(
                                io::ErrorKind::WouldBlock,
                                format!(
                                    "timed out waiting for ql build output lock after {}s",
                                    BUILD_OUTPUT_LOCK_TIMEOUT.as_secs()
                                ),
                            ),
                        });
                    }
                    thread::sleep(BUILD_OUTPUT_LOCK_RETRY);
                }
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                    if started.elapsed() >= BUILD_OUTPUT_LOCK_TIMEOUT {
                        return Err(BuildError::Io { path, error });
                    }
                    thread::sleep(BUILD_OUTPUT_LOCK_RETRY);
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    if started.elapsed() >= BUILD_OUTPUT_LOCK_TIMEOUT {
                        return Err(BuildError::Io { path, error });
                    }
                    if let Some(parent) = path.parent() {
                        fs::create_dir_all(parent).map_err(|error| BuildError::Io {
                            path: parent.to_path_buf(),
                            error,
                        })?;
                    }
                    thread::sleep(BUILD_OUTPUT_LOCK_RETRY);
                }
                Err(error) => {
                    return Err(BuildError::Io { path, error });
                }
            }
        }
    }
}

impl Drop for BuildOutputLock {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.path);
    }
}

pub fn acquire_build_output_locks(
    paths: impl IntoIterator<Item = PathBuf>,
) -> Result<Vec<BuildOutputLock>, BuildError> {
    let lock_paths = paths
        .into_iter()
        .map(|path| build_output_lock_path(&path))
        .collect::<BTreeSet<_>>();
    let mut locks = Vec::with_capacity(lock_paths.len());
    for path in lock_paths {
        locks.push(BuildOutputLock::acquire(path)?);
    }
    Ok(locks)
}

fn build_output_lock_path(path: &Path) -> PathBuf {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("artifact");
    parent.join(format!(
        ".{}.ql-build.lock",
        sanitize_lock_file_name(file_name)
    ))
}

fn sanitize_lock_file_name(file_name: &str) -> String {
    let sanitized = file_name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
                ch
            } else {
                '_'
            }
        })
        .collect::<String>();
    if sanitized.is_empty() {
        "artifact".to_owned()
    } else {
        sanitized
    }
}

fn runtime_requirement_diagnostics(
    analysis: &ql_analysis::Analysis,
    emit: BuildEmit,
) -> Vec<Diagnostic> {
    analysis
        .runtime_requirements()
        .iter()
        .filter_map(|requirement| runtime_requirement_diagnostic(requirement, emit))
        .collect()
}

fn runtime_requirement_diagnostic(
    requirement: &ql_analysis::RuntimeRequirement,
    emit: BuildEmit,
) -> Option<Diagnostic> {
    runtime_requirement_message(requirement.capability, emit)
        .map(|message| Diagnostic::error(message).with_label(Label::new(requirement.span)))
}

fn runtime_requirement_message(
    capability: RuntimeCapability,
    emit: BuildEmit,
) -> Option<&'static str> {
    // fiber 任务 ABI 只对会产出机器码/IR 的构建生效；接口、头文件等纯描述
    // 产物不需要链接 ql-runtime。
    let produces_code = matches!(
        emit,
        BuildEmit::StaticLibrary
            | BuildEmit::DynamicLibrary
            | BuildEmit::Executable
            | BuildEmit::LlvmIr
            | BuildEmit::Assembly
            | BuildEmit::Object
    );
    match capability {
        RuntimeCapability::FiberTaskSpawn
        | RuntimeCapability::FiberTaskScope
        | RuntimeCapability::FiberChan
        | RuntimeCapability::FiberAtomic
        | RuntimeCapability::FiberThread
        | RuntimeCapability::FiberIo
            if produces_code =>
        {
            None
        }
        RuntimeCapability::FiberTaskSpawn | RuntimeCapability::FiberTaskScope => {
            Some("fiber tasks require a build that can link the ql-runtime task ABI")
        }
        RuntimeCapability::FiberChan
        | RuntimeCapability::FiberAtomic
        | RuntimeCapability::FiberThread
        | RuntimeCapability::FiberIo => Some(
            "channels, atomics, blocking workers and async file I/O require a build that can link the ql-runtime ABI v1.3+",
        ),
    }
}
fn merge_unique_diagnostics(
    mut diagnostics: Vec<Diagnostic>,
    additions: &[Diagnostic],
) -> Vec<Diagnostic> {
    for diagnostic in additions {
        if runtime_operator_message(diagnostic.message.as_str())
            && diagnostics
                .iter()
                .any(|existing| existing.message == diagnostic.message)
        {
            continue;
        }
        if !diagnostics.contains(diagnostic) {
            diagnostics.push(diagnostic.clone());
        }
    }
    diagnostics
}

fn runtime_operator_message(message: &str) -> bool {
    matches!(
        message,
        "LLVM IR backend foundation does not support `await` yet"
            | "LLVM IR backend foundation does not support `spawn` yet"
            | "LLVM IR backend foundation does not support `for await` lowering yet"
    )
}

fn build_emit_supports_c_header(emit: BuildEmit) -> bool {
    matches!(emit, BuildEmit::DynamicLibrary | BuildEmit::StaticLibrary)
}

fn resolve_build_c_header_options(
    input_path: &Path,
    artifact_path: &Path,
    options: Option<&BuildCHeaderOptions>,
) -> Option<CHeaderOptions> {
    options.map(|options| {
        let output = options.output.clone().unwrap_or_else(|| {
            default_build_c_header_output_path(artifact_path, input_path, options.surface)
        });
        CHeaderOptions {
            output: Some(output),
            surface: options.surface,
        }
    })
}

fn default_build_c_header_output_path(
    artifact_path: &Path,
    input_path: &Path,
    surface: CHeaderSurface,
) -> PathBuf {
    let stem = input_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .unwrap_or("module");
    let file_name = match surface.output_suffix() {
        Some(suffix) => format!("{stem}.{suffix}.h"),
        None => format!("{stem}.h"),
    };

    let directory = artifact_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    directory.join(file_name)
}

fn map_c_header_error(error: CHeaderError) -> BuildError {
    match error {
        CHeaderError::InvalidInput(message) => BuildError::InvalidInput(message),
        CHeaderError::Io { path, error } => BuildError::Io { path, error },
        CHeaderError::Diagnostics {
            path,
            source,
            diagnostics,
        } => BuildError::Diagnostics {
            path,
            source,
            diagnostics,
        },
    }
}

pub fn default_output_path(
    build_root: &Path,
    input_path: &Path,
    profile: BuildProfile,
    emit: BuildEmit,
) -> PathBuf {
    let stem = input_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .unwrap_or("module");
    build_root
        .join("target")
        .join("ql")
        .join(profile.dir_name())
        .join(default_output_name(stem, emit))
}

fn build_assembly_file(
    output_path: &Path,
    ir: &str,
    toolchain_options: &ToolchainOptions,
) -> Result<(), BuildError> {
    run_ir_to_final_artifact(
        output_path,
        ir,
        toolchain_options,
        |toolchain, workspace| {
            toolchain.compile_llvm_ir_to_assembly_for_platform(
                &workspace.intermediate_ir,
                &workspace.temp_output_path,
                &toolchain_options.platform.unwrap_or_default(),
            )
        },
    )
}

fn build_object_file(
    output_path: &Path,
    ir: &str,
    toolchain_options: &ToolchainOptions,
) -> Result<(), BuildError> {
    run_ir_to_final_artifact(
        output_path,
        ir,
        toolchain_options,
        |toolchain, workspace| {
            toolchain.compile_llvm_ir_to_object_for_platform(
                &workspace.intermediate_ir,
                &workspace.temp_output_path,
                &toolchain_options.platform.unwrap_or_default(),
            )
        },
    )
}

fn run_ir_to_final_artifact(
    output_path: &Path,
    ir: &str,
    toolchain_options: &ToolchainOptions,
    emit: impl FnOnce(&DiscoveredToolchain, &ToolchainEmissionWorkspace) -> Result<(), ToolchainError>,
) -> Result<(), BuildError> {
    let workspace = ToolchainEmissionWorkspace::without_object(output_path);
    fs::write(&workspace.intermediate_ir, ir).map_err(|error| BuildError::Io {
        path: workspace.intermediate_ir.clone(),
        error,
    })?;

    let toolchain = discover_toolchain(toolchain_options)
        .map_err(|error| workspace.toolchain_failure_with_ir(error))?;

    if let Err(error) = emit(&toolchain, &workspace) {
        workspace.remove_temp_output();
        return Err(workspace.toolchain_failure_with_ir(error));
    }

    workspace.promote_to_output(output_path)
}

fn build_executable_file(
    output_path: &Path,
    ir: &str,
    additional_link_inputs: &[PathBuf],
    toolchain_options: &ToolchainOptions,
) -> Result<(), BuildError> {
    let platform = toolchain_options.platform.unwrap_or_default();
    if platform.is_bare_metal() {
        return build_bare_executable_file(
            output_path,
            ir,
            additional_link_inputs,
            toolchain_options,
            &platform,
        );
    }

    run_object_backed_final_artifact(
        output_path,
        ir,
        toolchain_options,
        |_, _| Ok(()),
        |toolchain, workspace| {
            toolchain.link_object_to_executable_with_inputs(
                workspace.intermediate_object(),
                &workspace.temp_output_path,
                additional_link_inputs,
            )
        },
    )
}

/// 裸机可执行文件：在用户 IR 之外还要链接启动垫片、指定链接脚本，并显式选择
/// ELF flavor 的 lld（宿主的默认链接器在 Windows 上是 MSVC link.exe，无法产出 ELF）。
///
/// 与宿主路径的另一个区别是不追加任何宿主平台库——裸机没有 libc、没有 WS2_32。
fn build_bare_executable_file(
    output_path: &Path,
    ir: &str,
    additional_link_inputs: &[PathBuf],
    toolchain_options: &ToolchainOptions,
    platform: &Platform,
) -> Result<(), BuildError> {
    let workspace = ToolchainEmissionWorkspace::with_object(output_path);
    fs::write(&workspace.intermediate_ir, ir).map_err(|error| BuildError::Io {
        path: workspace.intermediate_ir.clone(),
        error,
    })?;

    // 启动垫片与链接脚本都是驱动内嵌的源码，链接前落到临时目录编译成对象文件；
    // 链接完成后整个临时目录删除（产物里不应留下中间文件）。
    let scratch_dir = workspace.temp_output_path.with_extension("bare");
    if let Err(error) = fs::create_dir_all(&scratch_dir) {
        workspace.remove_intermediate_object();
        workspace.remove_temp_output();
        return Err(BuildError::Io {
            path: scratch_dir,
            error,
        });
    }

    let result = (|| -> Result<(), BuildError> {
        let toolchain = discover_toolchain(toolchain_options)
            .map_err(|error| workspace.toolchain_failure_with_ir(error))?;

        toolchain
            .compile_llvm_ir_to_object_for_platform(
                &workspace.intermediate_ir,
                workspace.intermediate_object(),
                platform,
            )
            .map_err(|error| workspace.toolchain_failure_with_ir(error))?;

        let boot_sources =
            write_boot_sources(platform, &scratch_dir).map_err(|error| BuildError::Io {
                path: scratch_dir.clone(),
                error,
            })?;
        let mut boot_objects = Vec::with_capacity(boot_sources.len());
        for (index, source) in boot_sources.iter().enumerate() {
            let object = scratch_dir.join(format!("boot{index}.o"));
            toolchain
                .compile_c_to_object(source, &object, platform)
                .map_err(|error| workspace.toolchain_failure_with_ir_and_object(error))?;
            boot_objects.push(object);
        }

        let linker_script = match &toolchain_options.linker_script {
            Some(path) => path.clone(),
            None => {
                let path = scratch_dir.join(platform.linker_script_file_name());
                let contents =
                    platform
                        .default_linker_script()
                        .ok_or_else(|| BuildError::Toolchain {
                            error: ToolchainError::InvocationFailed {
                                program: platform.name().to_owned(),
                                status: None,
                                stderr: "no embedded linker script for this platform".to_owned(),
                            },
                            preserved_artifacts: workspace.preserved_ir_and_object(),
                        })?;
                fs::write(&path, contents).map_err(|error| BuildError::Io {
                    path: path.clone(),
                    error,
                })?;
                path
            }
        };

        let linker = discover_bare_linker(toolchain_options, &scratch_dir)
            .map_err(|error| workspace.toolchain_failure_with_ir_and_object(error))?;

        let mut link_inputs = boot_objects;
        link_inputs.extend(additional_link_inputs.iter().cloned());
        toolchain
            .link_bare_executable(
                workspace.intermediate_object(),
                &workspace.temp_output_path,
                &link_inputs,
                platform,
                &linker,
                &linker_script,
                &toolchain_options.link_args,
            )
            .map_err(|error| workspace.toolchain_failure_with_ir_and_object(error))?;

        Ok(())
    })();

    let _ = fs::remove_dir_all(&scratch_dir);
    match result {
        Ok(()) => workspace.promote_to_output(output_path),
        Err(error) => {
            workspace.remove_temp_output();
            workspace.remove_intermediate_object();
            Err(error)
        }
    }
}

fn build_static_library_file(
    output_path: &Path,
    ir: &str,
    toolchain_options: &ToolchainOptions,
) -> Result<(), BuildError> {
    run_object_backed_final_artifact(
        output_path,
        ir,
        toolchain_options,
        |toolchain, workspace| {
            toolchain
                .ensure_archiver_available()
                .map_err(|error| workspace.toolchain_failure_with_ir(error))
        },
        |toolchain, workspace| {
            toolchain.archive_object_to_static_library(
                workspace.intermediate_object(),
                &workspace.temp_output_path,
            )
        },
    )
}

fn build_dynamic_library_file(
    output_path: &Path,
    ir: &str,
    exported_symbols: &[String],
    additional_link_inputs: &[PathBuf],
    toolchain_options: &ToolchainOptions,
) -> Result<(), BuildError> {
    run_object_backed_final_artifact(
        output_path,
        ir,
        toolchain_options,
        |_, _| Ok(()),
        |toolchain, workspace| {
            toolchain.link_object_to_dynamic_library_with_inputs(
                workspace.intermediate_object(),
                &workspace.temp_output_path,
                exported_symbols,
                additional_link_inputs,
            )
        },
    )
}

fn run_object_backed_final_artifact(
    output_path: &Path,
    ir: &str,
    toolchain_options: &ToolchainOptions,
    prepare: impl FnOnce(&DiscoveredToolchain, &ToolchainEmissionWorkspace) -> Result<(), BuildError>,
    emit: impl FnOnce(&DiscoveredToolchain, &ToolchainEmissionWorkspace) -> Result<(), ToolchainError>,
) -> Result<(), BuildError> {
    let workspace = ToolchainEmissionWorkspace::with_object(output_path);
    fs::write(&workspace.intermediate_ir, ir).map_err(|error| BuildError::Io {
        path: workspace.intermediate_ir.clone(),
        error,
    })?;

    let toolchain = discover_toolchain(toolchain_options)
        .map_err(|error| workspace.toolchain_failure_with_ir(error))?;
    prepare(&toolchain, &workspace)?;
    let intermediate_object = workspace.intermediate_object();

    if let Err(error) =
        toolchain.compile_llvm_ir_to_object(&workspace.intermediate_ir, intermediate_object)
    {
        workspace.remove_intermediate_object();
        workspace.remove_temp_output();
        return Err(workspace.toolchain_failure_with_ir(error));
    }

    if let Err(error) = emit(&toolchain, &workspace) {
        workspace.remove_temp_output();
        return Err(workspace.toolchain_failure_with_ir_and_object(error));
    }

    workspace.promote_to_output(output_path)
}

fn promote_final_artifact(
    output_path: &Path,
    temp_output_path: &Path,
    cleanup_on_error: &[PathBuf],
) -> Result<(), BuildError> {
    replace_file_atomically(output_path, temp_output_path).map_err(|error| {
        cleanup_artifacts(cleanup_on_error);
        BuildError::Io {
            path: output_path.to_path_buf(),
            error,
        }
    })
}

fn intermediate_ir_path(output_path: &Path) -> PathBuf {
    intermediate_artifact_path(output_path, "ll")
}

fn intermediate_object_path(output_path: &Path) -> PathBuf {
    intermediate_artifact_path(output_path, object_extension())
}

fn final_artifact_temp_path(output_path: &Path) -> PathBuf {
    let extension = output_path
        .extension()
        .and_then(|extension| extension.to_str())
        .filter(|extension| !extension.is_empty())
        .unwrap_or("artifact");
    intermediate_artifact_path(output_path, extension)
}

fn intermediate_artifact_path(output_path: &Path, extension: &str) -> PathBuf {
    let parent = output_path.parent().unwrap_or_else(|| Path::new("."));
    let stem = output_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .unwrap_or("module");
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be after unix epoch")
        .as_nanos();
    parent.join(format!("{stem}.{unique}.codegen.{extension}"))
}

fn cleanup_artifacts(paths: &[PathBuf]) {
    for path in paths {
        let _ = fs::remove_file(path);
    }
}

fn toolchain_failure(error: ToolchainError, preserved_artifacts: Vec<PathBuf>) -> BuildError {
    BuildError::Toolchain {
        error,
        preserved_artifacts,
    }
}

/// Identity of the emitting module: `<package>__<stem>` when the builder knows
/// the package, the plain file stem otherwise.
///
/// Both parts are deterministic per source file — the package name comes from the
/// manifest and the stem from the path — and neither depends on the order sources
/// are compiled in, so the LLVM symbols of one file stay stable across builds.
/// The `__` separator cannot occur inside either part: `sanitize_symbol` keeps
/// single underscores of a package name or a file stem, but a real Qlang package
/// name is dot/letter/digit/`-` only and the stem is a file name, so a
/// double underscore still separates the two parts unambiguously.
fn module_symbol_identity(path: &Path, package_name: Option<&str>) -> String {
    let stem = default_module_name(path);
    match package_name.map(sanitize_symbol) {
        Some(package) if !package.is_empty() => format!("{package}__{stem}"),
        _ => stem,
    }
}

fn default_module_name(path: &Path) -> String {
    let raw = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .unwrap_or("module");
    sanitize_symbol(raw)
}

fn sanitize_symbol(raw: &str) -> String {
    let mut output = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            output.push(ch);
        } else {
            output.push('_');
        }
    }

    if output.is_empty() {
        "module".to_owned()
    } else {
        output
    }
}

fn object_extension() -> &'static str {
    if cfg!(windows) { "obj" } else { "o" }
}

fn executable_name(stem: &str) -> String {
    if cfg!(windows) {
        format!("{stem}.exe")
    } else {
        stem.to_owned()
    }
}

fn static_library_name(stem: &str) -> String {
    if cfg!(windows) {
        format!("{stem}.lib")
    } else {
        format!("lib{stem}.a")
    }
}

fn dynamic_library_name(stem: &str) -> String {
    if cfg!(windows) {
        format!("{stem}.dll")
    } else if cfg!(target_os = "macos") {
        format!("lib{stem}.dylib")
    } else {
        format!("lib{stem}.so")
    }
}

fn default_output_name(stem: &str, emit: BuildEmit) -> String {
    match emit {
        BuildEmit::LlvmIr => format!("{stem}.ll"),
        BuildEmit::Assembly => format!("{stem}.s"),
        BuildEmit::Object => format!("{stem}.{}", object_extension()),
        BuildEmit::Executable => executable_name(stem),
        BuildEmit::DynamicLibrary => dynamic_library_name(stem),
        BuildEmit::StaticLibrary => static_library_name(stem),
    }
}

fn codegen_mode(emit: BuildEmit) -> CodegenMode {
    match emit {
        BuildEmit::LlvmIr | BuildEmit::Assembly | BuildEmit::Object | BuildEmit::Executable => {
            CodegenMode::Program
        }
        BuildEmit::DynamicLibrary | BuildEmit::StaticLibrary => CodegenMode::Library,
    }
}

#[cfg(test)]
mod build_output_lock_tests {
    use std::env;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::{acquire_build_output_locks, build_output_lock_path};

    struct TestDir {
        path: PathBuf,
    }

    impl TestDir {
        fn new(prefix: &str) -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock should be after unix epoch")
                .as_nanos();
            let path = env::temp_dir().join(format!("{prefix}-{unique}"));
            fs::create_dir_all(&path).expect("create temporary test directory");
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn output_lock_uses_artifact_scoped_lock_directory() {
        let dir = TestDir::new("ql-driver-output-lock-path");
        let artifact = dir.path().join("target/ql/debug/lib.core.lib");
        let lock_path = build_output_lock_path(&artifact);

        let locks = acquire_build_output_locks(vec![artifact]).expect("acquire build output lock");

        assert!(lock_path.is_dir(), "lock directory should be created");
        drop(locks);
        assert!(
            !lock_path.exists(),
            "lock directory should be removed when the guard drops"
        );
    }

    #[test]
    fn output_lock_serializes_same_artifact_path() {
        let dir = TestDir::new("ql-driver-output-lock-serial");
        let artifact = dir.path().join("target/ql/debug/lib.lib");
        let lock_path = build_output_lock_path(&artifact);
        let first = acquire_build_output_locks(vec![artifact.clone()])
            .expect("acquire first build output lock");

        let (started_tx, started_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            started_tx.send(()).expect("send worker started");
            let _second =
                acquire_build_output_locks(vec![artifact]).expect("acquire second output lock");
            done_tx.send(()).expect("send worker done");
        });

        started_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("worker should start");
        assert!(
            done_rx.recv_timeout(Duration::from_millis(100)).is_err(),
            "second lock acquisition should wait while first guard is alive"
        );

        drop(first);
        done_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("second lock should acquire after first guard drops");
        worker.join().expect("worker should finish");
        assert!(
            !lock_path.exists(),
            "lock directory should be removed after both guards drop"
        );
    }
}

#[cfg(test)]
#[path = "build/tests.rs"]
mod tests;
