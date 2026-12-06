//! ql-runtime 静态库自动链接的端到端回归（runtime link 自动补齐）。
//!
//! 背景：`go`/`std.chan`/`std.atomic`/`std.thread` 的程序需要链接 ql-runtime 的
//! C ABI（`qlrt_*` 符号），旧流程要求手工 `--link-input`。这里覆盖三条不变量：
//!
//! 1. 项目态 `ql run` 不带 `--link-input` 也能自动定位/链接 ql-runtime 静态库；
//! 2. 显式给错的 `QLANG_RUNTIME_STATICLIB` 时给出可操作诊断，而不是把 clang 的
//!    `undefined reference to qlrt_*` 丢给用户；
//! 3. 不链接的 emit（`llvm-ir`）不解析运行时静态库，产物路径保持 link-stage-only。

mod support;

use std::fs;
use std::path::Path;

use support::{
    TempDir, expect_empty_stderr, expect_exit_code, expect_stderr_contains,
    expect_stderr_not_contains, expect_success, ql_command, run_command_capture, workspace_root,
};

fn toolchain_available(context: &str) -> bool {
    let Ok(_toolchain) = ql_driver::discover_toolchain(&ql_driver::ToolchainOptions::default())
    else {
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

const AUTO_LINK_APP_SOURCE: &str = r#"
use std.chan.chan as chan
use std.option.Option as Option

fn receive_one(channel: chan[Int]) -> Int {
    return match channel.recv() {
        Option.Some(value) => value,
        Option.None => 0 - 1,
    }
}

fn main() -> Int {
    let channel: chan[Int] = chan.new(0)
    let handle = go receive_one(channel)
    channel.send(42)
    let received = handle.join()
    channel.close()
    channel.free()
    return received
}
"#;

#[test]
fn ql_run_auto_links_runtime_staticlib_without_link_input() {
    if !toolchain_available("runtime auto-link project run test") {
        return;
    }
    let Some(staticlib) = support::fiber_runtime_staticlib() else {
        eprintln!("skipping runtime auto-link project run: ql-runtime staticlib unavailable");
        return;
    };

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-runtime-auto-link-project");
    let project_root = temp.path().join("app");
    fs::create_dir_all(project_root.join("src")).expect("create auto-link project source tree");
    temp.write(
        "app/qlang.toml",
        &format!(
            r#"
[package]
name = "autolinkapp"

[dependencies]
"std.chan" = "{}"
"std.option" = "{}"
"#,
            stdlib_dependency_path("chan"),
            stdlib_dependency_path("option"),
        ),
    );
    temp.write("app/src/main.ql", AUTO_LINK_APP_SOURCE);

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.env("QLANG_RUNTIME_STATICLIB", &staticlib);
    command.arg("run").arg(&project_root);
    let output = run_command_capture(&mut command, "`ql run` project without --link-input");
    let (stdout, stderr) = expect_exit_code(
        "runtime-auto-link-project-run",
        "project run without --link-input",
        &output,
        42,
    )
    .expect("project with go/chan should build, link the runtime and exit with the program status");
    assert!(
        stdout.is_empty() && stderr.is_empty(),
        "successful auto-link run should leave stdout/stderr to the program, got stdout={stdout:?} stderr={stderr:?}"
    );
}

#[test]
fn missing_runtime_staticlib_reports_actionable_diagnostic() {
    if !toolchain_available("runtime auto-link diagnostics test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-runtime-auto-link-missing");
    let output_path = temp.path().join("artifact.exe");
    let missing = temp.path().join("missing/libql_runtime.a");
    let mut command = ql_command(&workspace_root);
    command.env("QLANG_RUNTIME_STATICLIB", &missing);
    command.args([
        "build",
        "fixtures/codegen/pass/go_handle_join.ql",
        "--emit",
        "exe",
        "--output",
        &output_path.to_string_lossy(),
    ]);
    let output = run_command_capture(&mut command, "`ql build` with missing runtime staticlib");
    let (_stdout, stderr) = expect_exit_code(
        "runtime-auto-link-missing",
        "build with missing runtime staticlib",
        &output,
        1,
    )
    .expect("missing runtime staticlib should fail the build");
    expect_stderr_contains(
        "runtime-auto-link-missing",
        "missing runtime staticlib build",
        &stderr,
        "QLANG_RUNTIME_STATICLIB",
    )
    .expect("diagnostic should name the override that lets the user supply the static library");
    expect_stderr_not_contains(
        "runtime-auto-link-missing",
        "missing runtime staticlib build",
        &stderr,
        "undefined reference to `qlrt_",
    )
    .expect("the resolver should fail before the linker produces undefined-reference noise");
}

#[test]
fn llvm_ir_emit_does_not_resolve_runtime_staticlib() {
    if !toolchain_available("runtime auto-link IR-only test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-runtime-auto-link-ir");
    let output_path = temp.path().join("artifact.ll");
    let missing = temp.path().join("missing/libql_runtime.a");
    let mut command = ql_command(&workspace_root);
    command.env("QLANG_RUNTIME_STATICLIB", &missing);
    command.args([
        "build",
        "fixtures/codegen/pass/go_handle_join.ql",
        "--emit",
        "llvm-ir",
        "--output",
        &output_path.to_string_lossy(),
    ]);
    let output = run_command_capture(
        &mut command,
        "`ql build --emit llvm-ir` with unavailable runtime staticlib",
    );
    let (_stdout, stderr) = expect_success(
        "runtime-auto-link-ir",
        "IR-only build with unavailable runtime staticlib",
        &output,
    )
    .expect("IR emission has no link stage, so the runtime staticlib must not be required");
    expect_empty_stderr("runtime-auto-link-ir", "IR-only build", &stderr)
        .expect("IR-only build should stay silent on stderr");
    assert!(
        Path::new(&output_path).is_file(),
        "IR-only build should still produce `{}`",
        output_path.display()
    );
}

/// 依赖库能力上报的回归：`std.atomic` 被单独编成 staticlib 时，能力只出现在依赖
/// 库里，项目可执行文件自身的 HIR 看不到 `qlrt_atomic_*`。链接阶段必须把依赖库
/// 上报的能力一起算进来，否则这里会退回 `undefined reference to qlrt_atomic_*`。
const ATOMIC_ONLY_APP_SOURCE: &str = r#"
use std.atomic.AtomicInt as AtomicInt

fn main() -> Int {
    let counter = AtomicInt.new(40)
    counter.fetch_add(2)
    let value = counter.load()
    counter.free()
    return value
}
"#;

#[test]
fn ql_run_links_runtime_for_dependency_only_capability() {
    if !toolchain_available("runtime dependency-only capability test") {
        return;
    }
    let Some(staticlib) = support::fiber_runtime_staticlib() else {
        eprintln!("skipping dependency-only runtime link test: ql-runtime staticlib unavailable");
        return;
    };

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-runtime-dep-capability");
    let project_root = temp.path().join("app");
    fs::create_dir_all(project_root.join("src"))
        .expect("create dep-capability project source tree");
    temp.write(
        "app/qlang.toml",
        &format!(
            r#"
[package]
name = "atomicapp"

[dependencies]
"std.atomic" = "{}"
"#,
            stdlib_dependency_path("atomic"),
        ),
    );
    temp.write("app/src/main.ql", ATOMIC_ONLY_APP_SOURCE);

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.env("QLANG_RUNTIME_STATICLIB", &staticlib);
    command.arg("run").arg(&project_root);
    let output = run_command_capture(
        &mut command,
        "`ql run` project whose dependency library needs the runtime",
    );
    let (stdout, stderr) = expect_exit_code(
        "runtime-dep-capability",
        "project run with dependency-only runtime capability",
        &output,
        42,
    )
    .expect("capabilities reported by the std.atomic staticlib should reach the final link");
    assert!(
        stdout.is_empty() && stderr.is_empty(),
        "successful run should leave stdout/stderr to the program, got stdout={stdout:?} stderr={stderr:?}"
    );
}
