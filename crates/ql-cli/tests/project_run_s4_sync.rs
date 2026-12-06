//! S4.1 的端到端回归：`std.sync` 示例 `examples/sync-sema`。
//!
//! `std.sync` 是项目级 stdlib 包（`stdlib/packages/sync`），单文件模式 import
//! 不了 stdlib，所以这是唯一走公开 `Semaphore` / `WaitGroup` / `Mutex` API 的
//! 端到端路径：示例在 fiber 上跑 4 个 producer，用一个容量 2 的 semaphore 限流、
//! 一个 mutex 保护读-让出-写的临界区、一个 WaitGroup 等全部完成，再用一个
//! 容量 0 的 semaphore 当门（release 前等待者必须 park）。`ql run` 要能链接
//! ql-runtime 静态库，把背后的 `qlrt_atomic_*` / `qlrt_chan_*` 带进可执行文件。
//!
//! 与 `examples/io-async` 一样原地跑：工作目录是仓库根，成功时退出码 `42` 且
//! 不打印任何东西；示例的 scratch 产物在 gitignored 的 `examples/sync-sema/target/`。

mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{expect_exit_code, expect_silent_output, ql_command, run_command_capture, workspace_root};

fn toolchain_available(context: &str) -> bool {
    let Ok(_toolchain) = discover_toolchain(&ToolchainOptions::default()) else {
        eprintln!(
            "skipping {context}: no clang-style compiler found via ql-driver toolchain discovery"
        );
        return false;
    };
    true
}

#[test]
fn run_committed_sync_semaphore_example_end_to_end() {
    if !toolchain_available("`ql run` sync-sema example test") {
        return;
    }

    let workspace_root = workspace_root();
    let example_root = workspace_root.join("examples/sync-sema");
    assert!(
        example_root.join("src/main.ql").is_file(),
        "[project-run-s4-sync] expected committed example source at `{}`",
        example_root.join("src/main.ql").display()
    );

    // 静态库解析交给测试 support：它用 gnu target 构建，正是 clang/mingw 链接
    // 需要的 ABI。CLI 的自动解析也认识 `--link-input` 已经给了运行时库。
    let Some(staticlib) = support::fiber_runtime_staticlib() else {
        eprintln!("skipping S4.1 sync-sema example run: ql-runtime staticlib unavailable");
        return;
    };

    let mut command = ql_command(&workspace_root);
    command.current_dir(&workspace_root);
    command
        .args(["run"])
        .arg(&example_root)
        .args(["--link-input"])
        .arg(&staticlib);
    let output = run_command_capture(&mut command, "`ql run` sync-sema example");
    let (stdout, stderr) = expect_exit_code(
        "project-run-s4-sync",
        "committed sync-sema example run",
        &output,
        42,
    )
    .expect("the committed sync-sema example should build, run its fibers and exit 42");
    expect_silent_output(
        "project-run-s4-sync",
        "committed sync-sema example run",
        &stdout,
        &stderr,
    )
    .expect("the sync-sema program prints nothing; the exit code is its whole result channel");

    // 退出码 42 已覆盖 semaphore 限流峰值、mutex 无丢更新、WaitGroup 等待与
    // 零许可门；这里再钉住「std.sync 的公开面确实在依赖图里」这一个事实：
    // 依赖清单必须直接声明 std.sync（间接依赖不暴露方法，见示例注释）。
    let manifest = std::fs::read_to_string(example_root.join("qlang.toml"))
        .expect("read examples/sync-sema/qlang.toml");
    assert!(
        manifest.contains("\"std.sync\""),
        "[project-run-s4-sync] the example must depend on std.sync directly"
    );
}
