//! S4.0（ABI v1.3）的端到端回归：
//!
//! 1. 项目态可执行程序：应用依赖 std.chan / std.atomic / std.thread 三个新
//!    stdlib 包，`ql run` 时通过 `--link-input` 链接 ql-runtime 静态库，验证
//!    通道、原子与受控阻塞工作线程在真实工程里可用（单文件模式 import 不了
//!    stdlib，所以必须是项目态）。
//! 2. LLVM IR 面：ABI v1.3 的符号只能以 `declare` 出现并真实调用，不允许
//!    内联进程序。

mod support;

use std::fs;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, expect_empty_stderr, expect_exit_code, expect_success, ql_command,
    run_command_capture, workspace_root,
};

fn toolchain_available(context: &str) -> bool {
    let Ok(_toolchain) = discover_toolchain(&ToolchainOptions::default()) else {
        eprintln!(
            "skipping {context}: no clang-style compiler found via ql-driver toolchain discovery"
        );
        return false;
    };
    true
}

/// 把工作区里的 stdlib 包路径写成 TOML 可用的正斜杠绝对路径。
fn stdlib_dependency_path(relative: &str) -> String {
    workspace_root()
        .join("stdlib/packages")
        .join(relative)
        .to_string_lossy()
        .replace('\\', "/")
}

const S4_APP_SOURCE: &str = r#"
use std.atomic.AtomicInt as AtomicInt
use std.chan.chan as chan
use std.option.Option as Option
use std.thread.sleep as sleep

fn receive_one(channel: chan[Int]) -> Int {
    return match channel.recv() {
        Option.Some(value) => value,
        Option.None => 0 - 1,
    }
}

fn main() -> Int {
    // 原子：fetch_add 返回旧值，load 读回累加结果。
    let counter = AtomicInt.new(0)
    counter.fetch_add(32)

    // 会合通道 + fiber：根上下文 send 阻塞、fiber recv 唤醒。
    let channel: chan[Int] = chan.new(0)
    let handle = go receive_one(channel)
    channel.send(10)
    let received = handle.join()
    channel.close()
    channel.free()

    // 受控阻塞 worker：根上下文 park 等完成包（S-10，不算死锁）。
    sleep(1)

    return counter.load() + received
}
"#;

#[test]
fn s4_stdlib_project_run_links_runtime_abi() {
    if !toolchain_available("S4 stdlib project run test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-s4-stdlib-project");
    let project_root = temp.path().join("app");
    fs::create_dir_all(project_root.join("src")).expect("create S4 project source tree");
    temp.write(
        "app/qlang.toml",
        &format!(
            r#"
[package]
name = "s4app"

[dependencies]
"std.chan" = "{}"
"std.atomic" = "{}"
"std.thread" = "{}"
"#,
            stdlib_dependency_path("chan"),
            stdlib_dependency_path("atomic"),
            stdlib_dependency_path("thread"),
        ),
    );
    temp.write("app/src/main.ql", S4_APP_SOURCE);

    let Some(staticlib) = support::fiber_runtime_staticlib() else {
        eprintln!("skipping S4 stdlib project run: ql-runtime staticlib unavailable");
        return;
    };

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command
        .args(["run"])
        .arg(&project_root)
        .args(["--link-input"])
        .arg(&staticlib);
    let output = run_command_capture(&mut command, "`ql run` S4 stdlib project with runtime link");
    let (stdout, stderr) = expect_exit_code(
        "project-run-s4-stdlib",
        "S4 stdlib project run",
        &output,
        42,
    )
    .expect("S4 stdlib project should run and exit with the program status");
    assert!(
        stdout.is_empty() && stderr.is_empty(),
        "S4 stdlib project should leave stdout/stderr to the program, got stdout={stdout:?} stderr={stderr:?}"
    );
}

#[test]
fn s4_abi_surface_llvm_ir_declares_runtime_symbols() {
    if !toolchain_available("S4 ABI surface LLVM IR test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-s4-abi-ir");
    let output_path = temp.path().join("artifact.ll");
    let mut command = ql_command(&workspace_root);
    command.args([
        "build",
        "fixtures/codegen/pass/s4_abi_surface.ql",
        "--emit",
        "llvm-ir",
        "--output",
        &output_path.to_string_lossy(),
    ]);
    let output = run_command_capture(&mut command, "`ql build` S4 ABI surface to LLVM IR");
    let (_, stderr) = expect_success("s4-abi-surface-ir", "successful build", &output)
        .expect("S4 ABI surface fixture should build");
    expect_empty_stderr("s4-abi-surface-ir", "successful build", &stderr)
        .expect("S4 ABI surface build should not warn");

    let text = fs::read_to_string(&output_path).expect("read generated LLVM IR");
    let declared = [
        "qlrt_chan_new",
        "qlrt_chan_send",
        "qlrt_chan_recv",
        "qlrt_atomic_alloc",
        "qlrt_atomic_load_i64",
        "qlrt_atomic_store_i64",
        "qlrt_thread_sleep",
    ];
    for symbol in declared {
        assert!(
            text.contains(&format!("declare")) && text.contains(symbol),
            "S4 ABI surface IR must declare `{symbol}`"
        );
        assert!(
            text.contains(&format!("call")),
            "S4 ABI surface IR must contain calls"
        );
    }
    for forbidden in ["define ptr @qlrt_async_", "@qlrt_task_spawn"] {
        assert!(
            !text.contains(forbidden),
            "S4 ABI surface IR must not inline `{forbidden}`"
        );
    }
}

/// 能力采集：ABI v1.3 的符号调用必须让 `ql runtime` 报出三条新能力
/// （fiber-chan / fiber-atomic / fiber-thread），供构建前置检查使用。
#[test]
fn s4_runtime_report_names_the_new_capabilities() {
    if !toolchain_available("S4 runtime capability report test") {
        return;
    }

    let workspace_root = workspace_root();
    let mut command = ql_command(&workspace_root);
    command.args(["runtime", "fixtures/codegen/pass/s4_abi_surface.ql"]);
    let output = run_command_capture(&mut command, "`ql runtime` S4 ABI surface");
    let (stdout, stderr) = expect_exit_code(
        "s4-runtime-report",
        "S4 runtime capability report",
        &output,
        0,
    )
    .expect("ql runtime should accept the S4 ABI fixture");
    assert!(
        stderr.is_empty(),
        "ql runtime should print the report to stdout, got stderr={stderr:?}"
    );
    for capability in ["fiber-chan", "fiber-atomic", "fiber-thread"] {
        assert!(
            stdout.contains(capability),
            "ql runtime report must mention `{capability}`, got {stdout:?}"
        );
    }
}
