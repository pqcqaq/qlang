//! `--stdlib=next` 选择器（M1 迁移期的显式开关）。
//!
//! M1–M5 期间编译器默认仍用旧 `stdlib/`；`--stdlib=next`（或环境变量
//! `QLANG_STDLIB=next`）显式切到 `stdlib2/`。M6 翻转后这个开关即成为回退手段，
//! 因此这里只做「选择 + 定位」，不改变任何默认行为。
//!
//! `stdlib2/` 由 m2core 维护（本任务不碰它的内容），这里只负责找到它的根：
//! 1. `QLANG_STDLIB_ROOT` 显式路径（测试用，也方便非标准布局）；
//! 2. 否则从进程 cwd 逐级向上找 `stdlib2/qlang.toml`。
//!
//! 选中的 stdlib 根若带 `include/` 目录，会作为 `qlpp` 的追加搜索路径（见
//! `build_preprocess.rs`），供 M2/M3 的平台头文件使用。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};

/// 选择状态：0 = 未选择（默认旧 stdlib），1 = `next`。
static SELECTED: AtomicU8 = AtomicU8::new(0);

const NEXT: u8 = 1;

/// 解析 `--stdlib` 的值并写入全局选择。
///
/// 目前只接受 `next`（迁移期唯一需要的值）；重复选择同一值时幂等，
/// 多值冲突按命令行错误处理。
pub(crate) fn set_cli_stdlib_value(command_label: &str, value: &str) -> Result<(), u8> {
    let next = match value {
        "next" => true,
        other => {
            eprintln!("error: {command_label} unsupported stdlib `{other}`");
            eprintln!("help: only `--stdlib=next` is supported during the stdlib migration");
            return Err(2);
        }
    };
    let current = SELECTED.load(Ordering::Relaxed);
    let requested = if next { NEXT } else { 0 };
    if current != 0 && requested != current {
        eprintln!("error: {command_label} received conflicting `--stdlib` selectors");
        return Err(2);
    }
    SELECTED.store(requested, Ordering::Relaxed);
    Ok(())
}

/// 环境变量回退：`QLANG_STDLIB=next` 等价于 `--stdlib=next`。
///
/// 显式环境变量和显式命令行同时给出同一值时不算冲突；给出无法识别的值时按
/// 命令行错误处理（fail-closed，避免静默用错 stdlib）。
pub(crate) fn apply_stdlib_env(command_label: &str) -> Result<(), u8> {
    let Ok(value) = std::env::var("QLANG_STDLIB") else {
        return Ok(());
    };
    let value = value.trim();
    if value.is_empty() {
        return Ok(());
    }
    set_cli_stdlib_value(command_label, value)
}

/// 校验选中的 stdlib 是否真的可用；`next` 找不到根时给出明确错误。
///
/// 在 `ql build`/`ql run`/`ql test` 真正执行前调用一次：即使这个包的源码不需要
/// 预处理，也要保证开关不会静默失效。
pub(crate) fn validate_selected_stdlib(command_label: &str) -> Result<(), u8> {
    if SELECTED.load(Ordering::Relaxed) != NEXT {
        return Ok(());
    }
    match resolve_next_stdlib_root() {
        Some(root) => {
            *SELECTED_ROOT
                .lock()
                .expect("stdlib root selection lock is not poisoned") = Some(root);
            Ok(())
        }
        None => Err(report_missing_next_stdlib(command_label)),
    }
}

/// `ql project init --stdlib=next` 用：把哨兵值解析成 `stdlib2/` 根的磁盘路径。
///
/// 与构建命令不同，init 只需要路径本身（写进生成的 `qlang.toml` 依赖），
/// 所以不改全局选择状态。
pub(crate) fn resolve_next_stdlib_root_for_init(command_label: &str) -> Result<PathBuf, u8> {
    resolve_next_stdlib_root().ok_or_else(|| report_missing_next_stdlib(command_label))
}

/// 统一的「找不到 `stdlib2/`」错误输出，逐条提示而不是静默回退。
fn report_missing_next_stdlib(command_label: &str) -> u8 {
    eprintln!(
        "error: {command_label} `--stdlib=next` was requested, but no next-generation \
         standard library was found: expected a `stdlib2/` directory containing \
         `qlang.toml`, searched upwards from `{}`",
        current_dir_display()
    );
    eprintln!(
        "help: `stdlib2/` is introduced by the stdlib migration plan \
         (docs/plans/2026-12-09-stdlib-architecture-design.md); remove `--stdlib=next` \
         to keep using the current `stdlib/`"
    );
    2
}

/// 已解析的 `next` stdlib 根（`validate_selected_stdlib` 成功后缓存）。
static SELECTED_ROOT: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// 当前选中的 stdlib 根；未选择或尚未校验时返回 `None`。
pub(crate) fn selected_stdlib_root() -> Option<PathBuf> {
    if SELECTED.load(Ordering::Relaxed) != NEXT {
        return None;
    }
    SELECTED_ROOT
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default()
}

/// 当前选中 stdlib 的 `include/` 目录（存在时）。供 `qlpp` 追加搜索路径。
pub(crate) fn selected_stdlib_include_root() -> Option<PathBuf> {
    let root = selected_stdlib_root()?;
    let include = root.join("include");
    include.is_dir().then_some(include)
}

/// 定位 `next` stdlib 根：`QLANG_STDLIB_ROOT` 优先，否则从 cwd 向上找。
fn resolve_next_stdlib_root() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("QLANG_STDLIB_ROOT") {
        let explicit = explicit.trim();
        if !explicit.is_empty() {
            let root = PathBuf::from(explicit);
            return root.join("qlang.toml").is_file().then_some(root);
        }
    }
    resolve_next_stdlib_root_from(&current_dir())
}

/// 从 `start` 逐级向上查找 `stdlib2/` 的根。
///
/// 判定条件是两个文件同时存在，避免误把同名的普通目录当 stdlib 根本：
/// `stdlib2/qlang.toml` 与 `stdlib2/packages/std/core`。
fn resolve_next_stdlib_root_from(start: &Path) -> Option<PathBuf> {
    let mut current = Some(start);
    while let Some(directory) = current {
        let candidate = directory.join("stdlib2");
        let packages = candidate.join("packages");
        if candidate.join("qlang.toml").is_file()
            && (packages.join("core").is_dir() || packages.join("std").is_dir())
        {
            return Some(candidate);
        }
        current = directory.parent();
    }
    None
}

fn current_dir() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn current_dir_display() -> String {
    current_dir().display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 在系统临时目录下建一个唯一目录，返回 (根, 子目录)。
    fn fixture() -> (PathBuf, PathBuf) {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!(
            "qlang-cli-stdlib-test-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).expect("create test root");
        let nested = root.join("workspace").join("package");
        std::fs::create_dir_all(&nested).expect("create nested dir");
        (root, nested)
    }

    #[test]
    fn next_stdlib_root_is_found_by_walking_up() {
        let (root, nested) = fixture();
        let stdlib = root.join("stdlib2");
        std::fs::create_dir_all(stdlib.join("packages").join("std"))
            .expect("create stdlib packages");
        std::fs::write(stdlib.join("qlang.toml"), "[package]\nname = \"std\"\n")
            .expect("write stdlib manifest");

        assert_eq!(resolve_next_stdlib_root_from(&nested), Some(stdlib.clone()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn next_stdlib_root_requires_packages_and_manifest() {
        let (root, nested) = fixture();
        // 只有目录、没有 qlang.toml / packages/std 时不应被当成 stdlib 根。
        std::fs::create_dir_all(root.join("stdlib2").join("src")).expect("create decoy dir");
        assert_eq!(resolve_next_stdlib_root_from(&nested), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unknown_stdlib_value_is_rejected() {
        // 注意：不要在这里改全局状态，避免并行测试互相干扰；只验证错误分支。
        assert!(matches!(
            set_cli_stdlib_value("ql build", "classic"),
            Err(2)
        ));
    }
}
