use std::env;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Linker convention used to export symbols from a Windows dynamic library.
///
/// MSVC-style linkers accept `/EXPORT:<symbol>`, while MinGW-style `ld` treats
/// such an argument as an input file name and fails with
/// `ld: cannot find /EXPORT:<symbol>`. MinGW `ld` instead imports a module
/// definition file (`.def`) whose `EXPORTS` section lists the symbols.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowsDynamicLibraryExportStyle {
    Msvc,
    MinGw,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramInvocation {
    pub program: PathBuf,
    pub args_prefix: Vec<String>,
}

impl ProgramInvocation {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args_prefix: Vec::new(),
        }
    }

    pub fn with_args_prefix<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args_prefix = args.into_iter().map(Into::into).collect();
        self
    }

    fn display_name(&self) -> String {
        self.program.display().to_string()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiverFlavor {
    Ar,
    Lib,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiverInvocation {
    pub program: ProgramInvocation,
    pub flavor: ArchiverFlavor,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolchainOptions {
    pub clang: Option<ProgramInvocation>,
    pub archiver: Option<ArchiverInvocation>,
    /// 目标平台；`None` 等价于宿主（保持引入平台前的行为与命令字面量不变）。
    pub platform: Option<crate::platform::Platform>,
    /// 裸机链接器（ELF flavor 的 lld）；`None` 时自动发现。
    pub linker: Option<ProgramInvocation>,
    /// 自定义链接脚本；裸机默认用驱动内嵌的模板。
    pub linker_script: Option<std::path::PathBuf>,
    /// 追加给链接器的参数（对应 CLI 的 `--link-arg`）。
    pub link_args: Vec<String>,
    /// 宿主可执行文件的主线程栈预留字节数（对应 CLI 的 `--stack-size`）。
    ///
    /// `None` 使用 [`DEFAULT_HOST_EXECUTABLE_STACK_BYTES`]；`Some(0)` 表示不覆盖
    /// 链接器默认值（Windows PE 上是 2 MiB）。只影响宿主可执行文件，静态库、
    /// 动态库与裸机目标完全不传这个参数。
    pub host_stack_bytes: Option<u64>,
}

/// 宿主可执行文件默认的主线程栈预留字节数（16 MiB）。
///
/// PE 头里的默认 `SizeOfStackReserve` 只有 2 MiB，前端自举、大递归测试这类深栈
/// 程序会在默认栈上随机 `0xC00000FD`（R5）。宿主 exe 链接时默认显式抬到这个值，
/// 可用 `ql build --stack-size` 覆盖，或在 `--link-arg` 里自带栈参数让给用户。
pub const DEFAULT_HOST_EXECUTABLE_STACK_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredToolchain {
    clang: ProgramInvocation,
    archiver: Option<ArchiverInvocation>,
}

impl DiscoveredToolchain {
    pub fn clang(&self) -> &ProgramInvocation {
        &self.clang
    }

    pub fn archiver(&self) -> Option<&ArchiverInvocation> {
        self.archiver.as_ref()
    }

    pub fn ensure_archiver_available(&self) -> Result<(), ToolchainError> {
        if self.archiver.is_some() {
            Ok(())
        } else {
            Err(missing_archiver_error())
        }
    }

    pub fn compile_llvm_ir_to_object(
        &self,
        input_ir: &Path,
        output_object: &Path,
    ) -> Result<(), ToolchainError> {
        self.compile_llvm_ir_to_object_for_platform(
            input_ir,
            output_object,
            &crate::platform::Platform::host(),
        )
    }

    /// 按目标平台编译 IR。宿主不追加任何参数，因此产出的命令与 S5 之前逐字一致。
    pub fn compile_llvm_ir_to_object_for_platform(
        &self,
        input_ir: &Path,
        output_object: &Path,
        platform: &crate::platform::Platform,
    ) -> Result<(), ToolchainError> {
        let mut args = platform.clang_target_arguments();
        args.extend([
            "-c".to_owned(),
            "-x".to_owned(),
            "ir".to_owned(),
            input_ir.display().to_string(),
            "-o".to_owned(),
            output_object.display().to_string(),
        ]);
        self.run_clang(args)
    }

    pub fn compile_llvm_ir_to_assembly(
        &self,
        input_ir: &Path,
        output_assembly: &Path,
    ) -> Result<(), ToolchainError> {
        self.compile_llvm_ir_to_assembly_for_platform(
            input_ir,
            output_assembly,
            &crate::platform::Platform::host(),
        )
    }

    /// 按目标平台把 IR 汇编成 `.s`。
    pub fn compile_llvm_ir_to_assembly_for_platform(
        &self,
        input_ir: &Path,
        output_assembly: &Path,
        platform: &crate::platform::Platform,
    ) -> Result<(), ToolchainError> {
        let mut args = platform.clang_target_arguments();
        args.extend([
            "-S".to_owned(),
            "-x".to_owned(),
            "ir".to_owned(),
            input_ir.display().to_string(),
            "-o".to_owned(),
            output_assembly.display().to_string(),
        ]);
        self.run_clang(args)
    }

    /// 编译启动垫片的 C 源码。垫片永远按目标平台编译（裸机不链接宿主 libc）。
    pub fn compile_c_to_object(
        &self,
        source: &Path,
        output_object: &Path,
        platform: &crate::platform::Platform,
    ) -> Result<(), ToolchainError> {
        let mut args = platform.clang_target_arguments();
        args.extend([
            "-c".to_owned(),
            source.display().to_string(),
            "-o".to_owned(),
            output_object.display().to_string(),
        ]);
        self.run_clang(args)
    }

    /// 裸机可执行文件：obj + 启动垫片对象，经 clang 驱动按给定 lld 与链接脚本链接。
    ///
    /// 不追加宿主平台库（Windows 的 ws2_32 等在裸机上没有意义）；`-nostdlib` 已在
    /// [`Platform::clang_target_arguments`] 里给出。
    pub fn link_bare_executable(
        &self,
        input_object: &Path,
        output_executable: &Path,
        additional_inputs: &[PathBuf],
        platform: &crate::platform::Platform,
        linker: &ProgramInvocation,
        linker_script: &Path,
        link_args: &[String],
    ) -> Result<(), ToolchainError> {
        if !linker.args_prefix.is_empty() {
            return Err(ToolchainError::InvocationFailed {
                program: linker.display_name(),
                status: None,
                stderr: crate::platform::LINKER_PREFIX_UNSUPPORTED.to_owned(),
            });
        }
        let mut args = platform.clang_target_arguments();
        args.push(format!("--ld-path={}", linker.program.display()));
        args.push(format!("-Wl,--script={}", linker_script.display()));
        args.push("-Wl,--entry=Reset_Handler".to_owned());
        args.push("-Wl,--gc-sections".to_owned());
        args.push(input_object.display().to_string());
        args.extend(
            additional_inputs
                .iter()
                .map(|path| path.display().to_string()),
        );
        args.extend(link_args.iter().cloned());
        args.push("-o".to_owned());
        args.push(output_executable.display().to_string());
        self.run_clang(args)
    }

    pub fn link_object_to_executable(
        &self,
        input_object: &Path,
        output_executable: &Path,
    ) -> Result<(), ToolchainError> {
        self.link_object_to_executable_with_inputs(input_object, output_executable, &[], &[])
    }

    /// 链接宿主可执行文件。
    ///
    /// `link_args` 来自 `ql build --link-arg`，逐字转发给底层链接器（经 clang 的
    /// `-Xlinker`）：例如 MSVC 链接器的 `/STACK:8388608`、GNU ld 的
    /// `--stack=8388608`。参数为空时命令与 接线前逐字一致。
    pub fn link_object_to_executable_with_inputs(
        &self,
        input_object: &Path,
        output_executable: &Path,
        additional_inputs: &[PathBuf],
        link_args: &[String],
    ) -> Result<(), ToolchainError> {
        let args = executable_link_arguments(
            input_object,
            output_executable,
            additional_inputs,
            link_args,
        );
        self.run_clang(args)
    }

    /// 宿主可执行文件的主线程栈预留参数。
    ///
    /// Windows PE 头默认 `SizeOfStackReserve` 只有 2 MiB，前端自举、大递归测试会在
    /// 默认栈上随机 `0xC00000FD`（R5）。这里按本机 clang 实际使用的链接器家族给出
    /// 显式栈参数；非 Windows 宿主、`host_stack_bytes == Some(0)`（恢复链接器默认）
    /// 时不返回参数。裸机入口走 [`Self::link_bare_executable`]，不受影响。
    pub fn host_executable_stack_argument(&self, host_stack_bytes: Option<u64>) -> Option<String> {
        if !cfg!(windows) {
            return None;
        }
        let stack_bytes = match host_stack_bytes {
            Some(0) => return None,
            Some(bytes) => bytes,
            None => DEFAULT_HOST_EXECUTABLE_STACK_BYTES,
        };
        let style = self.windows_dynamic_library_export_style();
        Some(windows_stack_link_argument(style, stack_bytes))
    }

    /// 宿主可执行文件的最终链接参数：默认栈参数在前，`--link-arg` 按原顺序在后。
    ///
    /// 用户在 `--link-arg` 里显式给了栈参数时完全让给用户（用于临时调大或调回
    /// 链接器默认），不再注入默认值；其余参数顺序与接线前保持一致。
    pub fn host_executable_link_arguments(
        &self,
        host_stack_bytes: Option<u64>,
        link_args: &[String],
    ) -> Vec<String> {
        let mut args = Vec::with_capacity(link_args.len() + 1);
        if !has_explicit_stack_link_argument(link_args) {
            if let Some(stack_argument) = self.host_executable_stack_argument(host_stack_bytes) {
                args.push(stack_argument);
            }
        }
        args.extend(link_args.iter().cloned());
        args
    }

    pub fn link_object_to_dynamic_library(
        &self,
        input_object: &Path,
        output_dynamic_library: &Path,
        exported_symbols: &[String],
    ) -> Result<(), ToolchainError> {
        self.link_object_to_dynamic_library_with_inputs(
            input_object,
            output_dynamic_library,
            exported_symbols,
            &[],
        )
    }

    pub fn link_object_to_dynamic_library_with_inputs(
        &self,
        input_object: &Path,
        output_dynamic_library: &Path,
        exported_symbols: &[String],
        additional_inputs: &[PathBuf],
    ) -> Result<(), ToolchainError> {
        let mut args = if cfg!(target_os = "macos") {
            vec!["-dynamiclib".to_owned()]
        } else {
            vec!["-shared".to_owned()]
        };
        args.push(input_object.display().to_string());
        args.extend(
            additional_inputs
                .iter()
                .map(|path| path.display().to_string()),
        );
        if !additional_inputs.is_empty() {
            push_windows_platform_libraries(&mut args);
        }
        args.push("-o".to_owned());
        args.push(output_dynamic_library.display().to_string());

        let export_module_definition =
            self.windows_export_arguments(&mut args, output_dynamic_library, exported_symbols)?;

        let result = self.run_clang(args);
        if let Some(path) = export_module_definition {
            let _ = fs::remove_file(path);
        }
        result
    }

    /// Adds the linker arguments that mark `exported_symbols` as dynamic-library exports.
    ///
    /// Returns the generated module definition file when the active toolchain needs
    /// one, so the caller can delete it after the link finishes.
    fn windows_export_arguments(
        &self,
        args: &mut Vec<String>,
        output_dynamic_library: &Path,
        exported_symbols: &[String],
    ) -> Result<Option<PathBuf>, ToolchainError> {
        if !cfg!(windows) || exported_symbols.is_empty() {
            return Ok(None);
        }

        match self.windows_dynamic_library_export_style() {
            WindowsDynamicLibraryExportStyle::Msvc => {
                for symbol in exported_symbols {
                    args.push("-Xlinker".to_owned());
                    args.push(format!("/EXPORT:{symbol}"));
                }
                Ok(None)
            }
            WindowsDynamicLibraryExportStyle::MinGw => {
                let definition_path =
                    dynamic_library_export_definition_path(output_dynamic_library);
                let rendered = render_module_definition_exports(exported_symbols);
                fs::write(&definition_path, rendered).map_err(|error| {
                    ToolchainError::InvocationFailed {
                        program: definition_path.display().to_string(),
                        status: None,
                        stderr: format!(
                            "failed to write dynamic-library module definition file: {error}"
                        ),
                    }
                })?;
                args.push(definition_path.display().to_string());
                Ok(Some(definition_path))
            }
        }
    }

    fn windows_dynamic_library_export_style(&self) -> WindowsDynamicLibraryExportStyle {
        if let Some(style) = self
            .probe_target_triple()
            .and_then(|triple| windows_export_style_from_target_triple(&triple))
        {
            return style;
        }
        windows_export_style_from_program_path(&self.clang.program)
    }

    fn probe_target_triple(&self) -> Option<String> {
        let mut command = Command::new(&self.clang.program);
        command.args(&self.clang.args_prefix);
        command.arg("-print-target-triple");
        let output = command.output().ok()?;
        if !output.status.success() {
            return None;
        }
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if stdout.is_empty() {
            None
        } else {
            Some(stdout)
        }
    }

    pub fn archive_object_to_static_library(
        &self,
        input_object: &Path,
        output_static_library: &Path,
    ) -> Result<(), ToolchainError> {
        let Some(archiver) = &self.archiver else {
            return Err(missing_archiver_error());
        };

        match archiver.flavor {
            ArchiverFlavor::Ar => self.run_program(
                &archiver.program,
                [
                    "rcs".to_owned(),
                    output_static_library.display().to_string(),
                    input_object.display().to_string(),
                ],
            ),
            ArchiverFlavor::Lib => self.run_program(
                &archiver.program,
                [
                    "/NOLOGO".to_owned(),
                    format!("/OUT:{}", output_static_library.display()),
                    input_object.display().to_string(),
                ],
            ),
        }
    }

    fn run_clang<I, S>(&self, args: I) -> Result<(), ToolchainError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.run_program(&self.clang, args)
    }

    fn run_program<I, S>(
        &self,
        invocation: &ProgramInvocation,
        args: I,
    ) -> Result<(), ToolchainError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut command = Command::new(&invocation.program);
        command.args(&invocation.args_prefix);
        command.args(args.into_iter().map(Into::into));

        let output = command
            .output()
            .map_err(|error| ToolchainError::InvocationFailed {
                program: invocation.display_name(),
                status: None,
                stderr: format!("failed to spawn toolchain process: {error}"),
            })?;

        if output.status.success() {
            Ok(())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            Err(ToolchainError::InvocationFailed {
                program: invocation.display_name(),
                status: output.status.code(),
                stderr,
            })
        }
    }
}

/// 装配宿主可执行文件的 clang 参数。
///
/// 顺序与接线前逐字一致：输入目标文件、附加链接输入、Windows 平台库（仅当有
/// 附加输入）、`--link-arg` 透传参数、`-o`、输出路径。`link_args` 为空时产出的
/// 参数与接线前完全相同。
fn executable_link_arguments(
    input_object: &Path,
    output_executable: &Path,
    additional_inputs: &[PathBuf],
    link_args: &[String],
) -> Vec<String> {
    let mut args = vec![input_object.display().to_string()];
    args.extend(
        additional_inputs
            .iter()
            .map(|path| path.display().to_string()),
    );
    // 外部链接输入通常是 Rust 产出的 staticlib（例如 ql-runtime 的 fiber 调度器）。
    // Rust 标准库会引用 Windows 平台库（Winsock、用户环境、加密、NTDLL 等），
    // 这些依赖不会出现在 QL 自己生成的 COFF 目标文件里，因此需要在最终链接时补齐。
    // 对只链接 QL 目标的既有用例，不引入额外平台库，保持链接行为不变。
    if !additional_inputs.is_empty() {
        push_windows_platform_libraries(&mut args);
    }
    push_link_arguments(&mut args, link_args);
    args.push("-o".to_owned());
    args.push(output_executable.display().to_string());
    args
}

/// 把 `ql build --link-arg` 的值交给系统链接器。
///
/// 宿主可执行文件经 clang 驱动链接，直接追加 `/STACK:8388608` 这样的原始参数会被
/// clang 当成输入文件（`clang: error: no such file or directory`），所以除已经写成
/// clang 转发形式（`-Wl,...`）的参数外，其余参数都用 `-Xlinker` 逐字转发，由底层
/// 链接器（MSVC `link.exe`、GNU `ld`、`lld`）决定生效或报错。
fn push_link_arguments(args: &mut Vec<String>, link_args: &[String]) {
    for link_arg in link_args {
        if link_arg.starts_with("-Wl,") {
            args.push(link_arg.clone());
        } else {
            args.push("-Xlinker".to_owned());
            args.push(link_arg.clone());
        }
    }
}

/// Windows 链接器的显式主线程栈参数写法。
///
/// MSVC `link.exe` 用 `/STACK:<bytes>`，GNU `ld`（MinGW clang 的默认链接器）用
/// `--stack=<bytes>`；两者都经 [`push_link_arguments`] 的 `-Xlinker` 逐字转发。
fn windows_stack_link_argument(
    style: WindowsDynamicLibraryExportStyle,
    stack_bytes: u64,
) -> String {
    match style {
        WindowsDynamicLibraryExportStyle::Msvc => format!("/STACK:{stack_bytes}"),
        WindowsDynamicLibraryExportStyle::MinGw => format!("--stack={stack_bytes}"),
    }
}

/// 判断用户是否已在 `--link-arg` 里自带栈参数。
///
/// 同时识别 clang 转发形式（`-Wl,--stack,8388608`）、裸 GNU 形式
/// （`--stack=8388608`）与 MSVC 形式（`/STACK:8388608`）：用户显式设置优先，
/// 避免默认值与用户参数重复（重复的栈参数会让链接器报错）。
fn has_explicit_stack_link_argument(link_args: &[String]) -> bool {
    link_args.iter().any(|link_arg| {
        let argument = link_arg.to_ascii_lowercase();
        argument.starts_with("/stack") || argument.contains("--stack")
    })
}

/// 追加 Windows 平台库，供外部 staticlib（Rust 运行时）解析其 std 的导入符号。
///
/// 这些库只在实际引用到相应符号时才会被链接器拉入，因此对既有纯 QL
/// 程序没有行为影响；非 Windows 目标上完全不追加。
fn push_windows_platform_libraries(args: &mut Vec<String>) {
    if !cfg!(windows) {
        return;
    }
    for library in [
        "-lws2_32",
        "-luserenv",
        "-lbcrypt",
        "-lntdll",
        "-ladvapi32",
        "-lole32",
        "-loleaut32",
        "-lpsapi",
        "-ldbghelp",
        "-lshell32",
    ] {
        args.push(library.to_owned());
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolchainError {
    NotFound {
        tool: &'static str,
        hint: String,
    },
    InvocationFailed {
        program: String,
        status: Option<i32>,
        stderr: String,
    },
}

impl fmt::Display for ToolchainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound { tool, hint } => {
                write!(f, "required toolchain `{tool}` was not found; {hint}")
            }
            Self::InvocationFailed {
                program,
                status,
                stderr,
            } => {
                write!(f, "toolchain `{program}` failed")?;
                if let Some(status) = status {
                    write!(f, " with exit code {status}")?;
                }
                if !stderr.is_empty() {
                    write!(f, ": {stderr}")?;
                }
                Ok(())
            }
        }
    }
}

pub fn discover_toolchain(
    options: &ToolchainOptions,
) -> Result<DiscoveredToolchain, ToolchainError> {
    let clang = discover_clang(options)?;
    let archiver = discover_archiver(options);

    Ok(DiscoveredToolchain { clang, archiver })
}

/// 发现裸机链接器（ELF flavor 的 lld）。
///
/// 顺序：`ToolchainOptions::linker` → `QLANG_LLD` → rustup 自带的 `rust-lld`
/// （clang 用 `--ld-path` 时按文件名判断 flavor，必须复制成 `ld.lld`）→ PATH 上的
/// `ld.lld`。mingw 发行版的 `ld.lld` 可能不是 ELF flavor（S5 design plan P-13），
/// 所以 rustup 产物优先于 PATH。
pub fn discover_bare_linker(
    options: &ToolchainOptions,
    scratch_dir: &Path,
) -> Result<ProgramInvocation, ToolchainError> {
    if let Some(linker) = &options.linker {
        return Ok(linker.clone());
    }

    if let Ok(override_path) = env::var("QLANG_LLD") {
        let trimmed = override_path.trim();
        if !trimmed.is_empty() {
            return Ok(ProgramInvocation::new(trimmed));
        }
    }

    if let Some(rust_lld) = find_rust_lld() {
        let copied = scratch_dir.join(if cfg!(windows) {
            "ld.lld.exe"
        } else {
            "ld.lld"
        });
        fs::copy(&rust_lld, &copied).map_err(|error| ToolchainError::InvocationFailed {
            program: rust_lld.display().to_string(),
            status: None,
            stderr: format!("failed to stage rust-lld for the bare-metal link: {error}"),
        })?;
        return Ok(ProgramInvocation::new(copied));
    }

    find_program_on_path(&["ld.lld"])
        .map(ProgramInvocation::new)
        .ok_or_else(|| ToolchainError::NotFound {
            tool: "ld.lld",
            hint: "install an ELF lld (`rustup component add llvm-tools` provides rust-lld) \
                or point QLANG_LLD at one"
                .to_owned(),
        })
}

/// 在 rustup 工具链里找 `rust-lld`（随 llvm-tools 组件安装）。
fn find_rust_lld() -> Option<PathBuf> {
    let rustup_home = env::var_os("RUSTUP_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join(".rustup")))
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".rustup")))?;
    let toolchains = rustup_home.join("toolchains");
    let executable = if cfg!(windows) {
        "rust-lld.exe"
    } else {
        "rust-lld"
    };

    let mut candidates = Vec::new();
    for toolchain in fs::read_dir(&toolchains).ok()?.flatten() {
        let rustlib = toolchain.path().join("lib").join("rustlib");
        let Ok(targets) = fs::read_dir(&rustlib) else {
            continue;
        };
        for target in targets.flatten() {
            let candidate = target.path().join("bin").join(executable);
            if candidate.is_file() {
                candidates.push(candidate);
            }
        }
    }
    candidates.sort();
    candidates.pop()
}

fn discover_clang(options: &ToolchainOptions) -> Result<ProgramInvocation, ToolchainError> {
    if let Some(clang) = &options.clang {
        return Ok(clang.clone());
    }

    if let Ok(override_path) = env::var("QLANG_CLANG") {
        let trimmed = override_path.trim();
        if !trimmed.is_empty() {
            return Ok(ProgramInvocation::new(trimmed));
        }
    }

    find_program_on_path(&clang_candidates())
        .or_else(discover_clang_in_common_windows_locations)
        .map(ProgramInvocation::new)
        .ok_or_else(|| ToolchainError::NotFound {
            tool: "clang",
            hint: missing_clang_hint(),
        })
}

fn discover_archiver(options: &ToolchainOptions) -> Option<ArchiverInvocation> {
    if let Some(archiver) = &options.archiver {
        return Some(archiver.clone());
    }

    if let Ok(override_path) = env::var("QLANG_AR") {
        let trimmed = override_path.trim();
        if !trimmed.is_empty() {
            let program = ProgramInvocation::new(trimmed);
            let style_override = env::var("QLANG_AR_STYLE").ok();
            return Some(ArchiverInvocation {
                flavor: archiver_flavor_from_override(&program.program, style_override.as_deref()),
                program,
            });
        }
    }

    find_named_program_on_path(&archiver_candidates())
        .map(|(program, flavor)| ArchiverInvocation {
            program: ProgramInvocation::new(program),
            flavor,
        })
        .or_else(discover_archiver_in_common_windows_locations)
}

fn find_program_on_path(candidates: &[&str]) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for directory in env::split_paths(&path_var) {
        for candidate in candidates {
            let path = directory.join(candidate);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

fn find_program_in_directories(candidates: &[&str], directories: &[PathBuf]) -> Option<PathBuf> {
    for directory in directories {
        for candidate in candidates {
            let path = directory.join(candidate);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

fn find_named_program_on_path(
    candidates: &[(&str, ArchiverFlavor)],
) -> Option<(PathBuf, ArchiverFlavor)> {
    let path_var = env::var_os("PATH")?;
    for directory in env::split_paths(&path_var) {
        for (candidate, flavor) in candidates {
            let path = directory.join(candidate);
            if path.is_file() {
                return Some((path, *flavor));
            }
        }
    }
    None
}

fn find_named_program_in_directories(
    candidates: &[(&str, ArchiverFlavor)],
    directories: &[PathBuf],
) -> Option<(PathBuf, ArchiverFlavor)> {
    for directory in directories {
        for (candidate, flavor) in candidates {
            let path = directory.join(candidate);
            if path.is_file() {
                return Some((path, *flavor));
            }
        }
    }
    None
}

fn clang_candidates() -> Vec<&'static str> {
    if cfg!(windows) {
        vec!["clang.exe", "clang.cmd", "clang.bat", "clang"]
    } else {
        vec!["clang"]
    }
}

fn archiver_candidates() -> Vec<(&'static str, ArchiverFlavor)> {
    if cfg!(windows) {
        vec![
            ("llvm-ar.exe", ArchiverFlavor::Ar),
            ("llvm-ar.cmd", ArchiverFlavor::Ar),
            ("llvm-ar.bat", ArchiverFlavor::Ar),
            ("llvm-ar", ArchiverFlavor::Ar),
            ("llvm-lib.exe", ArchiverFlavor::Lib),
            ("llvm-lib.cmd", ArchiverFlavor::Lib),
            ("llvm-lib.bat", ArchiverFlavor::Lib),
            ("llvm-lib", ArchiverFlavor::Lib),
            ("lib.exe", ArchiverFlavor::Lib),
            ("lib.cmd", ArchiverFlavor::Lib),
            ("lib.bat", ArchiverFlavor::Lib),
            ("lib", ArchiverFlavor::Lib),
        ]
    } else {
        vec![("llvm-ar", ArchiverFlavor::Ar), ("ar", ArchiverFlavor::Ar)]
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct WindowsToolchainRoots {
    scoop: Option<PathBuf>,
    user_profile: Option<PathBuf>,
    local_appdata: Option<PathBuf>,
    program_files: Option<PathBuf>,
    program_files_x86: Option<PathBuf>,
}

impl WindowsToolchainRoots {
    fn from_env() -> Self {
        Self {
            scoop: env::var_os("SCOOP").map(PathBuf::from),
            user_profile: env::var_os("USERPROFILE").map(PathBuf::from),
            local_appdata: env::var_os("LOCALAPPDATA").map(PathBuf::from),
            program_files: env::var_os("ProgramFiles").map(PathBuf::from),
            program_files_x86: env::var_os("ProgramFiles(x86)").map(PathBuf::from),
        }
    }
}

fn push_unique_path(paths: &mut Vec<PathBuf>, path: PathBuf) {
    if !paths.iter().any(|existing| existing == &path) {
        paths.push(path);
    }
}

fn windows_llvm_bin_dirs_from_roots(roots: &WindowsToolchainRoots) -> Vec<PathBuf> {
    let mut directories = Vec::new();
    if let Some(scoop) = &roots.scoop {
        push_unique_path(
            &mut directories,
            scoop.join("apps").join("llvm").join("current").join("bin"),
        );
    }
    if let Some(user_profile) = &roots.user_profile {
        push_unique_path(
            &mut directories,
            user_profile
                .join("scoop")
                .join("apps")
                .join("llvm")
                .join("current")
                .join("bin"),
        );
    }
    if let Some(local_appdata) = &roots.local_appdata {
        push_unique_path(
            &mut directories,
            local_appdata.join("Programs").join("LLVM").join("bin"),
        );
    }
    if let Some(program_files) = &roots.program_files {
        push_unique_path(&mut directories, program_files.join("LLVM").join("bin"));
    }
    if let Some(program_files_x86) = &roots.program_files_x86 {
        push_unique_path(&mut directories, program_files_x86.join("LLVM").join("bin"));
    }
    directories
}

fn common_windows_llvm_bin_dirs() -> Vec<PathBuf> {
    if cfg!(windows) {
        windows_llvm_bin_dirs_from_roots(&WindowsToolchainRoots::from_env())
    } else {
        Vec::new()
    }
}

fn discover_clang_in_common_windows_locations() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    let directories = common_windows_llvm_bin_dirs();
    find_program_in_directories(&clang_candidates(), &directories)
}

fn discover_archiver_in_common_windows_locations() -> Option<ArchiverInvocation> {
    if !cfg!(windows) {
        return None;
    }
    let directories = common_windows_llvm_bin_dirs();
    find_named_program_in_directories(&archiver_candidates(), &directories).map(
        |(program, flavor)| ArchiverInvocation {
            program: ProgramInvocation::new(program),
            flavor,
        },
    )
}

fn suggested_program_paths(
    candidates: &[&str],
    directories: &[PathBuf],
    limit: usize,
) -> Vec<PathBuf> {
    let mut suggestions = Vec::new();
    for directory in directories {
        for candidate in candidates {
            push_unique_path(&mut suggestions, directory.join(candidate));
            if suggestions.len() >= limit {
                return suggestions;
            }
        }
    }
    suggestions
}

fn suggested_named_program_paths(
    candidates: &[(&str, ArchiverFlavor)],
    directories: &[PathBuf],
    limit: usize,
) -> Vec<PathBuf> {
    let mut suggestions = Vec::new();
    for directory in directories {
        for (candidate, _) in candidates {
            push_unique_path(&mut suggestions, directory.join(candidate));
            if suggestions.len() >= limit {
                return suggestions;
            }
        }
    }
    suggestions
}

fn render_suggested_paths(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|path| format!("`{}`", path.display()))
        .collect::<Vec<_>>()
        .join(", ")
}

fn missing_clang_hint() -> String {
    let mut hint =
        "install clang on PATH or set `QLANG_CLANG` to an explicit compiler path".to_owned();
    if cfg!(windows) {
        let suggestions =
            suggested_program_paths(&clang_candidates(), &common_windows_llvm_bin_dirs(), 3);
        if !suggestions.is_empty() {
            hint.push_str("; also checked common Windows LLVM locations such as ");
            hint.push_str(&render_suggested_paths(&suggestions));
        }
        hint.push_str("; Scoop users can install LLVM with `scoop install llvm`");
    }
    hint
}

/// Picks the Windows export convention for a target triple reported by the compiler.
///
/// Windows triples ending in `-gnu` and MinGW/Cygwin triples link with MinGW
/// `ld`; `-msvc` triples link with the MSVC-style linker. Non-Windows triples
/// return `None` so the caller falls back to the compiler path.
fn windows_export_style_from_target_triple(
    target_triple: &str,
) -> Option<WindowsDynamicLibraryExportStyle> {
    let normalized = target_triple.trim().to_ascii_lowercase();
    if normalized.is_empty() {
        return None;
    }
    if normalized.contains("-msvc") {
        return Some(WindowsDynamicLibraryExportStyle::Msvc);
    }
    let targets_windows = normalized.contains("windows")
        || normalized.contains("mingw")
        || normalized.contains("cygwin");
    if targets_windows && normalized.ends_with("-gnu") {
        return Some(WindowsDynamicLibraryExportStyle::MinGw);
    }
    if normalized.contains("mingw") || normalized.contains("cygwin") {
        return Some(WindowsDynamicLibraryExportStyle::MinGw);
    }
    None
}

/// Falls back to the compiler path when the target triple probe is unavailable.
///
/// A compiler installed under a MinGW/MSYS2 tree links with MinGW `ld`; any
/// other Windows compiler is assumed to be the MSVC-style toolchain.
fn windows_export_style_from_program_path(program: &Path) -> WindowsDynamicLibraryExportStyle {
    let display = program.display().to_string().to_ascii_lowercase();
    let mingw_markers = ["mingw", "msys", "cygwin", "windows-gnu"];
    if mingw_markers
        .into_iter()
        .any(|marker| display.contains(marker))
    {
        return WindowsDynamicLibraryExportStyle::MinGw;
    }
    WindowsDynamicLibraryExportStyle::Msvc
}

fn dynamic_library_export_definition_path(output_dynamic_library: &Path) -> PathBuf {
    let parent = output_dynamic_library
        .parent()
        .unwrap_or_else(|| Path::new("."));
    let stem = output_dynamic_library
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .unwrap_or("module");
    parent.join(format!("{stem}.export.def"))
}

fn render_module_definition_exports(exported_symbols: &[String]) -> String {
    let mut rendered = String::from("EXPORTS\n");
    for symbol in exported_symbols {
        rendered.push_str(symbol);
        rendered.push('\n');
    }
    rendered
}

fn infer_archiver_flavor(program: &Path) -> ArchiverFlavor {
    let name = program
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| name.to_ascii_lowercase())
        .unwrap_or_default();

    if name.contains("lib") && !name.contains("ar") {
        ArchiverFlavor::Lib
    } else {
        ArchiverFlavor::Ar
    }
}

fn archiver_flavor_from_override(program: &Path, style_override: Option<&str>) -> ArchiverFlavor {
    match style_override.map(|style| style.trim().to_ascii_lowercase()) {
        Some(style) if style == "lib" => ArchiverFlavor::Lib,
        Some(style) if style == "ar" => ArchiverFlavor::Ar,
        _ => infer_archiver_flavor(program),
    }
}

fn missing_archiver_error() -> ToolchainError {
    let mut hint =
        "install `llvm-ar`, `ar`, or a `lib.exe`-compatible archiver on PATH, or set `QLANG_AR` to an explicit archive tool"
            .to_owned();
    if cfg!(windows) {
        let suggestions = suggested_named_program_paths(
            &archiver_candidates(),
            &common_windows_llvm_bin_dirs(),
            4,
        );
        if !suggestions.is_empty() {
            hint.push_str("; also checked common Windows LLVM locations such as ");
            hint.push_str(&render_suggested_paths(&suggestions));
        }
        hint.push_str(
            "; use `QLANG_AR_STYLE=lib|ar` when a wrapper name does not imply the archive flavor",
        );
    }
    ToolchainError::NotFound {
        tool: "archiver",
        hint,
    }
}

#[cfg(test)]
#[path = "toolchain/tests.rs"]
mod tests;
