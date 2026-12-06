//! `std.string` 的只读 `StringView` 端到端回归。
//!
//! 这一层和 `ramdon_tests/executable_examples/117_sync_stdlib_string_view.ql`
//! 互补：样例验证的是「单文件里的 ABI 形状」，这里验证的是**跨包的真实调用**
//! （真实的 `stdlib/packages/string`，`ql run <project>`），因此方法导入、
//! 名字解析、`*_view` 变体的类型检查都按用户实际写代码的方式经过一遍。
//!
//! 覆盖四件事：
//! 1. 视图是零拷贝借用：`String.view()` 的 `pointer()` 与 `String.cell()` 相等；
//! 2. 长度是字节长度（`"你好".view().len() == 6`），与 `String.len()` 一致；
//! 3. `*_view` 查询与按值 `String` 查询结论一致，`copy()` 才是唯一的分配路径；
//! 4. 字面量不会隐式变成视图、视图也进不了释放入口 —— 两条限制都以编译错误
//!    的形式如实钉住（不是运行时静默转换，也不是 `free` 放行）。
//!
//! 每个用例都是一个独立小程序，退出码即程序自身的断言结果：回归会变成一个
//! 非零退出码，而不是一个死掉的测试进程。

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
            "[package]\nname = \"string-view-{prefix}\"\n\n{}",
            stdlib_dependencies(&workspace_root)
        ),
    );
    temp.write("app/src/main.ql", source);

    let mut command = ql_command(&workspace_root);
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, format!("`ql run` {context}"));
    let (stdout, stderr) =
        expect_exit_code(prefix, context, &output, expected_exit).unwrap_or_else(|message| {
            panic!("{context} should build and run, exiting {expected_exit}: {message}")
        });
    expect_silent_output(prefix, context, &stdout, &stderr)
        .unwrap_or_else(|message| panic!("{context} should stay silent: {message}"));
}

/// 写一个 `app` 工程并运行，断言它**编译失败**且诊断包含指定片段。
fn run_fixture_expect_error(prefix: &str, context: &str, source: &str, expected_fragment: &str) {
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
            "[package]\nname = \"string-view-{prefix}\"\n\n{}",
            stdlib_dependencies(&workspace_root)
        ),
    );
    temp.write("app/src/main.ql", source);

    let mut command = ql_command(&workspace_root);
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, format!("`ql run` {context}"));
    assert!(
        !output.status.success(),
        "{context} should be rejected before the program starts, got: {output:?}"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        format!("{stdout}{stderr}").contains(expected_fragment),
        "the diagnostic should mention `{expected_fragment}`, got stdout: {stdout} stderr: {stderr}"
    );
}

#[test]
fn run_string_view_borrows_bytes_without_copying() {
    run_fixture(
        "ql-string-view-borrow",
        "borrowing a heap `String` as a view",
        r#"
use std.option.Option as Option
use std.string.String.{view, cell, len, concat}
use std.string.StringView as StringView
use std.string.StringView.{len, is_empty, pointer, byte_at}

fn main() -> Int {
    let heap: String = concat("hello", "world")
    let borrowed: StringView = heap.view()
    if borrowed.len() != 10 {
        return 1
    }
    if borrowed.is_empty() {
        return 2
    }
    // 零拷贝：视图的指针就是 `String` 自身的字节指针。
    if borrowed.pointer() != heap.cell() {
        return 3
    }
    // 长度按字节、不按字符：两个汉字是 6 个 UTF-8 字节。
    let cjk: String = "你好"
    if cjk.len() != 6 {
        return 4
    }
    if cjk.view().len() != 6 {
        return 5
    }
    if match borrowed.byte_at(9) {
        Option.Some(value) => value != 100,
        Option.None => true,
    } {
        return 6
    }
    return 42
}
"#,
        42,
    );
}

#[test]
fn run_string_view_queries_match_owned_methods() {
    run_fixture(
        "ql-string-view-queries",
        "read-only `*_view` queries",
        r#"
use std.option.Option as Option
use std.string.String.{view, concat, starts_with_view, ends_with_view, index_of_view, last_index_of_view, contains_view, order_view}
use std.string.StringView as StringView
use std.string.StringView.{len, starts_with, ends_with, index_of, last_index_of, contains, order}


fn main() -> Int {
    let text: String = concat("alpha", "-beta")
    if !text.starts_with_view("alpha".view()) {
        return 1
    }
    if !text.ends_with_view("beta".view()) {
        return 2
    }
    if text.starts_with_view("beta".view()) {
        return 3
    }
    if !text.contains_view("-".view()) {
        return 4
    }
    if text.contains_view("zzz".view()) {
        return 5
    }
    if match text.index_of_view("-".view()) {
        Option.Some(offset) => offset != 5,
        Option.None => true,
    } {
        return 6
    }
    if match text.last_index_of_view("-".view()) {
        Option.Some(offset) => offset != 5,
        Option.None => true,
    } {
        return 7
    }
    if text.order_view(text.view()) != 0 {
        return 8
    }
    // 视图自己的方法给出同样的结论。
    if !text.view().starts_with("alpha".view()) {
        return 9
    }
    if match text.view().index_of("zzz".view()) {
        Option.Some(offset) => true,
        Option.None => false,
    } {
        return 10
    }
    return 42
}
"#,
        42,
    );
}

#[test]
fn run_string_view_copy_is_a_fresh_allocation() {
    run_fixture(
        "ql-string-view-copy",
        "`StringView.copy()` producing an owned `String`",
        r#"
use std.option.Option as Option
use std.string.String.{view, cell, len, concat, set_byte}
use std.string.StringView as StringView
use std.string.StringView.{len, pointer, byte_at, copy}

fn main() -> Int {
    var text: String = concat("ab", "cd")
    let borrowed: StringView = text.view()
    let copied: String = borrowed.copy()
    if !(copied == text) {
        return 1
    }
    if copied.cell() == text.cell() {
        return 2
    }
    if copied.len() != 4 {
        return 3
    }
    // 复制之后写原串：副本不跟着变，说明 copy 不共享内存。
    text.set_byte(1, 90)
    if !(copied == "abcd") {
        return 4
    }
    if match text.view().byte_at(1) {
        Option.Some(value) => value != 90,
        Option.None => true,
    } {
        return 5
    }
    return 42
}
"#,
        42,
    );
}

#[test]
fn run_string_literal_is_not_implicitly_converted_to_a_view() {
    // 诚实的限制记录：`String` 不会隐式变成 `StringView`，字面量也必须显式
    // `.view()`。这条诊断由类型检查器给出，不是运行时兜底。
    run_fixture_expect_error(
        "ql-string-view-no-implicit",
        "passing a string literal where a view is expected",
        r#"
use std.string.StringView as StringView
use std.string.StringView.{len}

fn take_view(value: StringView) -> Int {
    return value.len()
}

fn main() -> Int {
    return take_view("literal")
}
"#,
        "expected `StringView`, found `String`",
    );
}

#[test]
fn run_string_view_cannot_enter_the_free_entry_point() {
    // 另一个方向的限制：视图不是拥有者，`free_string` 只接受 `String`。
    run_fixture_expect_error(
        "ql-string-view-not-freeable",
        "releasing a `StringView` through the owning entry point",
        r#"
use std.io.free_string as free_string
use std.string.String.{view}

fn main() -> Int {
    let text: String = "abc"
    return free_string(text.view())
}
"#,
        "expected `String`, found `StringView`",
    );
}
