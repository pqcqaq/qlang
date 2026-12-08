use std::any::Any;
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{self, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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
/// 无 owner 元数据的锁目录（旧版本 ql 或创建者被强杀）需要先观察一段时间，
/// 避免误抢「刚 create_dir、owner 文件还没落盘」的活锁。
const BUILD_OUTPUT_LOCK_UNOWNED_GRACE: Duration = Duration::from_secs(30);
/// 锁目录内记录持有者 pid / 进程启动指纹 / 产物路径的元数据文件名。
const BUILD_OUTPUT_LOCK_OWNER_FILE: &str = "owner";
/// 构建输出目录下承载「每次构建」codegen 中间产物的子目录。
///
/// 中间产物不再直接落在输出目录里：`target/ql/<profile>/.tmp/<pid>.<nanos>/`
/// 由单次构建独占，成功后整目录删除；失败、panic 或被强杀时最多残留这一个
/// 目录（可由下一次构建清扫），不会把 `*.codegen.*` 文件散落进输出目录。
const CODEGEN_TEMP_DIR_NAME: &str = ".tmp";
/// 本进程自己遗留的暂存目录只在明显陈旧时才回收：同一进程可能并行构建不同
/// 目标，不能仅凭「同一个 pid」就删掉兄弟目录。
const CODEGEN_STAGING_STALE_AGE: Duration = Duration::from_secs(60);
/// 跨进程回收遗留锁时使用的旁路抢占文件名后缀。
const BUILD_OUTPUT_LOCK_RECLAIM_MARKER_SUFFIX: &str = ".reclaim";
/// 允许测试/CI 覆写锁等待上限，默认 120s。
const BUILD_OUTPUT_LOCK_TIMEOUT_ENV: &str = "QLANG_BUILD_OUTPUT_LOCK_TIMEOUT_MS";
/// 打开后向 stderr 打印遗留锁回收摘要，默认静默。
const BUILD_OUTPUT_LOCK_DIAGNOSTICS_ENV: &str = "QLANG_BUILD_OUTPUT_LOCK_DIAGNOSTICS";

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
    /// 本次构建独占的暂存目录 `<output_dir>/.tmp/<pid>.<nanos>/`。
    intermediate_dir: PathBuf,
}

impl ToolchainEmissionWorkspace {
    fn without_object(output_path: &Path) -> io::Result<Self> {
        Self::create(output_path, false)
    }

    fn with_object(output_path: &Path) -> io::Result<Self> {
        Self::create(output_path, true)
    }

    fn create(output_path: &Path, with_object: bool) -> io::Result<Self> {
        let intermediate_dir = create_codegen_staging_dir(output_path)?;
        let intermediate_ir = intermediate_artifact_path(&intermediate_dir, output_path, "ll");
        let intermediate_object = with_object.then(|| {
            intermediate_artifact_path(&intermediate_dir, output_path, object_extension())
        });
        let temp_output_path = final_artifact_temp_path(&intermediate_dir, output_path);
        Ok(Self {
            intermediate_ir,
            intermediate_object,
            temp_output_path,
            intermediate_dir,
        })
    }

    fn intermediate_dir(&self) -> &Path {
        &self.intermediate_dir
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

    /// 成功时仍要清掉的产物：临时输出与被提升走的对象文件；IR 目录由
    /// [`Self::promote_to_output`] 统一处理（默认整目录删，`--keep-codegen` 保留）。
    fn cleanup_after_success(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        if let Some(object) = self.intermediate_object.as_ref() {
            paths.push(object.clone());
        }
        paths.push(self.temp_output_path.clone());
        paths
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

    /// 把临时输出提升为最终产物，并清理本次构建的暂存目录。
    ///
    /// 返回 `--keep-codegen` 保留的中间目录；默认构建返回 `None`，且暂存目录被
    /// 整个删除（成功构建不留任何 `*.codegen.*`）。
    fn promote_to_output(
        &self,
        output_path: &Path,
        keep_codegen: bool,
    ) -> Result<Option<PathBuf>, BuildError> {
        let cleanup = self.cleanup_after_success();
        if let Err(error) = promote_final_artifact(output_path, &self.temp_output_path, &cleanup) {
            if !keep_codegen {
                let _ = fs::remove_dir_all(&self.intermediate_dir);
            }
            return Err(error);
        }
        if keep_codegen {
            cleanup_artifacts(&cleanup);
            return Ok(Some(self.intermediate_dir.clone()));
        }
        // 提升成功后 temp output 已不存在，删掉整个暂存目录即可。
        let _ = fs::remove_dir_all(&self.intermediate_dir);
        Ok(None)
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
    /// 成功构建后保留 codegen 中间目录（`--keep-codegen`），路径写进
    /// [`BuildArtifact::retained_intermediate_dir`]；默认成功后整目录删除。
    pub keep_codegen: bool,
    /// Frontend that produces the AST and HIR. The default is the in-tree Rust
    /// frontend, so a build that does not select a frontend keeps its exact
    /// historical output; `selfhost` runs the external `qlf` executable and feeds
    /// its `QFW 1` frames through the shared analysis passes.
    pub frontend: ql_analysis::FrontendOptions,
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
    /// `--keep-codegen` 时保留的 codegen 中间目录（默认构建为 `None`）。
    pub retained_intermediate_dir: Option<PathBuf>,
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
        &options.frontend,
    )?;
    let link_inputs = link_inputs_with_runtime_staticlib(
        path,
        &codegen,
        options,
        additional_link_inputs,
        resolve_runtime_link_inputs,
    )?;
    let outputs = resolve_build_outputs(path, options, &link_inputs)?;

    if let Some(parent) = outputs.output_path.parent() {
        fs::create_dir_all(parent).map_err(|error| BuildError::Io {
            path: parent.to_path_buf(),
            error,
        })?;
    }

    let _output_locks = acquire_build_output_locks(outputs.locked_paths.iter().cloned())?;

    let retained_intermediate_dir = emit_build_artifact(
        options.emit,
        &outputs.output_path,
        &codegen.ir,
        &codegen.exported_symbols,
        &link_inputs,
        &options.toolchain,
        options.keep_codegen,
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
        retained_intermediate_dir,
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
/// - 目标平台的选择（宿主还是交叉目标、该用哪份静态库）属于调用方知识：驱动只
///   按能力索取链接输入，裸机目标同样走这条路径（S5.3 起裸机也有 ql-runtime 实现）。
fn link_inputs_with_runtime_staticlib(
    path: &Path,
    codegen: &BuildCodegenPreparation,
    options: &BuildOptions,
    additional_link_inputs: &[PathBuf],
    resolve_runtime_link_inputs: &RuntimeLinkInputResolver<'_>,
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
    frontend: &ql_analysis::FrontendOptions,
) -> Result<BuildCodegenPreparation, BuildError> {
    let source = source.to_owned();
    let analysis = match catch_unwind(AssertUnwindSafe(|| {
        ql_analysis::analyze_source_with_frontend(source.as_str(), path, frontend)
    })) {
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
    keep_codegen: bool,
) -> Result<Option<PathBuf>, BuildError> {
    match emit {
        BuildEmit::LlvmIr => {
            // `--emit llvm-ir` 的最终产物就是 IR 本身，没有中间产物可保留。
            write_file_atomically(output_path, ir).map_err(|error| BuildError::Io {
                path: output_path.to_path_buf(),
                error,
            })?;
            Ok(None)
        }
        BuildEmit::Assembly => {
            build_assembly_file(output_path, ir, toolchain_options, keep_codegen)
        }
        BuildEmit::Object => build_object_file(output_path, ir, toolchain_options, keep_codegen),
        BuildEmit::Executable => build_executable_file(
            output_path,
            ir,
            additional_link_inputs,
            toolchain_options,
            keep_codegen,
        ),
        BuildEmit::DynamicLibrary => build_dynamic_library_file(
            output_path,
            ir,
            exported_symbols,
            additional_link_inputs,
            toolchain_options,
            keep_codegen,
        ),
        BuildEmit::StaticLibrary => {
            build_static_library_file(output_path, ir, toolchain_options, keep_codegen)
        }
    }
}

/// 构建产物写锁。
///
/// 互斥载体仍是「原子创建锁目录」：`fs::create_dir` 成功即代表持锁，`Drop` 先删
/// 目录内的 `owner` 元数据再删目录本身。这样锁的生命周期严格等于 guard 的生命周期，
/// 不需要额外的文件句柄；代价是进程被强杀（SIGKILL / 任务管理器结束 / agent 超时
/// 杀进程）时锁目录会留下，所以下面增加了「owner 元数据 + 进程探活 + 回收」：
/// 只有确认持有者进程已退出（或 pid 被复用）才回收遗留锁，绝不在持有者存活时抢锁。
pub struct BuildOutputLock {
    /// 锁目录路径（目录存在即表示锁被占用）。
    lock_path: PathBuf,
}

/// 锁持有者元数据，写在锁目录内的 `owner` 文件里。
///
/// 它只用于「探活 + 诊断」，本身不提供互斥：即使写失败/被截断，另一个进程也只会
/// 走「无 owner 宽限期」的保守分支，不会因此同时拿到同一产物的写权限。
#[derive(Clone, Debug, Eq, PartialEq)]
struct BuildOutputLockOwner {
    pid: u32,
    /// 进程启动时间指纹（Windows 为 FILETIME 创建时间，Linux 为 /proc/<pid>/stat
    /// 的 starttime）。0 表示当前平台采集不到，此时只能按 pid 探活。
    process_start_token: u64,
    /// 目标产物路径，超时诊断里必须带上，方便定位是哪次构建没放锁。
    artifact_path: PathBuf,
    created_unix_seconds: u64,
}

impl BuildOutputLockOwner {
    fn for_current_process(artifact_path: &Path) -> Self {
        Self {
            pid: std::process::id(),
            process_start_token: process_probe::process_start_token(),
            artifact_path: artifact_path.to_path_buf(),
            created_unix_seconds: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_secs())
                .unwrap_or_default(),
        }
    }

    fn write_to(&self, lock_dir: &Path) -> io::Result<()> {
        let contents = format!(
            "pid={}\nprocess_start={}\ncreated_unix={}\nartifact={}\n",
            self.pid,
            self.process_start_token,
            self.created_unix_seconds,
            self.artifact_path.display()
        );
        fs::write(lock_dir.join(BUILD_OUTPUT_LOCK_OWNER_FILE), contents)
    }

    fn read_from(lock_dir: &Path) -> Option<Self> {
        let contents = fs::read_to_string(lock_dir.join(BUILD_OUTPUT_LOCK_OWNER_FILE)).ok()?;
        let mut pid = None;
        let mut process_start_token = 0_u64;
        let mut created_unix_seconds = 0_u64;
        let mut artifact_path = None;
        for line in contents.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key {
                "pid" => pid = value.trim().parse::<u32>().ok(),
                "process_start" => {
                    process_start_token = value.trim().parse::<u64>().ok().unwrap_or_default()
                }
                "created_unix" => {
                    created_unix_seconds = value.trim().parse::<u64>().ok().unwrap_or_default()
                }
                "artifact" => artifact_path = Some(PathBuf::from(value)),
                _ => {}
            }
        }
        Some(Self {
            pid: pid?,
            process_start_token,
            created_unix_seconds,
            artifact_path: artifact_path?,
        })
    }

    /// 诊断描述：pid 与产物路径是定位「谁没放锁」的关键信息，缺一不可。
    fn describe(&self) -> String {
        format!(
            "holder pid={} (process start token {}, artifact `{}`, locked at unix {}s)",
            self.pid,
            self.process_start_token,
            self.artifact_path.display(),
            self.created_unix_seconds
        )
    }
}

/// 进程探活结论。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ProcessLiveness {
    Alive,
    /// 进程已不存在，或 pid 已被回收给另一个进程（启动指纹不一致）。
    Dead,
    /// 无法判定（跨用户、受保护进程、平台不支持）：保守当作存活，避免抢锁。
    Unknown,
}

#[cfg(windows)]
mod process_probe {
    use std::ffi::c_void;
    use std::io;

    use super::ProcessLiveness;

    type Handle = *mut c_void;

    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const ERROR_ACCESS_DENIED: i32 = 5;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> Handle;
        fn CloseHandle(handle: Handle) -> i32;
        fn GetCurrentProcess() -> Handle;
        fn GetProcessTimes(
            handle: Handle,
            creation_time: *mut u64,
            exit_time: *mut u64,
            kernel_time: *mut u64,
            user_time: *mut u64,
        ) -> i32;
    }

    pub(super) fn process_start_token() -> u64 {
        creation_token_of(unsafe { GetCurrentProcess() }).unwrap_or_default()
    }

    pub(super) fn process_exists(pid: u32) -> ProcessLiveness {
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return match io::Error::last_os_error().raw_os_error() {
                Some(ERROR_ACCESS_DENIED) => ProcessLiveness::Unknown,
                _ => ProcessLiveness::Dead,
            };
        }
        unsafe { CloseHandle(handle) };
        ProcessLiveness::Alive
    }

    #[allow(dead_code)]
    pub(super) fn probe_process(pid: u32, recorded_start_token: u64) -> ProcessLiveness {
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return match io::Error::last_os_error().raw_os_error() {
                // 进程存在但无权查询（其他用户 / 受保护进程）：保守视为存活。
                Some(ERROR_ACCESS_DENIED) => ProcessLiveness::Unknown,
                // ERROR_INVALID_PARAMETER：pid 对应的进程对象已经不存在。
                _ => ProcessLiveness::Dead,
            };
        }
        let token = creation_token_of(handle);
        unsafe { CloseHandle(handle) };
        match token {
            None => ProcessLiveness::Unknown,
            // 启动时间对不上说明 pid 已被复用给别的进程，原持有者早已退出。
            Some(observed) if recorded_start_token != 0 && observed != recorded_start_token => {
                ProcessLiveness::Dead
            }
            Some(_) => ProcessLiveness::Alive,
        }
    }

    fn creation_token_of(handle: Handle) -> Option<u64> {
        let mut creation = 0_u64;
        let mut exit = 0_u64;
        let mut kernel = 0_u64;
        let mut user = 0_u64;
        let succeeded =
            unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) };
        (succeeded != 0).then_some(creation)
    }
}

#[cfg(unix)]
mod process_probe {
    use std::fs;
    use std::io;

    use super::ProcessLiveness;

    const EPERM: i32 = 1;
    const ESRCH: i32 = 3;
    /// /proc/<pid>/stat 中 comm 之后 state 是整体第 3 个字段，starttime 是整体第 22 个，
    /// 也就是 comm 之后的第 20 个（下标 19）。
    const STARTTIME_FIELD_INDEX_AFTER_COMM: usize = 19;

    unsafe extern "C" {
        fn kill(pid: i32, signal: i32) -> i32;
    }

    pub(super) fn process_start_token() -> u64 {
        read_process_start_token("self").unwrap_or_default()
    }

    pub(super) fn process_exists(pid: u32) -> ProcessLiveness {
        let result = unsafe { kill(pid as i32, 0) };
        if result == 0 {
            return ProcessLiveness::Alive;
        }
        match io::Error::last_os_error().raw_os_error() {
            Some(ESRCH) => ProcessLiveness::Dead,
            Some(EPERM) => ProcessLiveness::Unknown,
            _ => ProcessLiveness::Unknown,
        }
    }

    #[allow(dead_code)]
    pub(super) fn probe_process(pid: u32, recorded_start_token: u64) -> ProcessLiveness {
        let result = unsafe { kill(pid as i32, 0) };
        if result != 0 {
            return match io::Error::last_os_error().raw_os_error() {
                // ESRCH：进程不存在，锁无主。
                Some(ESRCH) => ProcessLiveness::Dead,
                // EPERM：进程存在但属于其他用户，读不到启动时间，保守视为存活。
                Some(EPERM) => ProcessLiveness::Unknown,
                _ => ProcessLiveness::Unknown,
            };
        }
        if recorded_start_token != 0
            && let Some(observed) = read_process_start_token(&pid.to_string())
            && observed != recorded_start_token
        {
            return ProcessLiveness::Dead;
        }
        ProcessLiveness::Alive
    }

    fn read_process_start_token(pid: &str) -> Option<u64> {
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // comm 字段可能是任意内容（含空格和右括号），所以从最后一个 ')' 之后切分。
        let rest = stat.rsplit_once(')')?.1;
        rest.split_whitespace()
            .nth(STARTTIME_FIELD_INDEX_AFTER_COMM)?
            .parse::<u64>()
            .ok()
    }
}

#[cfg(not(any(windows, unix)))]
mod process_probe {
    use super::ProcessLiveness;

    pub(super) fn process_start_token() -> u64 {
        0
    }

    pub(super) fn process_exists(_pid: u32) -> ProcessLiveness {
        ProcessLiveness::Unknown
    }

    #[allow(dead_code)]
    pub(super) fn probe_process(_pid: u32, _recorded_start_token: u64) -> ProcessLiveness {
        ProcessLiveness::Unknown
    }
}

#[derive(Debug)]
enum BuildOutputLockObservation {
    /// 锁目录不存在，可以立即创建。
    Free,
    /// 锁仍被持有，或无法判定归属：继续等待。
    Held { owner: Option<BuildOutputLockOwner> },
    /// 可以安全回收的遗留锁。
    Stale {
        owner: Option<BuildOutputLockOwner>,
        reason: String,
    },
}

fn observe_build_output_lock(lock_dir: &Path) -> BuildOutputLockObservation {
    let metadata = match fs::metadata(lock_dir) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return BuildOutputLockObservation::Free;
        }
        // 权限等错误无法判定归属：保守等待，避免误删仍在使用的锁。
        Err(_) => return BuildOutputLockObservation::Held { owner: None },
    };
    if !metadata.is_dir() {
        return BuildOutputLockObservation::Held { owner: None };
    }
    let Some(owner) = BuildOutputLockOwner::read_from(lock_dir) else {
        // 没有可解析的 owner：可能是旧版本 ql 留下的锁目录，或进程在 create_dir 与
        // 写 owner 之间被强杀。观察 BUILD_OUTPUT_LOCK_UNOWNED_GRACE 后仍无 owner 才
        // 回收，避免抢走「刚创建、owner 还没写出来」的活锁。
        let age = metadata
            .modified()
            .ok()
            .and_then(|modified| SystemTime::now().duration_since(modified).ok())
            .unwrap_or_default();
        if age >= BUILD_OUTPUT_LOCK_UNOWNED_GRACE {
            return BuildOutputLockObservation::Stale {
                owner: None,
                reason: format!(
                    "锁目录缺少 owner 元数据且已存在 {}s（旧版本 ql 遗留，或创建进程被强杀）",
                    age.as_secs()
                ),
            };
        }
        return BuildOutputLockObservation::Held { owner: None };
    };
    match process_probe::probe_process(owner.pid, owner.process_start_token) {
        ProcessLiveness::Alive => BuildOutputLockObservation::Held { owner: Some(owner) },
        ProcessLiveness::Dead => BuildOutputLockObservation::Stale {
            owner: Some(owner),
            reason: "锁持有者进程已退出".to_owned(),
        },
        // 无法探活（跨用户 / 平台不支持）：保持旧语义等待超时，交给诊断信息提示。
        ProcessLiveness::Unknown => BuildOutputLockObservation::Held { owner: Some(owner) },
    }
}

fn reclaim_marker_path(lock_dir: &Path) -> PathBuf {
    let parent = lock_dir.parent().unwrap_or_else(|| Path::new("."));
    let name = lock_dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("build-output-lock");
    parent.join(format!("{name}{BUILD_OUTPUT_LOCK_RECLAIM_MARKER_SUFFIX}"))
}

/// 回收遗留锁目录。
///
/// 跨进程回收必须串行：两个等待者同时删除/重建同一路径会互相踩。这里先用
/// `create_new` 抢占旁路 marker 文件作为「回收权」，抢到后复核一次判定（期间没有
/// 其他进程能重建锁目录），只有仍是 Stale/Free 才 `remove_dir_all`，最后释放 marker。
/// marker 写入者若被强杀，下一个等待者按 pid 探活或宽限期清理 marker，因此 marker
/// 不会变成新的永久锁。
fn reclaim_stale_build_output_lock(lock_dir: &Path, reason: &str, holder: Option<&str>) -> bool {
    let marker_path = reclaim_marker_path(lock_dir);
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&marker_path)
    {
        Ok(mut marker) => {
            let _ = marker.write_all(std::process::id().to_string().as_bytes());
            let _ = marker.flush();
            drop(marker);
            let reclaimable = !matches!(
                observe_build_output_lock(lock_dir),
                BuildOutputLockObservation::Held { .. }
            );
            if reclaimable {
                let _ = fs::remove_dir_all(lock_dir);
            }
            let _ = fs::remove_file(&marker_path);
            if reclaimable && build_output_lock_diagnostics_enabled() {
                match holder {
                    // 诊断必须带上持有者 pid 与产物路径，否则运维无法定位是谁没放锁。
                    Some(holder) => eprintln!(
                        "note: 回收遗留的 ql 构建锁 `{}`（{}；{holder}）",
                        lock_dir.display(),
                        reason
                    ),
                    None => eprintln!(
                        "note: 回收遗留的 ql 构建锁 `{}`（{}）",
                        lock_dir.display(),
                        reason
                    ),
                }
            }
            reclaimable
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            // 另一个进程正在回收（或提交 marker 后崩溃）：清理死 marker 后重试。
            if reclaim_marker_holder_is_dead(&marker_path) {
                let _ = fs::remove_file(&marker_path);
            }
            false
        }
        Err(_) => false,
    }
}

fn reclaim_marker_holder_is_dead(marker_path: &Path) -> bool {
    let age = fs::metadata(marker_path)
        .ok()
        .and_then(|metadata| metadata.modified().ok())
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .unwrap_or_default();
    let Ok(contents) = fs::read_to_string(marker_path) else {
        return age >= BUILD_OUTPUT_LOCK_UNOWNED_GRACE;
    };
    let Ok(pid) = contents.trim().parse::<u32>() else {
        return age >= BUILD_OUTPUT_LOCK_UNOWNED_GRACE;
    };
    matches!(process_probe::probe_process(pid, 0), ProcessLiveness::Dead)
}

fn build_output_lock_diagnostics_enabled() -> bool {
    env::var(BUILD_OUTPUT_LOCK_DIAGNOSTICS_ENV)
        .map(|value| matches!(value.trim(), "1" | "true" | "yes"))
        .unwrap_or(false)
}

fn build_output_lock_timeout() -> Duration {
    env::var(BUILD_OUTPUT_LOCK_TIMEOUT_ENV)
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|millis| *millis > 0)
        .map(Duration::from_millis)
        .unwrap_or(BUILD_OUTPUT_LOCK_TIMEOUT)
}

fn format_build_output_lock_timeout(timeout: Duration) -> String {
    if timeout.as_secs() > 0 {
        format!("{}s", timeout.as_secs())
    } else {
        format!("{}ms", timeout.as_millis())
    }
}

fn build_output_lock_timeout_error(
    lock_path: &Path,
    artifact_path: &Path,
    timeout: Duration,
    holder: Option<&str>,
) -> BuildError {
    let holder = holder.map(str::to_owned).unwrap_or_else(|| {
        "holder unknown (legacy ql or owner metadata not written yet)".to_owned()
    });
    BuildError::Io {
        path: lock_path.to_path_buf(),
        error: io::Error::new(
            io::ErrorKind::WouldBlock,
            format!(
                "timed out waiting for ql build output lock after {} on `{}` for artifact `{}`; {holder} (set {} to change the wait)",
                format_build_output_lock_timeout(timeout),
                lock_path.display(),
                artifact_path.display(),
                BUILD_OUTPUT_LOCK_TIMEOUT_ENV
            ),
        ),
    }
}

impl BuildOutputLock {
    fn acquire(lock_path: PathBuf, artifact_path: PathBuf) -> Result<Self, BuildError> {
        if let Some(parent) = lock_path.parent() {
            fs::create_dir_all(parent).map_err(|error| BuildError::Io {
                path: parent.to_path_buf(),
                error,
            })?;
        }

        let timeout = build_output_lock_timeout();
        let started = Instant::now();
        let mut holder: Option<String> = None;
        loop {
            match fs::create_dir(&lock_path) {
                Ok(()) => {
                    let owner = BuildOutputLockOwner::for_current_process(&artifact_path);
                    // 持锁生命周期从这里开始；owner 写不出来就放弃本次加锁并清掉目录，
                    // 不留下「无法诊断的锁」。正常路径由 Drop 清理。
                    if let Err(error) = owner.write_to(&lock_path) {
                        let _ = fs::remove_dir(&lock_path);
                        return Err(BuildError::Io {
                            path: lock_path,
                            error,
                        });
                    }
                    return Ok(Self { lock_path });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    match observe_build_output_lock(&lock_path) {
                        BuildOutputLockObservation::Free => {}
                        BuildOutputLockObservation::Held { owner } => {
                            holder = owner.map(|owner| owner.describe()).or(holder);
                        }
                        BuildOutputLockObservation::Stale { owner, reason } => {
                            let holder_description =
                                owner.as_ref().map(BuildOutputLockOwner::describe);
                            holder = holder_description.clone().or(holder);
                            // 回收失败通常意味着别的进程正持有回收 marker，或刚好有人
                            // 抢到了锁：落回下一轮等待即可，不在这里重试。
                            let _ = reclaim_stale_build_output_lock(
                                &lock_path,
                                &reason,
                                holder_description.as_deref(),
                            );
                        }
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                    // 目录可能正好处于创建/删除窗口：短暂重试，超时后由统一诊断报出。
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    if let Some(parent) = lock_path.parent() {
                        fs::create_dir_all(parent).map_err(|error| BuildError::Io {
                            path: parent.to_path_buf(),
                            error,
                        })?;
                    }
                }
                Err(error) => {
                    return Err(BuildError::Io {
                        path: lock_path,
                        error,
                    });
                }
            }
            if started.elapsed() >= timeout {
                return Err(build_output_lock_timeout_error(
                    &lock_path,
                    &artifact_path,
                    timeout,
                    holder.as_deref(),
                ));
            }
            thread::sleep(BUILD_OUTPUT_LOCK_RETRY);
        }
    }
}

impl Drop for BuildOutputLock {
    fn drop(&mut self) {
        // 先删 owner 元数据再删目录：目录 mtime 变化会把「无 owner 遗留锁」的宽限期
        // 重新计时，缩小「刚释放的锁被误判为遗留锁」的窗口。
        let _ = fs::remove_file(self.lock_path.join(BUILD_OUTPUT_LOCK_OWNER_FILE));
        let _ = fs::remove_dir(&self.lock_path);
    }
}

pub fn acquire_build_output_locks(
    paths: impl IntoIterator<Item = PathBuf>,
) -> Result<Vec<BuildOutputLock>, BuildError> {
    // 不同产物名 sanitize 后可能映射到同一个锁路径：先按锁路径去重，否则同一个
    // 进程会对自己重复加锁而永久阻塞。
    let mut artifacts_by_lock = BTreeMap::new();
    for artifact in paths {
        artifacts_by_lock
            .entry(build_output_lock_path(&artifact))
            .or_insert(artifact);
    }
    let mut locks = Vec::with_capacity(artifacts_by_lock.len());
    for (lock_path, artifact_path) in artifacts_by_lock {
        locks.push(BuildOutputLock::acquire(lock_path, artifact_path)?);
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
        | RuntimeCapability::Mmio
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
        RuntimeCapability::Mmio => {
            Some("memory-mapped I/O access requires a build that can link the ql-runtime ABI v1.5+")
        }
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
    keep_codegen: bool,
) -> Result<Option<PathBuf>, BuildError> {
    run_ir_to_final_artifact(
        output_path,
        ir,
        toolchain_options,
        keep_codegen,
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
    keep_codegen: bool,
) -> Result<Option<PathBuf>, BuildError> {
    run_ir_to_final_artifact(
        output_path,
        ir,
        toolchain_options,
        keep_codegen,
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
    keep_codegen: bool,
    emit: impl FnOnce(&DiscoveredToolchain, &ToolchainEmissionWorkspace) -> Result<(), ToolchainError>,
) -> Result<Option<PathBuf>, BuildError> {
    let workspace = ToolchainEmissionWorkspace::without_object(output_path)
        .map_err(|error| staged_workspace_error(output_path, error))?;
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

    workspace.promote_to_output(output_path, keep_codegen)
}

fn build_executable_file(
    output_path: &Path,
    ir: &str,
    additional_link_inputs: &[PathBuf],
    toolchain_options: &ToolchainOptions,
    keep_codegen: bool,
) -> Result<Option<PathBuf>, BuildError> {
    let platform = toolchain_options.platform.unwrap_or_default();
    if platform.is_bare_metal() {
        return build_bare_executable_file(
            output_path,
            ir,
            additional_link_inputs,
            toolchain_options,
            &platform,
            keep_codegen,
        );
    }

    run_object_backed_final_artifact(
        output_path,
        ir,
        toolchain_options,
        keep_codegen,
        |_, _| Ok(()),
        |toolchain, workspace| {
            // 宿主 exe 默认带一张显式的 16 MiB 主线程栈（PE 默认只有 2 MiB）；
            // 用户 `--link-arg` 自带栈参数时让给用户。裸机与静态库/动态库路径不走这里。
            let link_args = toolchain.host_executable_link_arguments(
                toolchain_options.host_stack_bytes,
                &toolchain_options.link_args,
            );
            toolchain.link_object_to_executable_with_inputs(
                workspace.intermediate_object(),
                &workspace.temp_output_path,
                additional_link_inputs,
                &link_args,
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
    keep_codegen: bool,
) -> Result<Option<PathBuf>, BuildError> {
    let workspace = ToolchainEmissionWorkspace::with_object(output_path)
        .map_err(|error| staged_workspace_error(output_path, error))?;
    fs::write(&workspace.intermediate_ir, ir).map_err(|error| BuildError::Io {
        path: workspace.intermediate_ir.clone(),
        error,
    })?;

    // 启动垫片与链接脚本都是驱动内嵌的源码，链接前落到暂存目录编译成对象文件；
    // 链接完成后整个暂存目录由 promote/失败路径处理（产物里不应留下中间文件）。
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
        Ok(()) => workspace.promote_to_output(output_path, keep_codegen),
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
    keep_codegen: bool,
) -> Result<Option<PathBuf>, BuildError> {
    run_object_backed_final_artifact(
        output_path,
        ir,
        toolchain_options,
        keep_codegen,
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
    keep_codegen: bool,
) -> Result<Option<PathBuf>, BuildError> {
    run_object_backed_final_artifact(
        output_path,
        ir,
        toolchain_options,
        keep_codegen,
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
    keep_codegen: bool,
    prepare: impl FnOnce(&DiscoveredToolchain, &ToolchainEmissionWorkspace) -> Result<(), BuildError>,
    emit: impl FnOnce(&DiscoveredToolchain, &ToolchainEmissionWorkspace) -> Result<(), ToolchainError>,
) -> Result<Option<PathBuf>, BuildError> {
    let workspace = ToolchainEmissionWorkspace::with_object(output_path)
        .map_err(|error| staged_workspace_error(output_path, error))?;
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

    workspace.promote_to_output(output_path, keep_codegen)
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

fn create_codegen_staging_dir(output_path: &Path) -> io::Result<PathBuf> {
    let output_dir = output_path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(output_dir)?;
    let temp_root = output_dir.join(CODEGEN_TEMP_DIR_NAME);
    fs::create_dir_all(&temp_root)?;
    sweep_stale_codegen_staging_dirs(&temp_root, CODEGEN_STAGING_STALE_AGE);

    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be after unix epoch")
        .as_nanos();
    for attempt in 0..64_u32 {
        let name = if attempt == 0 {
            format!("{pid}.{nanos}")
        } else {
            format!("{pid}.{nanos}.{attempt}")
        };
        let candidate = temp_root.join(name);
        match fs::create_dir(&candidate) {
            Ok(()) => return Ok(candidate),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not allocate a unique codegen staging directory",
    ))
}

/// 清扫 `<output_dir>/.tmp` 下遗留的「每构建」暂存目录。
///
/// 目录名是 `<pid>.<nanos>[.<n>]`：
/// - 其它进程的 pid 已退出（或 pid 被复用）即回收；
/// - 本进程自己的目录只有在明显陈旧（`stale_age`，远大于单次构建）时才回收，避免
///   同一进程内并行构建不同目标时误删兄弟目录；
/// - 无法判定存活的（`ProcessLiveness::Unknown`）保守保留。
fn sweep_stale_codegen_staging_dirs(temp_root: &Path, stale_age: Duration) {
    let Ok(entries) = fs::read_dir(temp_root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(pid) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.split('.').next())
            .and_then(|pid| pid.parse::<u32>().ok())
        else {
            continue;
        };
        let stale = if pid == std::process::id() {
            fs::metadata(&path)
                .and_then(|metadata| metadata.modified())
                .ok()
                .and_then(|modified| SystemTime::now().duration_since(modified).ok())
                .is_some_and(|age| age >= stale_age)
        } else {
            matches!(process_probe::process_exists(pid), ProcessLiveness::Dead)
        };
        if stale {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

fn final_artifact_temp_path(intermediate_dir: &Path, output_path: &Path) -> PathBuf {
    let extension = output_path
        .extension()
        .and_then(|extension| extension.to_str())
        .filter(|extension| !extension.is_empty())
        .unwrap_or("artifact");
    intermediate_artifact_path(intermediate_dir, output_path, extension)
}

fn intermediate_artifact_path(
    intermediate_dir: &Path,
    output_path: &Path,
    extension: &str,
) -> PathBuf {
    let stem = output_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .unwrap_or("module");
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock should be after unix epoch")
        .as_nanos();
    intermediate_dir.join(format!("{stem}.{unique}.codegen.{extension}"))
}

fn staged_workspace_error(output_path: &Path, error: io::Error) -> BuildError {
    BuildError::Io {
        path: output_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| output_path.to_path_buf()),
        error,
    }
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

    use super::{
        BUILD_OUTPUT_LOCK_OWNER_FILE, BUILD_OUTPUT_LOCK_TIMEOUT_ENV, BuildOutputLockObservation,
        BuildOutputLockOwner, acquire_build_output_locks, build_output_lock_path,
        build_output_lock_timeout_error, observe_build_output_lock,
    };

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

    fn spawn_and_reap_short_lived_process() -> u32 {
        #[cfg(windows)]
        let mut command = {
            let mut command = std::process::Command::new("cmd");
            command.args(["/C", "exit"]);
            command
        };
        #[cfg(unix)]
        let mut command = {
            let mut command = std::process::Command::new("sh");
            command.args(["-c", "true"]);
            command
        };
        #[cfg(not(any(windows, unix)))]
        compile_error!("lock liveness tests need a short-lived child process on this platform");
        let mut child = command.spawn().expect("spawn short-lived process");
        let pid = child.id();
        child.wait().expect("reap short-lived process");
        pid
    }

    #[test]
    fn owner_metadata_roundtrips_pid_and_artifact() {
        let dir = TestDir::new("ql-driver-output-lock-owner");
        let artifact = dir.path().join("target/ql/debug/lib.core.lib");
        let lock_dim = dir.path().join("lock");
        fs::create_dir_all(&lock_dim).expect("create lock directory");
        let owner = BuildOutputLockOwner::for_current_process(&artifact);
        owner.write_to(&lock_dim).expect("write owner metadata");

        let observed = BuildOutputLockOwner::read_from(&lock_dim).expect("read owner metadata");
        assert_eq!(observed.pid, std::process::id());
        assert_eq!(observed.artifact_path, artifact);
        assert!(
            observed
                .describe()
                .contains(&format!("pid={}", std::process::id()))
        );
    }

    #[test]
    fn stale_lock_from_dead_process_is_reclaimed() {
        let dir = TestDir::new("ql-driver-output-lock-stale");
        let artifact = dir.path().join("target/ql/debug/lib.core.lib");
        let lock_path = build_output_lock_path(&artifact);
        fs::create_dir_all(&lock_path).expect("create stale lock directory");
        let dead_pid = spawn_and_reap_short_lived_process();
        fs::write(
            lock_path.join(BUILD_OUTPUT_LOCK_OWNER_FILE),
            format!(
                "pid={dead_pid}\nprocess_start=0\ncreated_unix=0\nartifact={}\n",
                artifact.display()
            ),
        )
        .expect("write stale owner metadata");

        let locks = acquire_build_output_locks(vec![artifact])
            .expect("stale lock from a dead process should be reclaimed");
        assert!(lock_path.is_dir(), "reclaimed lock should be re-acquired");
        drop(locks);
        assert!(
            !lock_path.exists(),
            "lock directory should be removed on drop"
        );
    }

    #[test]
    fn fresh_unowned_lock_directory_is_not_reclaimed() {
        let dir = TestDir::new("ql-driver-output-lock-unowned");
        let artifact = dir.path().join("target/ql/debug/lib.core.lib");
        let lock_path = build_output_lock_path(&artifact);
        fs::create_dir_all(&lock_path).expect("create unowned lock directory");
        assert!(
            matches!(
                observe_build_output_lock(&lock_path),
                BuildOutputLockObservation::Held { .. }
            ),
            "a fresh lock directory without owner metadata must not be treated as stale"
        );

        let (done_tx, done_rx) = mpsc::channel();
        let worker_artifact = artifact.clone();
        let worker = thread::spawn(move || {
            let _locks =
                acquire_build_output_locks(vec![worker_artifact]).expect("acquire after release");
            done_tx.send(()).expect("send done");
        });
        assert!(
            done_rx.recv_timeout(Duration::from_millis(150)).is_err(),
            "acquisition must wait while an unowned lock is inside its grace window"
        );
        fs::remove_dir_all(&lock_path).expect("release unowned lock from the test");
        done_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("worker should acquire the lock once it is released");
        worker.join().expect("worker should finish");
    }

    #[test]
    fn artifacts_mapping_to_the_same_lock_path_do_not_self_deadlock() {
        let dir = TestDir::new("ql-driver-output-lock-collision");
        let first = dir.path().join("target/ql/debug/a:b.lib");
        let second = dir.path().join("target/ql/debug/a?b.lib");
        assert_eq!(
            build_output_lock_path(&first),
            build_output_lock_path(&second)
        );

        let locks = acquire_build_output_locks(vec![first, second])
            .expect("colliding lock paths must be deduplicated");
        assert_eq!(
            locks.len(),
            1,
            "one lock should guard both colliding artifacts"
        );
        drop(locks);
        assert!(!build_output_lock_path(&dir.path().join("target/ql/debug/a:b.lib")).exists());
    }

    #[test]
    fn timeout_error_reports_holder_pid_and_artifact() {
        let dir = TestDir::new("ql-driver-output-lock-timeout");
        let artifact = dir.path().join("main.exe");
        let lock_path = build_output_lock_path(&artifact);
        let owner = BuildOutputLockOwner::for_current_process(&artifact);
        let error = build_output_lock_timeout_error(
            &lock_path,
            &artifact,
            Duration::from_millis(250),
            Some(owner.describe().as_str()),
        );
        let message = match error {
            super::BuildError::Io { error, .. } => error.to_string(),
            other => panic!("unexpected build error: {other:?}"),
        };
        assert!(
            message.contains("timed out waiting for ql build output lock"),
            "{message}"
        );
        assert!(message.contains("250ms"), "{message}");
        assert!(
            message.contains(&format!("pid={}", std::process::id())),
            "{message}"
        );
        assert!(message.contains("main.exe"), "{message}");
        assert!(message.contains(BUILD_OUTPUT_LOCK_TIMEOUT_ENV), "{message}");
    }
}

#[cfg(test)]
#[path = "build/tests.rs"]
mod tests;
