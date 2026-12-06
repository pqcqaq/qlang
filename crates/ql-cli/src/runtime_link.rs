//! ql-runtime 静态库的自动定位、现场构建与链接输入注入。
//!
//! 背景：`go`、`std.chan`、`std.atomic`、`std.thread` 依赖 ql-runtime 的 C ABI v1.3
//! （`qlrt_*` 符号）。这些符号由运行时静态库提供，编译器本身不生成；旧流程要求
//! 用户手动 `--link-input`，漏掉时就只剩一屏 `undefined reference to qlrt_*`。
//! 驱动层在分析出 `RuntimeCapability` 后通过回调向这里要链接输入。
//!
//! 不变量：
//! - 链接输入只加在真的会链接的产物上（驱动只对 executable/dylib 追加），
//!   `.ll`/`.s`/`.o`/`staticlib` 的产物逐字节不变；
//! - 依赖库编成 staticlib 时不链接，但驱动会上报它的运行时能力：这里记入进程级
//!   “已观测能力”，之后链接该库的可执行文件时一并补齐（否则 `qlrt_*` 调用在依赖
//!   库里、可执行文件自身 HIR 看不到，会漏掉静态库）；
//! - 显式 `--link-input` 已给出 `libql_runtime.a` 时不重复注入（驱动按文件名去重），
//!   避免同一批 `qlrt_*` 符号被链接两次；
//! - 解析顺序固定且可预期：`QLANG_RUNTIME_STATICLIB` 覆盖 > 已有构建产物 > 现场构建；
//!   失败信息必须可操作（缺哪个 target、该跑哪条命令），而不是把 clang 的
//!   undefined reference 直接丢给用户。
//!
//! 静态库产物名与 Rust target 绑定：Windows 宿主上的 QL 平台是
//! `x86_64-pc-windows-gnu`（MinGW 链接器），所以对应
//! `target/x86_64-pc-windows-gnu/release/libql_runtime.a`；其它宿主使用默认 target。

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};

use ql_driver::RuntimeLinkStage;
use ql_runtime::RuntimeCapability;

/// 静态库文件名（Windows gnu target）；非 Windows 的 Rust 默认产物名相同。
const RUNTIME_STATICLIB_FILE_NAME: &str = "libql_runtime.a";
/// Windows 宿主上 ql-runtime 必须按 MinGW target 构建，才能被同样用 MinGW 链接的
/// QL 产物链接。
const WINDOWS_RUNTIME_TARGET: &str = "x86_64-pc-windows-gnu";

/// 允许用户直接指定静态库路径（绝对路径或相对当前目录）。
pub(crate) const RUNTIME_STATICLIB_ENV: &str = "QLANG_RUNTIME_STATICLIB";

/// 依赖库构建（不链接）时上报的运行时能力，进程内累积。
///
/// 单独编译的依赖包（例如 `std.atomic`）会被产成 staticlib：驱动在它的编译单元里
/// 看不到（也不需要）链接动作，但它的目标文件里带着 `qlrt_atomic_*` 调用。记录在这里，
/// 后续链接同一进程里构建的可执行文件时一并算进去。
static OBSERVED_RUNTIME_CAPABILITIES: OnceLock<Mutex<Vec<RuntimeCapability>>> = OnceLock::new();

fn observed_runtime_capabilities() -> Vec<RuntimeCapability> {
    OBSERVED_RUNTIME_CAPABILITIES
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .map(|capabilities| capabilities.clone())
        .unwrap_or_default()
}

fn observe_runtime_capabilities(capabilities: &[RuntimeCapability]) {
    let Ok(mut observed) = OBSERVED_RUNTIME_CAPABILITIES
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
    else {
        return;
    };
    for capability in capabilities {
        if !observed.contains(capability) {
            observed.push(*capability);
        }
    }
}

/// 驱动回调实现：按分析出的能力返回要追加到链接命令末尾的静态库路径。
///
/// `NoLink` 阶段只记录能力并返回空列表（驱动会忽略返回值）；`Link` 阶段把记录到的
/// 依赖库能力与当前编译单元的能力合并后解析静态库。
pub(crate) fn resolve_runtime_link_inputs(
    capabilities: &[RuntimeCapability],
    stage: RuntimeLinkStage,
) -> Result<Vec<PathBuf>, String> {
    if stage == RuntimeLinkStage::NoLink {
        observe_runtime_capabilities(capabilities);
        return Ok(Vec::new());
    }
    let mut required = observed_runtime_capabilities();
    for capability in capabilities {
        if !required.contains(capability) {
            required.push(*capability);
        }
    }
    if required.is_empty() {
        return Ok(Vec::new());
    }
    let capabilities = required.as_slice();
    let target = RuntimeTarget::current();
    let ability = describe_capabilities(capabilities);

    match locate_runtime_staticlib(&target)? {
        Some(staticlib) => Ok(vec![staticlib]),
        None => {
            let root = locate_checkout_root().ok_or_else(|| {
                format!(
                    "无法定位 Qlang 源码树来构建 {RUNTIME_STATICLIB_ENV}：请在 Qlang 仓库内运行，\
                     或用 `{RUNTIME_STATICLIB_ENV}=<libql_runtime.a 路径>` 指定已构建的运行时静态库\
                     （当前程序需要 {ability}）"
                )
            })?;
            build_runtime_staticlib(&root, &target, &ability).map(|staticlib| vec![staticlib])
        }
    }
}

/// 当前宿主上的运行时静态库 target 与产物名。
struct RuntimeTarget {
    /// `Some` 表示需要显式传 `--target`（Windows 宿主必须用 MinGW target）。
    triple: Option<&'static str>,
}

impl RuntimeTarget {
    fn current() -> Self {
        #[cfg(windows)]
        {
            Self {
                triple: Some(WINDOWS_RUNTIME_TARGET),
            }
        }
        #[cfg(not(windows))]
        {
            Self { triple: None }
        }
    }

    fn label(&self) -> String {
        match self.triple {
            Some(triple) => triple.to_owned(),
            None => "host".to_owned(),
        }
    }
}

/// 先看显式覆盖，再在常见 target 目录里找已构建产物。
fn locate_runtime_staticlib(target: &RuntimeTarget) -> Result<Option<PathBuf>, String> {
    if let Some(configured) =
        env::var_os(RUNTIME_STATICLIB_ENV).filter(|configured| !configured.is_empty())
    {
        let path = PathBuf::from(configured);
        if path.is_file() {
            return Ok(Some(path));
        }
        return Err(format!(
            "{RUNTIME_STATICLIB_ENV} 指向的运行时静态库不存在：{}；\
             请修正该环境变量，或取消设置以让 Qlang 自动定位/构建",
            path.display()
        ));
    }

    for target_dir in candidate_target_dirs() {
        for candidate in runtime_staticlib_candidates(&target_dir, target) {
            if candidate.is_file() {
                return Ok(Some(candidate));
            }
        }
    }
    // 没找到不是错误：可能只是还没构建，交给现场构建。
    Ok(None)
}

fn runtime_staticlib_candidates(target_dir: &Path, target: &RuntimeTarget) -> Vec<PathBuf> {
    let mut directories = Vec::new();
    if let Some(triple) = target.triple {
        directories.push(target_dir.join(triple).join("release"));
        directories.push(target_dir.join(triple).join("debug"));
    }
    directories.push(target_dir.join("release"));
    directories.push(target_dir.join("debug"));
    directories
        .into_iter()
        .map(|directory| directory.join(RUNTIME_STATICLIB_FILE_NAME))
        .collect()
}

/// 按优先级返回候选 target 目录：`CARGO_TARGET_DIR` > 可执行文件所在的 target 目录 >
/// 各 checkout 的 `target/`。只用于查找，不用于构建（构建固定写
/// `<checkout>/target`，避免环境变量把产物带偏）。
///
/// 为什么“可执行文件所在的 target 目录”要排在 checkout 根之前：`ql` 可执行文件
/// 是用哪份源码树、哪个 target 目录构建的，那个 target 目录里的
/// `libql_runtime.a` 才和当前进程是同一次构建；而 `checkout_roots()` 从**当前
/// 工作目录**向上找源码树，在“worktree 嵌套在另一个 checkout 的 target/ 下”
/// 的场景（例如 `F:\qlang\target\s4io\wt`）会先命中外层 checkout 的 `target/`，
/// 那里可能是另一个提交构建的旧静态库，缺新符号时链接会报一屏 `undefined
/// reference to qlrt_*`。先查 exe target 目录即可让嵌套 worktree 复用自己那份
/// 产物，同时普通 `target/debug/ql.exe` 场景下两者是同一路径（去重后无变化）。
fn candidate_target_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(configured) =
        env::var_os("CARGO_TARGET_DIR").filter(|configured| !configured.is_empty())
    {
        dirs.push(PathBuf::from(configured));
    }
    if let Some(exe_target_dir) = current_exe_target_dir() {
        dirs.push(exe_target_dir);
    }
    for root in checkout_roots() {
        dirs.push(root.join("target"));
    }
    dedupe_paths(dirs)
}

/// 从可执行文件位置推断 `.../target`（`target/debug/ql.exe` 的祖父目录）。
fn current_exe_target_dir() -> Option<PathBuf> {
    let exe = env::current_exe().ok()?;
    let profile_dir = exe.parent()?;
    if !matches!(
        profile_dir.file_name().and_then(|name| name.to_str()),
        Some("debug" | "release")
    ) {
        return None;
    }
    profile_dir.parent().map(Path::to_path_buf)
}

/// 可能包含 `crates/ql-runtime` 的 Qlang 源码树根目录，按优先级排列：
/// 当前目录向上 > 可执行文件向上 > 编译期 manifest 目录。
fn checkout_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        roots.extend(ancestors_containing_runtime_crate(&cwd));
    }
    if let Ok(exe) = env::current_exe() {
        roots.extend(ancestors_containing_runtime_crate(&exe));
    }
    roots.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(".."));
    dedupe_paths(roots)
        .into_iter()
        .filter(|root| is_checkout_root(root))
        .collect()
}

fn ancestors_containing_runtime_crate(start: &Path) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut current = if start.is_dir() {
        start.to_path_buf()
    } else {
        match start.parent() {
            Some(parent) => parent.to_path_buf(),
            None => return roots,
        }
    };
    loop {
        if is_checkout_root(&current) {
            roots.push(current.clone());
        }
        match current.parent() {
            Some(parent) => current = parent.to_path_buf(),
            None => break roots,
        }
    }
}

fn is_checkout_root(path: &Path) -> bool {
    path.join("crates")
        .join("ql-runtime")
        .join("Cargo.toml")
        .is_file()
}

/// 现场构建运行时静态库。只有“源码树存在但还没有匹配产物”时才走到这里；
/// 构建失败时把 cargo 的关键输出拼进错误，保证诊断可操作。
fn build_runtime_staticlib(
    root: &Path,
    target: &RuntimeTarget,
    ability: &str,
) -> Result<PathBuf, String> {
    let target_dir = root.join("target");

    let mut command = Command::new("cargo");
    command
        .arg("build")
        .arg("-p")
        .arg("ql-runtime")
        .arg("--release");
    if let Some(triple) = target.triple {
        command.arg("--target").arg(triple);
    }
    command
        .arg("--target-dir")
        .arg(&target_dir)
        .current_dir(root);

    let output = command.output().map_err(|error| {
        format!(
            "构建运行时静态库失败：无法启动 `cargo`（{error}）。当前程序需要 {ability}；\
             请安装 Rust 工具链，或用 `{RUNTIME_STATICLIB_ENV}=<libql_runtime.a 路径>` \
             指定已构建的运行时静态库"
        )
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail = tail_lines(&stderr, 12);
        let mut detail = format!(
            "构建运行时静态库失败：`cargo build -p ql-runtime --release{}` 退出码 {status}。\
             当前程序需要 {ability}；请先修复构建，或用 `{RUNTIME_STATICLIB_ENV}=<libql_runtime.a 路径>` \
             指定已构建的运行时静态库",
            match target.triple {
                Some(triple) => format!(" --target {triple}"),
                None => String::new(),
            },
            status = output.status.code().unwrap_or(-1),
        );
        if target.triple.is_some() {
            detail.push_str(&format!(
                "（Windows 上还需要 `rustup target add {WINDOWS_RUNTIME_TARGET}`）"
            ));
        }
        if !tail.is_empty() {
            detail.push_str("\ncargo 输出：\n");
            detail.push_str(&tail);
        }
        return Err(detail);
    }

    let staticlib = runtime_staticlib_candidates(&target_dir, target)
        .into_iter()
        .find(|candidate| candidate.is_file())
        .ok_or_else(|| {
            format!(
                "cargo 报告构建成功，但没有在 {} 找到 {RUNTIME_STATICLIB_FILE_NAME}（target {}）；\
                 请检查 ql-runtime 的 [lib] crate-type 是否包含 staticlib",
                target_dir.display(),
                target.label()
            )
        })?;
    Ok(staticlib)
}

/// 定位用于现场构建的源码树：与查找顺序一致，优先当前目录所在的 checkout。
fn locate_checkout_root() -> Option<PathBuf> {
    checkout_roots().into_iter().next()
}

fn describe_capabilities(capabilities: &[RuntimeCapability]) -> String {
    if capabilities.is_empty() {
        return "运行时并发能力".to_owned();
    }
    capabilities
        .iter()
        .map(|capability| capability.stable_name())
        .collect::<Vec<_>>()
        .join(", ")
}

fn dedupe_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut deduped = Vec::new();
    for path in paths {
        if !deduped.contains(&path) {
            deduped.push(path);
        }
    }
    deduped
}

fn tail_lines(text: &str, limit: usize) -> String {
    let lines = text.lines().collect::<Vec<_>>();
    let start = lines.len().saturating_sub(limit);
    lines[start..].join("\n")
}
