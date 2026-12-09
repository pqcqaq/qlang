//! 集成测试：`qlpp` 预处理接线 + `--stdlib=next` 迁移开关。
//!
//! 覆盖点（对应用户可见契约）：
//! 1. `[package].preprocess` 缺省/`false` 时源文件逐字节走今天的路径，指令不会被
//!    悄悄吞掉（这里用 `#define` 触发词法错误证明「没有预处理」）；
//! 2. `preprocess = true` 时宏与 `#include` 在解析前展开，构建成功；
//! 3. 预处理错误带上源文件的 `文件:行:列` 并以非 0 退出；
//! 4. `--stdlib=next` 能定位 `stdlib2/`（`QLANG_STDLIB_ROOT` 指定夹具根），
//!    缺失时干净报错；`QLANG_STDLIB=next` 环境变量等价。

mod support;

use std::path::PathBuf;

use support::{
    TempDir, expect_empty_stderr, expect_exit_code, expect_stderr_contains,
    expect_stdout_contains_all, expect_success, ql_command, run_command_capture, workspace_root,
};

/// 写一个最小包：`qlang.toml` + 包根下的 `entry.ql`（被构建的源文件，故意不是构建
/// 目标，这样 `ql build <文件>` 走单源路径）+ `src/lib.ql`（只为 `--list` 发现目标），
/// 返回 (临时目录, 包根)。
fn write_package(prefix: &str, manifest_extra: &str, source: &str) -> (TempDir, PathBuf) {
    let temp = TempDir::new(prefix);
    let package_root = temp.path().join("app");
    temp.write(
        "app/qlang.toml",
        &format!("[package]\nname = \"app\"\n{manifest_extra}"),
    );
    temp.write("app/entry.ql", source);
    temp.write("app/src/lib.ql", "pub fn noop() {}\n");
    (temp, package_root)
}

/// 写一个可被 `--stdlib=next` 识别的最小 `stdlib2/` 夹具。
fn write_stdlib2_fixture(temp: &TempDir) {
    temp.write("stdlib2/qlang.toml", "[package]\nname = \"std\"\n");
    temp.write(
        "stdlib2/packages/std/core/qlang.toml",
        "[package]\nname = \"core\"\n",
    );
    temp.write("stdlib2/packages/std/core/src/lib.ql", "pub fn noop() {}\n");
}

#[test]
fn preprocess_off_leaves_directives_to_the_lexer() {
    let workspace_root = workspace_root();
    let (temp, package_root) = write_package(
        "ql-preprocess-off",
        "",
        "#define VALUE 7\nfn main() -> Int {\n    return VALUE\n}\n",
    );
    let source = package_root.join("entry.ql");
    let output_path = temp.path().join("artifacts/main.ll");

    let mut command = ql_command(&workspace_root);
    command
        .arg("build")
        .arg(&source)
        .args(["--emit", "llvm-ir"])
        .arg("-o")
        .arg(&output_path);
    let output = run_command_capture(&mut command, "`ql build` with preprocess disabled");
    let (stdout, stderr) = expect_exit_code(
        "preprocess-off",
        "`ql build` with `[package].preprocess` absent",
        &output,
        1,
    )
    .expect("没有开启预处理时 `#define` 不应被吞掉，构建应失败");
    assert!(
        stdout.trim().is_empty(),
        "失败的构建不应输出构建产物行，实际 stdout：\n{stdout}"
    );
    // 今天的路径原样交给词法分析器：`#` 不是合法源码字符。
    assert!(
        stderr.contains("unexpected character") || stderr.contains('#'),
        "失败信息应来自源码本身（词法错误），实际 stderr：\n{stderr}"
    );
    assert!(!output_path.exists(), "预处理关闭且构建失败时不应留下产物");
}

#[test]
fn preprocess_on_expands_macros_and_package_include_dirs() {
    let workspace_root = workspace_root();
    let (temp, _package_root) = write_package(
        "ql-preprocess-on",
        "preprocess = true\ninclude = [\"vendor\"]\n",
        "#include \"greeting.qlh\"\nfn main() -> Int {\n    return GREETING\n}\n",
    );
    // 头文件不在包根、也不在源文件旁边，只有 `[package].include` 能找到它。
    temp.write("app/vendor/greeting.qlh", "#define GREETING 9\n");
    let source = temp.path().join("app/entry.ql");
    let output_path = temp.path().join("artifacts/main.ll");

    let mut command = ql_command(&workspace_root);
    command
        .arg("build")
        .arg(&source)
        .args(["--emit", "llvm-ir"])
        .arg("-o")
        .arg(&output_path);
    let output = run_command_capture(&mut command, "`ql build` with preprocess enabled");
    let (stdout, stderr) = expect_success(
        "preprocess-on",
        "`ql build` with `[package].preprocess = true`",
        &output,
    )
    .expect("开启预处理后宏与 include 应在解析前展开，构建应成功");
    expect_empty_stderr("preprocess-on", "preprocessed build", &stderr)
        .expect("开启预处理的正常构建不应输出 stderr");
    expect_stdout_contains_all("preprocess-on", &stdout, &["wrote llvm-ir:", "main.ll"])
        .expect("预处理的构建应照常报告产物");
    assert!(output_path.is_file(), "应写出 LLVM IR 产物");
}

#[test]
fn preprocess_error_reports_origin_file_line_column() {
    let workspace_root = workspace_root();
    let (temp, _package_root) = write_package(
        "ql-preprocess-missing-include",
        "preprocess = true\n",
        "#include \"missing.qlh\"\n\nfn main() -> Int {\n    return 0\n}\n",
    );
    let source = temp.path().join("app/entry.ql");

    let mut command = ql_command(&workspace_root);
    command
        .arg("build")
        .arg(&source)
        .args(["--emit", "llvm-ir"]);
    let output = run_command_capture(&mut command, "`ql build` with a missing preprocess include");
    let (stdout, stderr) = expect_exit_code(
        "preprocess-missing-include",
        "`ql build` with a missing `#include`",
        &output,
        1,
    )
    .expect("预处理错误必须让构建失败");
    assert!(
        stdout.trim().is_empty(),
        "预处理错误不应输出半成品，实际 stdout：\n{stdout}"
    );
    expect_stderr_contains(
        "preprocess-missing-include",
        "missing include",
        &stderr,
        "找不到头文件",
    )
    .expect("stderr 应带 qlpp 的缺头文件信息");
    expect_stderr_contains(
        "preprocess-missing-include",
        "missing include",
        &stderr,
        "entry.ql:1:1",
    )
    .expect("诊断应定位到源文件的 `文件:行:列`（第 1 行第 1 列）");
}

#[test]
fn stdlib_next_resolves_fixture_root() {
    let workspace_root = workspace_root();
    let (temp, package_root) =
        write_package("ql-stdlib-next", "", "fn id(x: Int) -> Int { return x }\n");
    write_stdlib2_fixture(&temp);
    let stdlib_root = temp.path().join("stdlib2");

    let mut command = ql_command(&workspace_root);
    command.env("QLANG_STDLIB_ROOT", &stdlib_root);
    command
        .arg("build")
        .arg(&package_root)
        .arg("--list")
        .arg("--stdlib=next");
    let output = run_command_capture(&mut command, "`ql build --list --stdlib=next`");
    let (stdout, stderr) = expect_success(
        "stdlib-next",
        "`ql build --list` with `--stdlib=next`",
        &output,
    )
    .expect("`--stdlib=next` 找到 `stdlib2/` 时应正常执行");
    expect_stdout_contains_all("stdlib-next", &stdout, &["package: app"])
        .expect("`--list` 应照常列出目标");
    assert!(
        stderr.trim().is_empty(),
        "正常选择 stdlib2 时不应输出 stderr，实际：\n{stderr}"
    );
}

#[test]
fn stdlib_next_missing_root_fails_cleanly() {
    let workspace_root = workspace_root();
    let (temp, package_root) = write_package(
        "ql-stdlib-missing",
        "",
        "fn id(x: Int) -> Int { return x }\n",
    );
    // 显式声明一个没有 `qlang.toml` 的目录：即使仓库以后出现 `stdlib2/`，
    // 这个用例也保持「找不到」的确定性。
    let empty_root = temp.path().join("no-stdlib2");

    let mut command = ql_command(&workspace_root);
    command.env("QLANG_STDLIB_ROOT", &empty_root);
    command
        .arg("build")
        .arg(&package_root)
        .arg("--list")
        .arg("--stdlib=next");
    let output = run_command_capture(
        &mut command,
        "`ql build --list --stdlib=next` without stdlib2",
    );
    let (stdout, stderr) = expect_exit_code(
        "stdlib-missing",
        "`ql build --list` with `--stdlib=next` and no `stdlib2/`",
        &output,
        2,
    )
    .expect("找不到 stdlib2 时必须干净失败");
    assert!(
        stdout.trim().is_empty(),
        "选择失败不应打印目标列表，实际 stdout：\n{stdout}"
    );
    expect_stderr_contains(
        "stdlib-missing",
        "missing stdlib2",
        &stderr,
        "--stdlib=next",
    )
    .expect("错误信息应指出 `--stdlib=next`");
    expect_stderr_contains("stdlib-missing", "missing stdlib2", &stderr, "stdlib2/")
        .expect("错误信息应指出缺失的 `stdlib2/` 根");
}

#[test]
fn stdlib_env_fallback_selects_next_and_rejects_unknown_values() {
    let workspace_root = workspace_root();
    let (temp, package_root) =
        write_package("ql-stdlib-env", "", "fn id(x: Int) -> Int { return x }\n");
    write_stdlib2_fixture(&temp);
    let stdlib_root = temp.path().join("stdlib2");

    let mut command = ql_command(&workspace_root);
    command.env("QLANG_STDLIB", "next");
    command.env("QLANG_STDLIB_ROOT", &stdlib_root);
    command.arg("build").arg(&package_root).arg("--list");
    let output = run_command_capture(&mut command, "QLANG_STDLIB=next `ql build --list`");
    let (stdout, _stderr) = expect_success(
        "stdlib-env",
        "`ql build --list` with `QLANG_STDLIB=next`",
        &output,
    )
    .expect("环境变量 `QLANG_STDLIB=next` 应等价于 `--stdlib=next`");
    expect_stdout_contains_all("stdlib-env", &stdout, &["package: app"])
        .expect("环境变量选择的 stdlib2 不应影响目标发现");

    let mut command = ql_command(&workspace_root);
    command.env("QLANG_STDLIB", "classic");
    command.env("QLANG_STDLIB_ROOT", &stdlib_root);
    command.arg("build").arg(&package_root).arg("--list");
    let output = run_command_capture(&mut command, "QLANG_STDLIB=classic `ql build --list`");
    let (_stdout, stderr) = expect_exit_code(
        "stdlib-env-unknown",
        "`ql build --list` with an unknown `QLANG_STDLIB`",
        &output,
        2,
    )
    .expect("不认识的 stdlib 值必须 fail-closed");
    expect_stderr_contains(
        "stdlib-env-unknown",
        "unknown stdlib",
        &stderr,
        "unsupported stdlib",
    )
    .expect("错误信息应说明只支持 `--stdlib=next`");
}
