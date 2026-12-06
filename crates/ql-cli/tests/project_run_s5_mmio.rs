//! S5.3-MMIO（ABI v1.5）的宿主端到端回归：
//!
//! 1. 项目态可执行程序依赖 `std.mmio` + `std.memory`，在一块**堆内存**上用
//!    `write8/16/32` → `read8/16/32` 往返，验证 volatile ABI 在真实工程里可
//!    链接、可调用（单文件模式 import 不了 stdlib，所以必须是项目态）。
//! 2. `std.mmio` 不改变 `unsafe` 边界：去掉 `unsafe` 的裸指针解引用仍然报
//!    "dereferencing a raw pointer requires an `unsafe` block"。

mod support;

use std::fs;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{TempDir, expect_exit_code, ql_command, run_command_capture, workspace_root};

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

const S5_MMIO_APP_SOURCE: &str = r#"
use std.memory.alloc_bytes as alloc_bytes
use std.memory.release_bytes as release_bytes
use std.mmio.read8 as read8
use std.mmio.read16 as read16
use std.mmio.read32 as read32
use std.mmio.write8 as write8
use std.mmio.write16 as write16
use std.mmio.write32 as write32

fn main() -> Int {
    // 一块 16 字节的堆内存；malloc 的返回值满足最大对齐，4 字节访问安全。
    let block: *mut U8 = alloc_bytes(16)
    let address: Int = block as Int

    // 32 位：写两次、读两次，必须拿到各自刚写入的值（volatile，不合并）。
    write32(address, 0x11223344 as U32)
    if (read32(address) as Int) != 0x11223344 { return 1 }
    write32(address, 0xAABBCCDD as U32)
    if (read32(address) as Int) != 0xAABBCCDD { return 2 }

    // 16 位：换一个 2 字节对齐的偏移。
    let half_address: Int = address + 8
    write16(half_address, 0xBEEF as U16)
    if (read16(half_address) as Int) != 0xBEEF { return 3 }

    // 8 位：再换一个偏移，写读各一次。
    let byte_address: Int = address + 12
    write8(byte_address, 0x5A as U8)
    if (read8(byte_address) as Int) != 0x5A { return 4 }

    release_bytes(block)
    return 42
}
"#;

#[test]
fn s5_3_mmio_stdlib_project_run_reads_writes_memory() {
    if !toolchain_available("S5.3-MMIO stdlib project run test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-s5-mmio-stdlib-project");
    let project_root = temp.path().join("app");
    fs::create_dir_all(project_root.join("src")).expect("create S5.3-MMIO project source tree");
    temp.write(
        "app/qlang.toml",
        &format!(
            r#"
[package]
name = "mmioapp"

[dependencies]
"std.mmio" = "{}"
"std.memory" = "{}"
"#,
            stdlib_dependency_path("mmio"),
            stdlib_dependency_path("memory"),
        ),
    );
    temp.write("app/src/main.ql", S5_MMIO_APP_SOURCE);

    let Some(staticlib) = support::fiber_runtime_staticlib() else {
        eprintln!("skipping S5.3-MMIO stdlib project run: ql-runtime staticlib unavailable");
        return;
    };

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command
        .args(["run"])
        .arg(&project_root)
        .args(["--link-input"])
        .arg(&staticlib);
    let output = run_command_capture(
        &mut command,
        "`ql run` S5.3-MMIO stdlib project with runtime link",
    );
    let (stdout, stderr) = expect_exit_code(
        "project-run-s5-mmio-stdlib",
        "S5.3-MMIO stdlib project run",
        &output,
        42,
    )
    .expect("S5.3-MMIO stdlib project should run and exit with the program status");
    assert!(
        stdout.is_empty() && stderr.is_empty(),
        "S5.3-MMIO stdlib project should leave stdout/stderr to the program, got stdout={stdout:?} stderr={stderr:?}"
    );
}

#[test]
fn s5_3_mmio_does_not_change_the_unsafe_boundary() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-s5-mmio-unsafe");
    let source_path = temp.write(
        "main.ql",
        r#"
fn main() -> Int {
    var value: Int = 1;
    let pointer: *mut Int = unsafe { &value };
    let read_back = *pointer;
    return read_back
}
"#,
    );
    let mut command = ql_command(&workspace_root);
    command.arg("check").arg(&source_path);
    let output = run_command_capture(&mut command, "`ql check` raw dereference without unsafe");
    let (_stdout, stderr) = expect_exit_code(
        "s5-mmio-unsafe-boundary",
        "`ql check` raw dereference without unsafe",
        &output,
        1,
    )
    .expect("raw dereference outside `unsafe` must be rejected");
    assert!(
        stderr.contains("dereferencing a raw pointer requires an `unsafe` block"),
        "expected the documented unsafe diagnostic, got:\n{stderr}"
    );
}
