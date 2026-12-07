//! S5.3b1 裸机矩阵的 QEMU 回归入口：把 `platform/bare/qemu-matrix.ps1` 当作可复现
//! 的外部验收脚本调用，而不是在 Rust 里重写一遍构建/QEMU 编排。
//!
//! 为什么默认 `#[ignore]`：跑一次需要 (1) 能给 ARM 生成代码的 clang + ELF flavor 的
//! `rust-lld`，(2) `thumbv7m-none-eabi` rustup target（现场构建 ql-runtime bare
//! 静态库），(3) 可用的 `qemu-system-arm`（Windows 原生或 WSL 用户态 wrapper）。
//! CI 不该因为缺这些就红；所以：
//!   - 用例默认 ignore，需要手动 `cargo test -p ql-runtime -- --ignored qemu`；
//!   - 即使显式运行，未设置 `QLANG_QEMU` 时也只打印跳过说明，仍不失败——沿用
//!     `crates/ql-cli/tests/bare_fiber_executable.rs` 的既有约定。
//!
//! 断言在脚本内部完成（退出码 + semihosting stderr + UART serial 三通道），这里只
//! 检查脚本整体结果；失败时把脚本输出原样带进 panic，避免"只看到 exit 1"。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/ has a parent")
        .parent()
        .expect("repo root is above crates/")
        .to_path_buf()
}

/// 跑一次矩阵脚本；返回 None 表示"本机不具备条件，按约定跳过"。
fn run_matrix(mode: &str) -> Option<std::process::Output> {
    if std::env::var_os("QLANG_QEMU").is_none() {
        eprintln!(
            "skipping QEMU matrix ({mode}): set QLANG_QEMU=/path/to/qemu-system-arm \
             (or a wrapper script that forwards its arguments)"
        );
        return None;
    }
    let script = repo_root()
        .join("platform")
        .join("bare")
        .join("qemu-matrix.ps1");
    if !script.exists() {
        eprintln!(
            "skipping QEMU matrix ({mode}): {} is missing",
            script.display()
        );
        return None;
    }
    let mut command;
    #[cfg(windows)]
    {
        command = Command::new("powershell");
        command.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]);
    }
    #[cfg(not(windows))]
    {
        command = Command::new("pwsh");
        command.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]);
    }
    let output = command
        .arg(&script)
        .args(["-Mode", mode])
        .output()
        .unwrap_or_else(|error| panic!("failed to run {}: {error}", script.display()));
    Some(output)
}

fn assert_matrix_passed(mode: &str, output: std::process::Output) {
    if !output.status.success() {
        panic!(
            "QEMU matrix group `{mode}` failed ({:?})\n--- stdout ---\n{}\n--- stderr ---\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("SUMMARY: all groups passed"),
        "matrix script exited 0 without its success summary:\n{stdout}"
    );
}

#[test]
#[ignore = "requires clang(ARM) + ELF rust-lld + thumbv7m target + QLANG_QEMU"]
fn qemu_isr_wake_matrix_group() {
    let Some(output) = run_matrix("IsrWake") else {
        return;
    };
    assert_matrix_passed("IsrWake", output);
}

#[test]
#[ignore = "requires clang(ARM) + ELF rust-lld + thumbv7m target + QLANG_QEMU + git"]
fn qemu_r1_regression_group() {
    // 只回滚 ql-runtime 到修复前提交（默认 ad318e5e）：退出码仍是 0，trap 只在
    // stderr 里。脚本用 git worktree 现场构建旧运行时后自动清理。
    let Some(output) = run_matrix("R1Regression") else {
        return;
    };
    assert_matrix_passed("R1Regression", output);
}

#[test]
#[ignore = "requires clang(ARM) + ELF rust-lld + thumbv7m target + QLANG_QEMU"]
fn qemu_guard_wild_write_matrix_group() {
    // 野写不经过 SP（控制在 `__ql_stacks_start + stride`，即第二个 fiber 栈槽
    // 前方的 MPU 守卫带）：改造后由 MemManage 截住，stderr 带明确诊断，退出码
    // 固定为 3；同组的正例（正常栈访问 + spawn/join）必须仍以 exit 0 通过。
    let Some(output) = run_matrix("GuardWildWrite") else {
        return;
    };
    assert_matrix_passed("GuardWildWrite", output);
}
