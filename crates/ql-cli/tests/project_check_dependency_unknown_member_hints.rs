mod support;

use support::{TempDir, ql_command, run_command_capture, workspace_root};

/// 依赖包为内建类型挂了方法、但消费者没有导入方法时，`ql check` 的
/// `unknown member` 诊断要指出是哪个包定义的、导入该怎么写。
///
/// 背景：方法查找只扫当前模块的 `extend` 块，`use` 没写时 `text.shout()` 只会
/// 得到"没有这个成员"。依赖包定义了什么只有加载过依赖接口的分析层知道，所以
/// 提示在 ql-analysis 里追加到同一条诊断上——测试因此走完整条 `ql check` 包
/// 路径，而不仅是 typeck 的单元测试。
fn write_dependency(prefix: &str) -> TempDir {
    let temp = TempDir::new(prefix);
    std::fs::create_dir_all(temp.path().join("dep/src")).expect("create dependency source tree");
    std::fs::create_dir_all(temp.path().join("app/src")).expect("create package source tree");

    temp.write("dep/qlang.toml", "[package]\nname = \"dep\"\n");
    temp.write(
        "dep/src/lib.ql",
        "\
extend String {
    pub fn shout(self) -> String {
        return self
    }
}
",
    );
    temp.write(
        "app/qlang.toml",
        "[package]\nname = \"app\"\n\n[dependencies]\ndep = \"../dep\"\n",
    );
    temp
}

fn emit_dependency_interface(workspace_root: &std::path::Path, temp: &TempDir) {
    let mut command = ql_command(workspace_root);
    command.current_dir(temp.path());
    command
        .args(["project", "emit-interface"])
        .arg(temp.path().join("dep/qlang.toml"));
    let output = run_command_capture(
        &mut command,
        "`ql project emit-interface` for the dependency of a missing method import package",
    );
    support::expect_success(
        "emit-dependency-interface",
        "`ql project emit-interface` for the dependency of a missing method import package",
        &output,
    )
    .expect("the dependency interface should be emitted");
}

#[test]
fn check_lists_the_dependency_that_defines_a_missing_builtin_method() {
    let workspace_root = workspace_root();
    let temp = write_dependency("ql-check-dependency-unknown-member-hint");
    temp.write(
        "app/src/main.ql",
        "\
fn main() -> Int {
    let text: String = \"ab\"
    let shouted: String = text.shout()
    return 0
}
",
    );
    emit_dependency_interface(&workspace_root, &temp);

    let mut command = ql_command(&workspace_root);
    command.arg("check").arg(temp.path().join("app"));
    let output = run_command_capture(
        &mut command,
        "`ql check` package calling an unimported dependency method",
    );
    let (_stdout, stderr) = support::expect_exit_code(
        "check-dependency-unknown-member-hint",
        "`ql check` on a package calling a dependency's builtin method without importing it",
        &output,
        1,
    )
    .expect("the missing method import should fail the check");

    assert!(
        stderr.contains("unknown member `shout` on type `String`"),
        "expected the plain unknown member diagnostic, got {stderr:?}"
    );
    assert!(
        stderr.contains("`dep` defines `shout` for `String`"),
        "expected the defining package in a note, got {stderr:?}"
    );
    assert!(
        stderr.contains("use dep.String.shout"),
        "expected the import that attaches the method, got {stderr:?}"
    );
}

#[test]
fn check_keeps_the_plain_diagnostic_when_no_dependency_defines_the_member() {
    let workspace_root = workspace_root();
    let temp = write_dependency("ql-check-dependency-unknown-member-hint-empty");
    temp.write(
        "app/src/main.ql",
        "\
fn main() -> Int {
    let text: String = \"ab\"
    return text.missing()
}
",
    );
    emit_dependency_interface(&workspace_root, &temp);

    let mut command = ql_command(&workspace_root);
    command.arg("check").arg(temp.path().join("app"));
    let output = run_command_capture(
        &mut command,
        "`ql check` package calling a member nothing defines",
    );
    let (_stdout, stderr) = support::expect_exit_code(
        "check-dependency-unknown-member-hint-empty",
        "`ql check` on a package calling a member nothing defines",
        &output,
        1,
    )
    .expect("the unknown member should fail the check");

    assert!(
        stderr.contains("unknown member `missing` on type `String`"),
        "expected the plain unknown member diagnostic, got {stderr:?}"
    );
    assert!(
        !stderr.contains("defines `missing`"),
        "no dependency defines it, so no hint should be printed, got {stderr:?}"
    );
}
