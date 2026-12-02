mod support;

use support::{
    TempDir, expect_empty_stderr, expect_success, ql_command, run_command_capture, workspace_root,
};

/// A package's `ql check` reports a `use` declaration that names a symbol its
/// dependency does not export.
///
/// The resolver never asked the dependency interface whether the imported name
/// exists, so `use dep.missing as missing` resolved to nothing in silence: only a
/// later *call* of the name failed, deep in the codegen backend, with a
/// message about the backend rather than about the import. These cases pin the
/// diagnostic at the import, and pin that the imports which do name something
/// (a function, an enum, an enum variant, a module) keep checking cleanly.
fn write_dependency(prefix: &str) -> TempDir {
    let temp = TempDir::new(prefix);
    std::fs::create_dir_all(temp.path().join("dep/src")).expect("create dependency source tree");
    std::fs::create_dir_all(temp.path().join("app/src")).expect("create package source tree");

    temp.write("dep/qlang.toml", "[package]\nname = \"dep\"\n");
    temp.write(
        "dep/src/lib.ql",
        "\
pub const LIMIT: Int = 4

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
        "`ql project emit-interface` dependency of a dangling import package",
    );
    expect_success(
        "emit-dependency-interface",
        "`ql project emit-interface` for the dependency of a dangling import package",
        &output,
    )
    .expect("the dependency interface should be emitted");
}

#[test]
fn check_reports_an_import_of_a_symbol_the_dependency_does_not_export() {
    let workspace_root = workspace_root();
    let temp = write_dependency("ql-check-dependency-dangling-import");
    temp.write(
        "app/src/main.ql",
        "\
use dep.missing as missing

fn main() -> Int {
    return missing(1)
}
",
    );
    emit_dependency_interface(&workspace_root, &temp);

    let mut command = ql_command(&workspace_root);
    command.arg("check").arg(temp.path().join("app"));
    let output = run_command_capture(
        &mut command,
        "`ql check` package importing a missing symbol",
    );
    let (_stdout, stderr) = support::expect_exit_code(
        "check-dependency-dangling-import",
        "`ql check` on a package importing a symbol its dependency does not export",
        &output,
        1,
    )
    .expect("a dangling import should fail the check");
    assert!(
        stderr.contains("package `dep` does not export `missing`"),
        "expected the dangling import diagnostic, got {stderr:?}"
    );
    assert!(
        stderr.contains("main.ql:1:9"),
        "expected the diagnostic at the imported name, got {stderr:?}"
    );
    assert!(
        !stderr.contains("does not support imported value lowering yet"),
        "the backend message should no longer be the first report, got {stderr:?}"
    );
}

#[test]
fn check_reports_an_imported_group_member_the_dependency_does_not_export() {
    let workspace_root = workspace_root();
    let temp = write_dependency("ql-check-dependency-dangling-import-group");
    temp.write(
        "app/src/main.ql",
        "\
use dep.{Outcome, Missing}

fn main() -> Int {
    return 0
}
",
    );
    emit_dependency_interface(&workspace_root, &temp);

    let mut command = ql_command(&workspace_root);
    command.arg("check").arg(temp.path().join("app"));
    let output = run_command_capture(
        &mut command,
        "`ql check` package importing a missing group member",
    );
    let (_stdout, stderr) = support::expect_exit_code(
        "check-dependency-dangling-import-group",
        "`ql check` on a package importing a group member its dependency does not export",
        &output,
        1,
    )
    .expect("a dangling group import should fail the check");
    assert!(
        stderr.contains("package `dep` does not export `Missing`"),
        "expected the dangling group import diagnostic, got {stderr:?}"
    );
}

#[test]
fn check_accepts_imports_that_name_something_the_dependency_exports() {
    let workspace_root = workspace_root();
    let temp = write_dependency("ql-check-dependency-known-import");
    temp.write(
        "app/src/main.ql",
        "\
use dep.Outcome as Outcome
use dep.risky as risky
use dep.Ok as Ok
use dep.LIMIT as LIMIT

fn main() -> Int {
    let outcome: Outcome[Int, Int] = risky(LIMIT)
    return 0
}
",
    );
    emit_dependency_interface(&workspace_root, &temp);

    let mut command = ql_command(&workspace_root);
    command.arg("check").arg(temp.path().join("app"));
    let output = run_command_capture(
        &mut command,
        "`ql check` package importing exported symbols",
    );
    let (stdout, stderr) = expect_success(
        "check-dependency-known-import",
        "`ql check` on a package importing symbols its dependency exports",
        &output,
    )
    .expect("imports naming exported symbols should check cleanly");
    assert!(
        stdout.contains("ok:") && stdout.contains("main.ql"),
        "expected the checked module in stdout, got {stdout:?}"
    );
    expect_empty_stderr(
        "check-dependency-known-import",
        "`ql check` on a package importing symbols its dependency exports",
        &stderr,
    )
    .expect("a clean check should keep stderr empty");
}

#[test]
fn check_accepts_importing_a_dependency_module_itself() {
    let workspace_root = workspace_root();
    let temp = write_dependency("ql-check-dependency-module-import");
    temp.write(
        "app/src/main.ql",
        "\
use dep as dep

fn main() -> Int {
    return 0
}
",
    );
    emit_dependency_interface(&workspace_root, &temp);

    let mut command = ql_command(&workspace_root);
    command.arg("check").arg(temp.path().join("app"));
    let output = run_command_capture(
        &mut command,
        "`ql check` package importing a dependency module",
    );
    expect_success(
        "check-dependency-module-import",
        "`ql check` on a package importing the dependency module itself",
        &output,
    )
    .expect("a module import should check cleanly");
}
