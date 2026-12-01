mod support;

use support::{
    TempDir, expect_empty_stderr, expect_success, ql_command, run_command_capture, workspace_root,
};

/// A package's `ql check` and its interface emission analyze the module on the
/// same dependency-aware source `ql build` analyzes.
///
/// A module's plain analysis resolves no dependency declaration at all, so a
/// `?` on a dependency's `Result` is refused there: the operand type is an
/// imported path with no variant list to plan the propagation from. `ql build`
/// has always analyzed the bridge-injected copy, so it accepted the program
/// while `ql check` and `ql build --emit-interface` rejected it — one program,
/// two answers. These cases pin that both now use the copy that carries the
/// dependency declarations, and that a real error is still reported.
fn write_result_question_project(prefix: &str) -> TempDir {
    let temp = TempDir::new(prefix);
    let dep_root = temp.path().join("dep");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(dep_root.join("src")).expect("create dependency source tree");
    std::fs::create_dir_all(project_root.join("src")).expect("create package source tree");

    temp.write("dep/qlang.toml", "[package]\nname = \"dep\"\n");
    temp.write(
        "dep/src/lib.ql",
        "\
pub enum Outcome[T, E] {
    Ok(T),
    Err(E),
}

pub fn risky(value: Int) -> Outcome[Int, Int] {
    if value > 0 {
        return Outcome.Ok(value)
    }
    return Outcome.Err(0 - value)
}
",
    );
    temp.write(
        "app/qlang.toml",
        "[package]\nname = \"app\"\n\n[dependencies]\ndep = \"../dep\"\n",
    );
    temp.write(
        "app/src/main.ql",
        "\
use dep.Outcome as Outcome
use dep.risky as risky

fn run(value: Int) -> Outcome[Int, Int] {
    let good: Int = risky(value)?
    return Outcome.Ok(good + 1)
}

fn main() -> Int {
    return 0
}
",
    );
    temp
}

/// `ql check` and `ql build` on a package load its dependencies'
/// interfaces, so the dependency has to have one first.
fn emit_dependency_interface(workspace_root: &std::path::Path, temp: &TempDir) {
    let mut command = ql_command(workspace_root);
    command.current_dir(temp.path());
    command
        .args(["project", "emit-interface"])
        .arg(temp.path().join("dep/qlang.toml"));
    let output = run_command_capture(
        &mut command,
        "`ql project emit-interface` dependency of a question mark package",
    );
    expect_success(
        "emit-dependency-interface",
        "`ql project emit-interface` for the dependency of a `?` package",
        &output,
    )
    .expect("the dependency interface should be emitted");
}

#[test]
fn check_accepts_a_package_whose_question_mark_is_on_a_dependency_result() {
    let workspace_root = workspace_root();
    let temp = write_result_question_project("ql-check-dependency-question-mark");
    emit_dependency_interface(&workspace_root, &temp);

    let mut command = ql_command(&workspace_root);
    command.arg("check").arg(temp.path().join("app"));
    let output = run_command_capture(&mut command, "`ql check` dependency question mark");
    let (stdout, stderr) = expect_success(
        "check-dependency-question-mark",
        "`ql check` on a package using `?` on a dependency enum",
        &output,
    )
    .expect("`?` on a dependency `Result` should check cleanly");
    assert!(
        stdout.contains("ok:") && stdout.contains("main.ql"),
        "expected the checked module in stdout, got {stdout:?}"
    );
    expect_empty_stderr(
        "check-dependency-question-mark",
        "`ql check` on a package using `?` on a dependency enum",
        &stderr,
    )
    .expect("a clean check should keep stderr empty");
}

#[test]
fn build_emits_an_interface_for_a_package_using_question_mark_on_a_dependency_result() {
    let workspace_root = workspace_root();
    let temp = write_result_question_project("ql-build-interface-dependency-question-mark");
    emit_dependency_interface(&workspace_root, &temp);
    let project_root = temp.path().join("app");

    let mut command = ql_command(&workspace_root);
    command.arg("build").arg(&project_root);
    let output = run_command_capture(
        &mut command,
        "`ql build --emit-interface` dependency question mark",
    );
    let (stdout, stderr) = expect_success(
        "build-interface-dependency-question-mark",
        "`ql build --emit-interface` on a package using `?` on a dependency enum",
        &output,
    )
    .expect("interface emission should accept the same program the build accepted");
    assert!(
        stdout.contains("wrote interface:"),
        "expected the emitted interface in stdout, got {stdout:?}"
    );
    expect_empty_stderr(
        "build-interface-dependency-question-mark",
        "`ql build --emit-interface` on a package using `?` on a dependency enum",
        &stderr,
    )
    .expect("a clean interface emission should keep stderr empty");
}

#[test]
fn check_still_reports_a_real_error_in_a_dependency_using_module() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-check-dependency-question-mark-error");
    std::fs::create_dir_all(temp.path().join("app/src")).expect("create package source tree");
    temp.write("app/qlang.toml", "[package]\nname = \"app\"\n");
    temp.write(
        "app/src/main.ql",
        "\
fn helper() -> Int {
    return 1
}

fn run() -> Int {
    let value: Int = helper()?
    return value
}
",
    );

    let mut command = ql_command(&workspace_root);
    command.arg("check").arg(temp.path().join("app"));
    let output = run_command_capture(
        &mut command,
        "`ql check` package error without dependencies",
    );
    let (_stdout, stderr) = support::expect_exit_code(
        "check-dependency-question-mark-error",
        "`ql check` on a package with a real `?` error",
        &output,
        1,
    )
    .expect("a `?` on a plain value should still fail the check");
    assert!(
        stderr.contains("the `?` operator expects a `Result` or `Option` value, found `Int`"),
        "expected the operator diagnostic, got {stderr:?}"
    );
}
