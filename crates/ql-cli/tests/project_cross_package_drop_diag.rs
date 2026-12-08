//! 跨包 `Drop` 的 check 诊断与 test 镜像回归（B1.5 S3）。
//!
//! task-303 的 S3 把「package-under-test 的额外类型需求」改成
//! `BridgeInstallSink` 的输入，并把第三个安装点（test 单元的镜像声明）的声明
//! 拼接收进 `bridge_system_call.rs` 的单一实现。这里的两个项目级用例是那两处
//! 改动的行为闸门：
//!
//! 1. 消费者包对依赖包类型写 `impl Drop` 时，`ql check` 报出既有的拒绝诊断；
//!    不写 `impl Drop` 的对照包仍然 `ql check` 通过。这与 uidiag 的
//!    `project_check_cross_package_drop.rs` 同语义，但文件独立：uidiag 的测试
//!    文件随其分支单独合入，本任务不编辑它。
//! 2. 消费者包自己的 struct 经同包兄弟模块持有依赖包 Drop 类型的字段时，
//!    `ql test` 仍要转发 `impl Drop` 并在测试里观察到析构副作用——即
//!    package-under-test 镜像路径的字段类型需求 / Drop 需求没有丢失。

mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, expect_empty_stdout, expect_exit_code, expect_stderr_contains, expect_success,
    expect_stdout_contains_all, ql_command, run_command_capture, workspace_root,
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

/// 依赖包：导出一个带 `impl Drop` 的类型和一个构造它的函数。
fn write_drop_dependency(temp: &TempDir) {
    temp.write(
        "dep/qlang.toml",
        r#"
[package]
name = "dep"
"#,
    );
    temp.write(
        "dep/src/lib.ql",
        r#"
pub struct Resource {
    pub handle: Int,
}

impl Drop for Resource {
    fn drop(move self) -> Void {
        return
    }
}

pub fn resource_new() -> Resource {
    return Resource { handle: 1 }
}
"#,
    );
}

#[test]
fn check_rejects_consumer_impl_drop_for_dependency_type() {
    let temp = TempDir::new("ql-cross-package-drop-check");
    write_drop_dependency(&temp);
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
dep = "../dep"
"#,
    );
    // 负面：消费者包不能为依赖包的类型写 `impl Drop`。
    temp.write(
        "app/src/main.ql",
        r#"
use dep.Resource as Resource

impl Drop for Resource {
    fn drop(move self) -> Void {
        return
    }
}

fn main() -> Int {
    return 0
}
"#,
    );
    // 对照：同一个依赖包的类型只被使用、不被实现 Drop，check 必须通过。
    temp.write(
        "control/qlang.toml",
        r#"
[package]
name = "control"

[dependencies]
dep = "../dep"
"#,
    );
    temp.write(
        "control/src/main.ql",
        r#"
use dep.Resource as Resource
use dep.resource_new as resource_new

fn main() -> Int {
    let resource: Resource = resource_new()
    return 0
}
"#,
    );

    let workspace_root = workspace_root();
    let temp_root = temp.path();
    let dependency_manifest = temp_root.join("dep/qlang.toml");

    let mut emit_command = ql_command(&workspace_root);
    emit_command.current_dir(temp_root);
    emit_command.args(["project", "emit-interface"]).arg(&dependency_manifest);
    let emit_output = run_command_capture(
        &mut emit_command,
        "`ql project emit-interface` cross package drop dependency",
    );
    expect_success(
        "cross-package-drop-check",
        "`ql project emit-interface`",
        &emit_output,
    )
    .expect("the dependency interface must be emitted before `ql check`");

    let mut negative_command = ql_command(&workspace_root);
    negative_command.current_dir(temp_root);
    negative_command.args(["check"]).arg(temp_root.join("app"));
    let negative_output = run_command_capture(
        &mut negative_command,
        "`ql check` consumer with a dependency Drop impl",
    );
    let (stdout, stderr) = expect_exit_code(
        "cross-package-drop-check",
        "`ql check` of a consumer that implements Drop for a dependency type",
        &negative_output,
        1,
    )
    .expect("implementing Drop for a dependency type must be rejected");
    expect_empty_stdout("cross-package-drop-check", "`ql check`", &stdout)
        .expect("the rejection must not write to stdout");
    expect_stderr_contains(
        "cross-package-drop-check",
        "`ql check`",
        &stderr,
        "`Drop` can only be implemented for a type declared in this package, not for the dependency type `dep.Resource`",
    )
    .expect("the rejection must name the dependency type it refuses to implement Drop for");
    expect_stderr_contains(
        "cross-package-drop-check",
        "`ql check`",
        &stderr,
        "this type",
    )
    .expect("the rejection must point at the offending `impl Drop` receiver type");

    let mut control_command = ql_command(&workspace_root);
    control_command.current_dir(temp_root);
    control_command.args(["check"]).arg(temp_root.join("control"));
    let control_output = run_command_capture(
        &mut control_command,
        "`ql check` consumer that only uses a dependency Drop type",
    );
    let (control_stdout, _control_stderr) = expect_success(
        "cross-package-drop-check",
        "`ql check` of a consumer that only uses a dependency Drop type",
        &control_output,
    )
    .expect("a consumer that only uses a dependency Drop type must still check");
    expect_stdout_contains_all(
        "cross-package-drop-check",
        &control_stdout,
        &["ok:"],
    )
    .expect("a successful package check reports its `ok:` line");
}

#[test]
fn test_mirrors_sibling_struct_field_dependency_drop() {
    if !toolchain_available("`ql test` cross package sibling field Drop") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-cross-package-drop-test");
    let io_path = workspace_root
        .join("stdlib/packages/io")
        .display()
        .to_string()
        .replace('\\', "/");
    let result_path = workspace_root
        .join("stdlib/packages/result")
        .display()
        .to_string()
        .replace('\\', "/");

    // 依赖包：Drop 的析构体把证据写进 `marker.txt`（跨包不可调用，只能靠桥
    // 转发的本地 `impl Drop` 触发）；`Holder` 聚合一个 `Resource` 字段。
    temp.write(
        "dep/qlang.toml",
        &format!(
            r#"
[package]
name = "dep"

[dependencies]
"std.io" = "{io_path}"
"std.result" = "{result_path}"
"#
        ),
    );
    temp.write(
        "dep/src/lib.ql",
        r#"
use std.io.File as File
use std.io.IoError as IoError
use std.io.OpenMode as OpenMode
use std.io.open as open
use std.result.Result as Result

pub struct Resource {
    pub handle: Int,
}

impl Drop for Resource {
    fn drop(move self) -> Void {
        write_marker()
        return
    }
}

fn write_bytes() -> Result[Int, IoError] {
    let file: File = open("marker.txt", OpenMode.Append)?
    let written: Int = file.write("dropped")?
    let closed: Int = file.close()?
    return Result.Ok(written)
}

pub fn write_marker() -> Int {
    let stored: Result[Int, IoError] = write_bytes()
    return match stored {
        Result.Ok(inner) => inner,
        Result.Err(reason) => 0 - 1,
    }
}

fn marker_bytes() -> Result[Int, IoError] {
    let file: File = open("marker.txt", OpenMode.Read)?
    let size: Int = file.size()?
    let closed: Int = file.close()?
    return Result.Ok(size)
}

pub fn marker_size() -> Int {
    let measured: Result[Int, IoError] = marker_bytes()
    return match measured {
        Result.Ok(inner) => inner,
        Result.Err(reason) => 0 - 1,
    }
}

pub fn resource_new() -> Resource {
    return Resource { handle: 1 }
}
"#,
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
dep = "../dep"
"#,
    );
    // 消费者包的两个同包模块：`wrapper` 持有依赖包 Drop 类型，`lib` 通过兄弟
    // 模块聚合 `wrapper.Wrapper`。测试只导入 `app.Outer`，从不导入
    // `dep.Resource`——被镜像声明的字段类型需求必须由 package-under-test 的
    // 额外类型需求传达给依赖桥安装。
    temp.write(
        "app/src/wrapper.ql",
        r#"
package app.wrapper

use dep.Resource as Resource
use dep.resource_new as resource_new

pub struct Wrapper {
    pub resource: Resource,
}

pub fn wrap() -> Wrapper {
    return Wrapper { resource: resource_new() }
}
"#,
    );
    temp.write(
        "app/src/lib.ql",
        r#"
package app

use app.wrapper.Wrapper as Wrapper
use app.wrapper.wrap as wrap
use dep.marker_size as dep_marker_size

pub struct Outer {
    pub wrapper: Wrapper,
}

pub fn make_outer() -> Outer {
    return Outer { wrapper: wrap() }
}

pub fn app_marker_size() -> Int {
    return dep_marker_size()
}
"#,
    );
    temp.write(
        "app/tests/smoke.ql",
        r#"
use app.Outer as Outer
use app.make_outer as make_outer
use app.app_marker_size as app_marker_size

fn drop_through_nested_field() -> Int {
    let outer: Outer = make_outer()
    return 0
}

fn main() -> Int {
    let dropped = drop_through_nested_field()
    if dropped != 0 {
        return 1
    }
    let measured: Int = app_marker_size()
    if measured == 7 {
        return 0
    }
    return 2
}
"#,
    );

    let app_root = temp.path().join("app");
    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["test"]).arg(&app_root);
    let output = run_command_capture(
        &mut command,
        "`ql test` consumer package mirroring a sibling field Drop",
    );
    let (stdout, _stderr) = expect_success(
        "cross-package-drop-test",
        "`ql test` consumer package mirroring a sibling field Drop",
        &output,
    )
    .expect("the mirrored sibling field must forward the dependency destructor");
    expect_stdout_contains_all(
        "cross-package-drop-test",
        &stdout.replace('\\', "/"),
        &[
            "test tests/smoke.ql ... ok",
            "test result: ok. 1 passed; 0 failed",
        ],
    )
    .expect("the package test must pass and observe the dependency destructor");
}
