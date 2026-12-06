//! `String + String`（M4.1）在真实工程里的端到端回归。
//!
//! `ramdon_tests/executable_examples/130_sync_string_concat.ql` 钉的是单文件
//! ABI 形状，这一层钉的是**跨包的真实调用**：`String + String` 走完
//! typeck → MIR `StringConcat` → `malloc` + `memcpy`，得到一块真正归当前
//! 程序所有的堆内存，可以交给 `std.io.free_string` 释放（返回 0）；而字面量
//! 不是所有者，`free_string` 必须拒绝（返回 1）。
//!
//! 覆盖三件事：
//! 1. 字面量、变量、参数、链式相加的结果内容与字节长度正确；
//! 2. 拼接结果**拥有**自己的块：`free_string` 返回 0，析构后进程仍健康；
//! 3. 字面量与拼接输入不被移动：拼接只拷贝字节，操作数保持可读。
//!
//! 每个用例都是一个独立小程序，退出码即程序自身的断言结果。

mod support;

use std::path::Path;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, expect_exit_code, expect_silent_output, ql_command, run_command_capture,
    workspace_root,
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

/// 每个 fixture 都依赖真实的标准库包（绝对路径，指向当前 checkout，不复制快照）。
fn stdlib_dependencies(workspace_root: &Path) -> String {
    let packages = workspace_root.join("stdlib/packages");
    let mut manifest = String::from("[dependencies]\n");
    for name in ["string", "option", "result", "io", "memory", "array"] {
        let path = packages.join(name);
        let path = path
            .to_str()
            .expect("the standard library path is valid UTF-8")
            .replace('\\', "/");
        manifest.push_str(&format!("\"std.{name}\" = \"{path}\"\n"));
    }
    manifest
}

/// 写一个 `app` 工程并运行，断言退出码是程序自己选的值、且两边都没有输出。
fn run_fixture(prefix: &str, context: &str, source: &str, expected_exit: i32) {
    if !toolchain_available(context) {
        return;
    }
    let workspace_root = workspace_root();
    let temp = TempDir::new(prefix);
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(project_root.join("src")).expect("create fixture source tree");
    temp.write(
        "app/qlang.toml",
        &format!(
            "[package]\nname = \"string-concat-{prefix}\"\n\n{}",
            stdlib_dependencies(&workspace_root)
        ),
    );
    temp.write("app/src/main.ql", source);

    let mut command = ql_command(&workspace_root);
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, format!("`ql run` {context}"));
    let (stdout, stderr) = expect_exit_code(prefix, context, &output, expected_exit)
        .unwrap_or_else(|message| {
            panic!("{context} should build and run, exiting {expected_exit}: {message}")
        });
    expect_silent_output(prefix, context, &stdout, &stderr)
        .unwrap_or_else(|message| panic!("{context} should stay silent: {message}"));
}

#[test]
fn run_string_concat_owns_a_releasable_heap_block() {
    run_fixture(
        "ql-string-concat-owns",
        "concatenating two heap `String`s and releasing the result",
        r#"
use std.string.String.{len}
use std.io.free_string as free_string

fn join_labels(left: String, right: String) -> String {
    return left + right
}

fn main() -> Int {
    let a: String = "a"
    let b: String = "b"
    // 字面量 + 字面量、变量 + 变量、参数拼接、链式相加：内容与字节长度一致。
    let literal_pair: String = "a" + "b"
    let variable_pair: String = a + b
    if literal_pair != variable_pair {
        return 1
    }
    if variable_pair != "ab" {
        return 2
    }
    if variable_pair.len() != 2 {
        return 3
    }
    let from_params: String = join_labels(a, b)
    if from_params != "ab" {
        return 5
    }
    let chained: String = a + b + "c"
    if chained != "abc" {
        return 6
    }
    if chained.len() != 3 {
        return 7
    }
    // 拼接只拷贝字节：两个输入在拼接之后仍然可读。
    if a != "a" {
        return 8
    }
    if b != "b" {
        return 9
    }
    // 结果是归当前程序所有的堆块：`free_string` 接受它（0），逐块释放。
    if free_string(variable_pair) != 0 {
        return 10
    }
    if free_string(from_params) != 0 {
        return 11
    }
    if free_string(chained) != 0 {
        return 12
    }
    if free_string(literal_pair) != 0 {
        return 13
    }
    // 字面量不是所有者：释放入口必须拒绝（1），进程继续健康运行。
    if free_string(a) != 1 {
        return 14
    }
    if free_string("literal") != 1 {
        return 15
    }
    return 42
}
"#,
        42,
    );
}

#[test]
fn run_string_concat_handles_empty_and_utf8_in_a_project() {
    run_fixture(
        "ql-string-concat-utf8",
        "concatenating empty and multi-byte strings in a project",
        r#"
use std.string.String.{len}
use std.io.free_string as free_string

fn main() -> Int {
    // 每一侧都按 UTF-8 字节计：中 = 3，文 = 3，🙂 = 4，x = 1。
    let empty: String = ""
    let chinese: String = "中" + "文"
    if chinese != "中文" {
        return 1
    }
    if chinese.len() != 6 {
        return 2
    }
    let emoji: String = "🙂" + "x"
    if emoji != "🙂x" {
        return 3
    }
    if emoji.len() != 5 {
        return 4
    }
    // 空串只是长度加法：结果长度 0，但仍是可释放的独立堆块。
    let left_empty: String = empty + "中文"
    if left_empty != "中文" {
        return 5
    }
    let right_empty: String = "中文" + empty
    if right_empty != "中文" {
        return 6
    }
    let both_empty: String = empty + empty
    if both_empty != empty {
        return 7
    }
    if both_empty.len() != 0 {
        return 8
    }
    if free_string(chinese) != 0 {
        return 9
    }
    if free_string(emoji) != 0 {
        return 10
    }
    if free_string(left_empty) != 0 {
        return 11
    }
    if free_string(right_empty) != 0 {
        return 12
    }
    if free_string(both_empty) != 0 {
        return 13
    }
    // 拼接没有破坏输入：字面量仍然原样可读。
    if empty != "" {
        return 14
    }
    return 42
}
"#,
        42,
    );
}
