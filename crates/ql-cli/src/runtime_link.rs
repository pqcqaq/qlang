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
//! - “已有构建产物”必须先过新鲜度判定：产物 mtime 不早于 `crates/ql-runtime` 源码
//!   （`src/` 递归 + `Cargo.toml` + `build.rs`）的最新 mtime。源码更新过（例如新增
//!   ABI 符号 `qlrt_thread_spawn_blocking_borrowed`）而产物没重建时，静默复用会把
//!   链接期的 `undefined reference to qlrt_*` 伪装成用户代码错误（2026-12-07 已两次
//!   误判）。过期产物在它自己的 target 目录里自动重建一次并打印一行提示；新鲜产物
//!   直接复用。源码树缺失（发行版/已安装 CLI）时无法判定，按旧行为当作可用；
//! - 源码 mtime 只是“可能过期”的廉价初筛，不是最终判据：ql-runtime 有按配置门控的
//!   源码（`foundation` 只在 `cfg(any(feature = "bare", test))` 下编译，裸机
//!   `fiber/bare/*` 只在 bare 后端编译）。它们在宿主 release 构建里根本不是输入，
//!   改一次就会让“全部源码 mtime”长期比产物新；只看 mtime 会每次都误报“自动重建
//!   后仍然过期”，把 `ql test stdlib` 整批打挂（2026-12-07 实测）。所以初筛命中后
//!   交给 cargo 裁决：cargo 这次没有重编，就说明较新的文件不是本次构建的输入，
//!   产物对当前配置已是最新，直接复用；真重编过才重新比较 mtime，仍旧才报可操作
//!   的错误；
//! - “cargo 确认不需要重建”的产物按 (路径, mtime) 记在进程内缓存：`ql test` 会为
//!   stdlib 的 29 个测试可执行文件各自解析一次链接输入，没有缓存就会为每个可执行
//!   文件各起一次 cargo，而这份产物的 mtime 不会再变；
//! - 显式 `QLANG_RUNTIME_STATICLIB` 覆盖不做新鲜度判定、也不自动重建（用户点名了
//!   产物，就按用户的来），`--link-input` 更早生效、优先级和去重语义不变；
//! - 失败信息必须可操作（缺哪个 target、该跑哪条命令），而不是把 clang 的
//!   undefined reference 直接丢给用户；
//! - 所有构建写入都收在某个 target 目录内：过期产物重建写回它所在的那个 target
//!   目录（否则下一次查找还会先命中旧产物，陷入“每次重建、却一直用旧的”），首次
//!   构建写工程自己的 `CARGO_TARGET_DIR`，未设置时写 `<checkout>/target`。
//!
//! 静态库产物名与 Rust target 绑定：Windows 宿主上的 QL 平台是
//! `x86_64-pc-windows-gnu`（MinGW 链接器），所以对应
//! `target/x86_64-pc-windows-gnu/release/libql_runtime.a`；其它宿主使用默认 target。
//!
//! 裸机（`--platform thumbv7m`）走同一条解析路径，只是目标换成 Rust 的
//! `thumbv7m-none-eabi` 交叉 target、构建参数加上 `--no-default-features
//! --features bare`（`no_std` + 静态池后端）。裸机产物只从交叉 target 目录里找，
//! 绝不回退到宿主目录的 x86_64 静态库；并且裸机可执行文件即使当前编译单元没有
//! `qlrt_*` 调用也要链接它——`platform/bare/vectors.c` 的槽 11/14 直接引用
//! `SVC_Handler`/`PendSV_Handler`，缺库时链接失败，而这两个入口是 `go`/`scope`/
//! `join` 在裸机上换栈的唯一通道。

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use ql_driver::{Platform, RuntimeLinkStage};
use ql_runtime::RuntimeCapability;

/// 静态库文件名（Windows gnu target）；非 Windows 的 Rust 默认产物名相同。
const RUNTIME_STATICLIB_FILE_NAME: &str = "libql_runtime.a";
/// Windows 宿主上 ql-runtime 必须按 MinGW target 构建，才能被同样用 MinGW 链接的
/// QL 产物链接。
const WINDOWS_RUNTIME_TARGET: &str = "x86_64-pc-windows-gnu";
/// 裸机目标的 Rust 交叉 target（cc/llvm 侧归一化成 `thumbv7m-none-unknown-eabi`，
/// 但 cargo/rustup 认 `thumbv7m-none-eabi`）。
const BARE_RUNTIME_TARGET: &str = "thumbv7m-none-eabi";

/// ql-runtime crate 在源码树里的相对路径（新鲜度判定据此找源码与构建输入）。
const RUNTIME_CRATE_RELATIVE_DIR: &str = "crates/ql-runtime";
/// 除 `src/` 之外仍会改变静态库内容的构建输入（相对 crate 目录）。
/// `build.rs` 会按环境变量生成 `bare_config.rs`，同样决定库里的代码路径。
const RUNTIME_EXTRA_BUILD_INPUTS: &[&str] = &["Cargo.toml", "build.rs"];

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

/// cargo 已经确认“这份产物对当前构建配置是最新的”的进程内缓存，键是 (产物路径,
/// 产物 mtime)。
///
/// 它防的是重复起 cargo 而不是重复出错：`ql test stdlib` 会为 29 个测试可执行文件
/// 各自解析一次链接输入，而 mtime 初筛看到的那份“较新源码”在宿主 release 构建里
/// 永远不是输入，所以初筛会一直命中；没有缓存就要为每个可执行文件各起一次 cargo。
/// mtime 参与匹配，产物一旦被重建（mtime 变化）缓存自动失效。
static CARGO_CONFIRMED_FRESH_RUNTIME_STATICLIBS: OnceLock<Mutex<Vec<(PathBuf, SystemTime)>>> =
    OnceLock::new();

fn cargo_confirmed_fresh_runtime_staticlib(staticlib: &Path) -> bool {
    let Ok(modified) = fs::metadata(staticlib).and_then(|metadata| metadata.modified()) else {
        return false;
    };
    CARGO_CONFIRMED_FRESH_RUNTIME_STATICLIBS
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .map(|confirmed| {
            confirmed
                .iter()
                .any(|(path, mtime)| path == staticlib && *mtime == modified)
        })
        .unwrap_or(false)
}

fn remember_cargo_confirmed_fresh_runtime_staticlib(staticlib: &Path) {
    let Ok(modified) = fs::metadata(staticlib).and_then(|metadata| metadata.modified()) else {
        return;
    };
    let Ok(mut confirmed) = CARGO_CONFIRMED_FRESH_RUNTIME_STATICLIBS
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
    else {
        return;
    };
    if !confirmed
        .iter()
        .any(|(path, mtime)| path == staticlib && *mtime == modified)
    {
        confirmed.push((staticlib.to_path_buf(), modified));
    }
}

/// 驱动回调实现：按目标平台与分析出的能力返回要追加到链接命令末尾的静态库路径。
///
/// `NoLink` 阶段只记录能力并返回空列表（驱动会忽略返回值）；`Link` 阶段把记录到的
/// 依赖库能力与当前编译单元的能力合并后解析静态库。宿主沿用既有选择规则（Windows
/// 用 MinGW 产物，其它宿主用默认 target）；裸机 `thumbv7m` 用
/// `thumbv7m-none-eabi` 的 bare 后端产物。裸机可执行文件即使没有分析出 `qlrt_*`
/// 能力也返回静态库：向量表的 SVC/PendSV 槽由运行时提供强符号，不链接就会在链接期
/// 报 `undefined symbol: SVC_Handler`；这些入口本身也是裸机上 `go`/`scope`/`join`
/// 换栈的唯一通道。
pub(crate) fn resolve_runtime_link_inputs(
    platform: Platform,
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
    let target = RuntimeTarget::for_platform(platform);
    if target.bare {
        let unsupported: Vec<&'static str> = required
            .iter()
            .filter(|capability| !is_bare_runtime_capability(**capability))
            .map(|capability| capability.stable_name())
            .collect();
        if !unsupported.is_empty() {
            return Err(format!(
                "裸机 ql-runtime（{BARE_RUNTIME_TARGET}, bare 后端）只实现 fiber-task-spawn / \
                 fiber-task-scope / mmio；当前程序还需要 {unsupported}。`std.chan`/`std.atomic`/\
                 `std.thread`/`std.io` 依赖宿主运行时，请把这些代码移出裸机目标，或改用宿主构建",
                unsupported = unsupported.join(", ")
            ));
        }
    }
    if required.is_empty() && !target.bare {
        return Ok(Vec::new());
    }
    let capabilities = required.as_slice();
    let ability = describe_capabilities(capabilities);

    match locate_runtime_staticlib(&target)? {
        Some(LocatedRuntimeStaticlib::Configured(staticlib)) => Ok(vec![staticlib]),
        Some(LocatedRuntimeStaticlib::Existing {
            staticlib,
            target_dir,
        }) => match stale_runtime_staticlib(&staticlib, &target_dir) {
            Some(stale) => rebuild_stale_runtime_staticlib(&stale, &target_dir, &target, &ability)
                .map(|staticlib| vec![staticlib]),
            None => Ok(vec![staticlib]),
        },
        None => {
            let root = locate_checkout_root().ok_or_else(|| {
                format!(
                    "无法定位 Qlang 源码树来构建 {RUNTIME_STATICLIB_ENV}：请在 Qlang 仓库内运行，\
                     或用 `{RUNTIME_STATICLIB_ENV}=<libql_runtime.a 路径>` 指定已构建的运行时静态库\
                     （当前程序需要 {ability}）"
                )
            })?;
            let target_dir = build_target_dir(&root);
            build_runtime_staticlib(&root, &target_dir, &target, &ability)
                .map(|outcome| vec![outcome.staticlib])
        }
    }
}

/// 裸机 `ql-runtime` 后端实现的 ABI 家族；其余能力（chan/atomic/thread/io）只有宿主
/// 后端提供，裸机链接期只会得到一串 `undefined symbol`，所以在解析阶段先给可读诊断。
///
/// MMIO 是例外：`qlrt_mmio_*` 只用 `core::ptr` 的 volatile 访问，`bare` 后端
/// 与 `hosted` 共用同一份实现（S5.3-MMIO）。
fn is_bare_runtime_capability(capability: RuntimeCapability) -> bool {
    matches!(
        capability,
        RuntimeCapability::FiberTaskSpawn
            | RuntimeCapability::FiberTaskScope
            | RuntimeCapability::Mmio
    )
}

/// 运行时静态库的构建目标与产物名。
struct RuntimeTarget {
    /// `Some` 表示需要显式传 `--target`（Windows 宿主必须用 MinGW target；裸机用
    /// `thumbv7m-none-eabi`）。
    triple: Option<&'static str>,
    /// 用裸机后端构建 ql-runtime（`--no-default-features --features bare`）。
    bare: bool,
}

impl RuntimeTarget {
    fn current() -> Self {
        #[cfg(windows)]
        {
            Self {
                triple: Some(WINDOWS_RUNTIME_TARGET),
                bare: false,
            }
        }
        #[cfg(not(windows))]
        {
            Self {
                triple: None,
                bare: false,
            }
        }
    }

    /// 按构建目标选运行时静态库：裸机用交叉 target 的 bare 后端产物，宿主沿用既有
    /// 选择逻辑。
    fn for_platform(platform: Platform) -> Self {
        if platform.is_bare_metal() {
            Self {
                triple: Some(BARE_RUNTIME_TARGET),
                bare: true,
            }
        } else {
            Self::current()
        }
    }

    fn label(&self) -> String {
        match self.triple {
            Some(triple) if self.bare => format!("{triple} (bare)"),
            Some(triple) => triple.to_owned(),
            None => "host".to_owned(),
        }
    }

    /// 构建 ql-runtime 时追加的 cargo 参数；裸机必须关掉宿主后端（`no_std`）。
    fn cargo_args(&self) -> &'static [&'static str] {
        if self.bare {
            &["--no-default-features", "--features", "bare"]
        } else {
            &[]
        }
    }
}

/// 定位到的运行时静态库来源。
enum LocatedRuntimeStaticlib {
    /// 用户显式指定的覆盖（`QLANG_RUNTIME_STATICLIB`）：既然用户点名了产物，
    /// 就不再对它做新鲜度判定，也不自动重建。
    Configured(PathBuf),
    /// 从某个 target 目录里找到的已有构建产物：可能过期，需要按源码判断。
    Existing {
        staticlib: PathBuf,
        /// 产物所在的 target 目录：过期时在同一个目录里重建，保证下一次查找
        /// 先看到的就是新产物。
        target_dir: PathBuf,
    },
}

/// 先看显式覆盖，再在常见 target 目录里找已构建产物。
fn locate_runtime_staticlib(
    target: &RuntimeTarget,
) -> Result<Option<LocatedRuntimeStaticlib>, String> {
    if let Some(configured) =
        env::var_os(RUNTIME_STATICLIB_ENV).filter(|configured| !configured.is_empty())
    {
        let path = PathBuf::from(configured);
        if path.is_file() {
            return Ok(Some(LocatedRuntimeStaticlib::Configured(path)));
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
                return Ok(Some(LocatedRuntimeStaticlib::Existing {
                    staticlib: candidate,
                    target_dir,
                }));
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
    // 裸机产物只可能来自交叉 target 目录：宿主 target/release 里的是 x86_64 对象，
    // 塞进 cortex-m 链接只会得到一屏架构不匹配的报错，比“没找到、去构建”更难诊断。
    if !target.bare {
        directories.push(target_dir.join("release"));
        directories.push(target_dir.join("debug"));
    }
    directories
        .into_iter()
        .map(|directory| directory.join(RUNTIME_STATICLIB_FILE_NAME))
        .collect()
}

/// 按优先级返回候选 target 目录：`CARGO_TARGET_DIR` > 可执行文件所在的 target 目录 >
/// 各 checkout 的 `target/`。这里只负责查找；真正构建时写回产物所在的 target
/// 目录（或首次构建写工程自己的 `CARGO_TARGET_DIR`），见 `build_target_dir`。
///
/// 为什么“可执行文件所在的 target 目录”要排在 checkout 根之前：`ql` 可执行文件
/// 是用哪份源码树、哪个 target 目录构建的，那个 target 目录里的
/// `libql_runtime.a` 才和当前进程是同一次构建；而 `checkout_roots()` 从**当前
/// 工作目录**向上找源码树，在“worktree 嵌套在另一个 checkout 的 target/ 下”的
/// 场景（例如 `F:\qlang\target\s4io\wt`）会先命中外层 checkout 的 `target/`，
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

/// 找出 `<root>/target` 形态的 target 目录属于哪个源码树；不是这种形态（例如
/// `CARGO_TARGET_DIR` 指到别处）时返回 `None`，由调用方退回“当前 checkout”。
fn checkout_root_for_target_dir(target_dir: &Path) -> Option<PathBuf> {
    checkout_roots()
        .into_iter()
        .find(|root| root.join("target") == target_dir)
}

/// “已有构建产物”相对 ql-runtime 源码的过期信息。
struct StaleRuntimeStaticlib {
    /// 过期产物路径（提示与重建都用它）。
    staticlib: PathBuf,
    /// 比产物新的最新源码/构建输入（提示里让用户看到差异来源）。
    newest_source: PathBuf,
}

/// 一次 cargo 构建的结论。
struct RuntimeBuildOutcome {
    /// 构建后定位到的产物（候选里第一个存在的文件）。
    staticlib: PathBuf,
    /// 这次构建是否真的重写了产物。`false` 表示 cargo 判定 Fresh、没有重编——
    /// 这是比源码 mtime 初筛更权威的证据：rustc 重编一定会重写产物，产物 mtime
    /// 没前进就是没重编，初筛命中的“较新文件”不属于本次构建输入。
    cargo_recompiled: bool,
}

/// 判断已有构建产物是否旧于 ql-runtime 源码。
///
/// 只比较修改时间，不记源哈希：源码树缺失（发行版、已安装 CLI）时无从判断，按旧的
/// 行为当作“可用”，避免把“没源码”升级成构建失败。比较用 `<`：mtime 相等按新鲜处理，
/// 否则文件系统时间戳精度会让每次运行都重建一次。
fn stale_runtime_staticlib(staticlib: &Path, target_dir: &Path) -> Option<StaleRuntimeStaticlib> {
    // 产物属于哪个 checkout，就拿哪个 checkout 的源码比较；target 目录不在任何
    // checkout 下（例如全局 CARGO_TARGET_DIR）时，用当前 checkout 的源码。
    let source_root = checkout_root_for_target_dir(target_dir).or_else(locate_checkout_root)?;
    stale_runtime_staticlib_in(&source_root, staticlib)
}

/// `stale_runtime_staticlib` 的纯判定部分：显式给源码树，便于单测。
fn stale_runtime_staticlib_in(
    source_root: &Path,
    staticlib: &Path,
) -> Option<StaleRuntimeStaticlib> {
    let (newest_modified, newest_source) = newest_runtime_source(source_root)?;
    let artifact_modified = fs::metadata(staticlib)
        .and_then(|metadata| metadata.modified())
        .ok()?;
    if artifact_modified < newest_modified {
        Some(StaleRuntimeStaticlib {
            staticlib: staticlib.to_path_buf(),
            newest_source,
        })
    } else {
        None
    }
}

/// ql-runtime 源码树里最新的构建输入：`src/` 递归 + `Cargo.toml`/`build.rs`
/// （后者会改出 `out/bare_config.rs`，同样改变静态库内容）。
fn newest_runtime_source(source_root: &Path) -> Option<(SystemTime, PathBuf)> {
    let crate_dir = source_root.join(RUNTIME_CRATE_RELATIVE_DIR);
    if !crate_dir.is_dir() {
        return None;
    }
    let mut newest = None;
    for relative in RUNTIME_EXTRA_BUILD_INPUTS {
        record_newest_file(&crate_dir.join(relative), &mut newest);
    }
    record_newest_file_tree(&crate_dir.join("src"), &mut newest);
    newest
}

/// 单文件参与“最新 mtime”比较；不存在或读不到就跳过。
fn record_newest_file(path: &Path, newest: &mut Option<(SystemTime, PathBuf)>) {
    let Ok(modified) = fs::metadata(path).and_then(|metadata| metadata.modified()) else {
        return;
    };
    if newest
        .as_ref()
        .is_none_or(|(current, _)| modified > *current)
    {
        *newest = Some((modified, path.to_path_buf()));
    }
}

/// 目录递归参与“最新 mtime”比较；只跟普通文件，读错误一律跳过（新鲜度判定不能
/// 因为一棵奇怪的源码树而失败）。
fn record_newest_file_tree(directory: &Path, newest: &mut Option<(SystemTime, PathBuf)>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            record_newest_file_tree(&path, newest);
        } else if file_type.is_file() {
            record_newest_file(&path, newest);
        }
    }
}

/// 过期产物的自动重建：必须写回产物所在的那个 target 目录，而不是另找目录构建
/// ——否则下一次查找仍会先命中旧产物，陷入“每次都重建、却一直用旧的”。
///
/// “过期”只是初筛。真正决定要不要报错的是 cargo 这次有没有重编：ql-runtime 里
/// 有一部分源码只在别的配置下编译（`foundation` 要 bare/test，`fiber/bare/*` 要
/// bare），它们比产物新是常态，却不是宿主静态库的输入。cargo 没重编就说明初筛
/// 命中的文件与这份产物无关，复用即可。
fn rebuild_stale_runtime_staticlib(
    stale: &StaleRuntimeStaticlib,
    target_dir: &Path,
    target: &RuntimeTarget,
    ability: &str,
) -> Result<PathBuf, String> {
    let Some(root) = checkout_root_for_target_dir(target_dir).or_else(locate_checkout_root) else {
        // 产物在、源码树不在：无法重建，按“源码未知 = 复用”的旧行为继续。
        return Ok(stale.staticlib.clone());
    };
    // 同一进程里 cargo 已经确认过这份产物不需要重建（例如 `ql test stdlib` 的后续
    // 测试可执行文件）：不再重复起 cargo。
    if cargo_confirmed_fresh_runtime_staticlib(&stale.staticlib) {
        return Ok(stale.staticlib.clone());
    }
    let outcome = build_runtime_staticlib(&root, target_dir, target, ability)?;
    if outcome.cargo_recompiled {
        eprintln!(
            "note: 已有 {RUNTIME_STATICLIB_FILE_NAME} 比 ql-runtime 源码旧，自动重新构建：{}（最新源码 {}）",
            outcome.staticlib.display(),
            stale.newest_source.display()
        );
    } else {
        // 说清“为什么判旧却不重建”，否则用户会以为产物被静默复用了。
        eprintln!(
            "note: {RUNTIME_STATICLIB_FILE_NAME} 比 ql-runtime 里较新的文件旧（如 {}），\
             但 cargo 确认它们不属于本次构建（多由 cfg 门控的 bare/test 模块造成），\
             复用现有产物：{}",
            stale.newest_source.display(),
            outcome.staticlib.display()
        );
    }
    let still_stale = if outcome.cargo_recompiled {
        stale_runtime_staticlib(&outcome.staticlib, target_dir)
    } else {
        None
    };
    let rebuilt = accept_runtime_staticlib_after_build(&outcome, still_stale)?;
    if !outcome.cargo_recompiled {
        remember_cargo_confirmed_fresh_runtime_staticlib(&rebuilt);
    }
    Ok(rebuilt)
}

/// 重建后的最终判定（纯函数，便于单测）。
///
/// cargo 没有重编时，初筛结论一定作废：cargo 只在本构建配置的全部输入都没变时才
/// 跳过重编，cfg 门控的源码本就不在输入集合里。cargo 真重编过时，产物必须不旧于
/// 最新源码；仍旧说明“重编了但产物没变新”是环境异常（写入被拦截、产物被别处
/// 覆盖等），这时给出可操作的错误，而不是静默复用一份时间戳可疑的产物。
fn accept_runtime_staticlib_after_build(
    outcome: &RuntimeBuildOutcome,
    still_stale: Option<StaleRuntimeStaticlib>,
) -> Result<PathBuf, String> {
    if !outcome.cargo_recompiled {
        return Ok(outcome.staticlib.clone());
    }
    match still_stale {
        None => Ok(outcome.staticlib.clone()),
        Some(still_stale) => Err(format!(
            "自动重建后 {RUNTIME_STATICLIB_FILE_NAME} 仍然比源码旧：{}（最新源码 {}）。\
             请删除该产物后重试，或用 `{RUNTIME_STATICLIB_ENV}=<libql_runtime.a 路径>` \
             指定一个已构建的静态库",
            still_stale.staticlib.display(),
            still_stale.newest_source.display()
        )),
    }
}

/// 首次现场构建写进哪里：优先工程自己的 `CARGO_TARGET_DIR`（与查找顺序一致，
/// 避免“找到的是 A 目录、构建却写进 B 目录”）；未设置时写 `<checkout>/target`。
fn build_target_dir(root: &Path) -> PathBuf {
    let Some(configured) =
        env::var_os("CARGO_TARGET_DIR").filter(|configured| !configured.is_empty())
    else {
        return root.join("target");
    };
    absolute_dir(&PathBuf::from(configured))
}

/// cargo 以 `--target-dir` 的相对路径按 `current_dir` 解析，而查找按 ql 进程目录
/// 解析；先统一成绝对路径，保证“找到的”和“写进的”是同一个目录。
fn absolute_dir(path: &Path) -> PathBuf {
    if path.is_absolute() {
        return path.to_path_buf();
    }
    env::current_dir()
        .map(|cwd| cwd.join(path))
        .unwrap_or_else(|_| path.to_path_buf())
}

/// 构建运行时静态库。产物过期时在产物所在的 target 目录里重建；源码树存在但没有
/// 产物时做首次构建。裸机目标在同一 target 目录下按 `thumbv7m-none-eabi` + bare
/// 后端构建。构建失败时把 cargo 的关键输出拼进错误，保证诊断可操作。
///
/// 返回值里的 `cargo_recompiled` 用来区分“cargo 真的重编了”和“cargo 判定 Fresh
/// 直接跳过”：后者说明源码 mtime 初筛命中的较新文件不在本构建配置的输入里。
fn build_runtime_staticlib(
    root: &Path,
    target_dir: &Path,
    target: &RuntimeTarget,
    ability: &str,
) -> Result<RuntimeBuildOutcome, String> {
    let target_dir = absolute_dir(target_dir);
    // 构建前记下 cargo 即将写的那份产物的 mtime；构建后没前进即 Fresh。
    let output_before = runtime_staticlib_candidates(&target_dir, target)
        .into_iter()
        .next()
        .and_then(|candidate| {
            fs::metadata(&candidate)
                .and_then(|metadata| metadata.modified())
                .ok()
        });

    let mut command = Command::new(cargo_program());
    command
        .arg("build")
        .arg("-p")
        .arg("ql-runtime")
        .arg("--release");
    if let Some(triple) = target.triple {
        command.arg("--target").arg(triple);
    }
    command.args(target.cargo_args());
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
        if let Some(triple) = target.triple {
            if target.bare {
                detail.push_str(&format!(
                    "（裸机目标还需要 `rustup target add {triple}`，\
                     并用 `--no-default-features --features bare` 构建 ql-runtime）"
                ));
            } else {
                detail.push_str(&format!(
                    "（Windows 上还需要 `rustup target add {WINDOWS_RUNTIME_TARGET}`）"
                ));
            }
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
    let output_after = fs::metadata(&staticlib)
        .and_then(|metadata| metadata.modified())
        .ok();
    // 读不到 mtime（第一次构建的产物刚生成、某些文件系统精度不足等）按“重编”处理：
    // 宁可多报一次可操作错误，也不要把可疑产物当成新鲜产物复用。
    let cargo_recompiled = match (output_before, output_after) {
        (Some(before), Some(after)) => before != after,
        _ => true,
    };
    Ok(RuntimeBuildOutcome {
        staticlib,
        cargo_recompiled,
    })
}

/// 现场构建用的 cargo 可执行文件：尊重 `CARGO`（cargo 自己会给子进程设置），
/// 未设置时退回 `cargo`。测试把它指向不存在的程序，用来断言“没有发生多余构建”。
fn cargo_program() -> std::ffi::OsString {
    env::var_os("CARGO")
        .filter(|cargo| !cargo.is_empty())
        .unwrap_or_else(|| "cargo".into())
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

#[cfg(test)]
#[path = "runtime_link_tests.rs"]
mod tests;
