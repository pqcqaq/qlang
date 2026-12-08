mod support;

use support::{
    TempDir, expect_exit_code, expect_stderr_contains, expect_stdout_contains_all, expect_success,
    ql_command, run_command_capture, workspace_root,
};

/// A directory with no `qlang.toml` above it is checked file by file. When one
/// of those files belongs to a package, the package's own `extend` blocks have
/// to travel with that file, or a method attached to a builtin type reads as
/// `unknown member` — which is why `ql check .` at the repository root used to
/// report every file that used one.
fn write_extend_string_package(temp: &TempDir) {
    temp.write(
        "root/app/qlang.toml",
        r#"
[package]
name = "app"
"#,
    );
    temp.write(
        "root/app/src/lib.ql",
        r#"
extend String {
    pub fn marker(self) -> Int {
        return 7
    }
}
"#,
    );
    temp.write(
        "root/app/tests/smoke.ql",
        r#"
use app.String.marker

fn main() -> Int {
    let text = "abcdefgh"
    if text.marker() != 7 {
        return 1
    }
    return 0
}
"#,
    );
}

#[test]
fn check_of_a_directory_above_a_package_uses_the_package_context() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-check-file-mode-package-context");
    write_extend_string_package(&temp);
    let checked_dir = temp.path().join("root");

    let mut command = ql_command(&workspace_root);
    command.arg("check").arg(&checked_dir);
    let output = run_command_capture(
        &mut command,
        "`ql check` a directory above a package (file mode)",
    );
    let (stdout, stderr) = expect_success(
        "check-file-mode-package-context",
        "`ql check` a directory above a package (file mode)",
        &output,
    )
    .expect("files of a package should be checkable through their package context");
    expect_stdout_contains_all(
        "check-file-mode-package-context",
        &stdout,
        &["ok:", "lib.ql", "smoke.ql"],
    )
    .expect("both package files should be reported as checked");
    assert!(
        stderr.is_empty(),
        "a bridged package file should not report diagnostics, got: {stderr}"
    );
}

#[test]
fn check_of_a_directory_of_loose_sources_still_reports_unknown_member() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-check-file-mode-loose-source");
    let loose_dir = temp.path().join("root");
    temp.write(
        "root/loose.ql",
        r#"
fn main() -> Int {
    let text = "abcdefgh"
    return text.marker()
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.arg("check").arg(&loose_dir);
    let output = run_command_capture(&mut command, "`ql check` a directory with no package");
    let (stdout, stderr) = expect_exit_code(
        "check-file-mode-loose-source",
        "`ql check` a directory with no package",
        &output,
        1,
    )
    .expect("a loose source file cannot resolve a package extend method");
    assert!(
        !stdout.contains("ok:"),
        "a source file that fails to check should not report ok, got: {stdout}"
    );
    expect_stderr_contains(
        "check-file-mode-loose-source",
        "`ql check` a directory with no package",
        &stderr,
        "unknown member `marker` on type `String`",
    )
    .expect("the loose source file should still report the unresolved member");
}

/// `tests/ui` and `tests/codegen/fail` hold deliberate negatives. Their
/// diagnostics are the fixture, so a package context must never rescue them.
#[test]
fn check_of_a_negative_fixture_inside_a_package_keeps_reporting() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-check-file-mode-negative-fixture");
    write_extend_string_package(&temp);
    temp.write(
        "root/app/tests/ui/unknown_member.ql",
        r#"
fn main() -> Int {
    let text = "abcdefgh"
    return text.marker()
}
"#,
    );
    let checked_dir = temp.path().join("root");

    let mut command = ql_command(&workspace_root);
    // Directory scans skip `tests/ui` unless the caller asks for the negatives;
    // this test is about the package context, so ask for them explicitly.
    command
        .arg("check")
        .arg("--include-ui-negatives")
        .arg(&checked_dir);
    let output = run_command_capture(
        &mut command,
        "`ql check` a negative fixture inside a package",
    );
    let (_, stderr) = expect_exit_code(
        "check-file-mode-negative-fixture",
        "`ql check` a negative fixture inside a package",
        &output,
        1,
    )
    .expect("a negative fixture must keep failing even inside a package");
    expect_stderr_contains(
        "check-file-mode-negative-fixture",
        "`ql check` a negative fixture inside a package",
        &stderr,
        "unknown member `marker` on type `String`",
    )
    .expect("the negative fixture should keep its plain diagnostics");
}

/// One package's bridge is rendered once and reused for its files: the context is
/// cached per manifest, so checking two bridged files of one package reports
/// both. (A package's `extend` block reaches its own `tests/` module only —
/// the same limit package-mode `ql check` has.)
#[test]
fn check_of_two_package_files_reports_both_from_one_package_context() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-check-file-mode-package-cache");
    write_extend_string_package(&temp);
    temp.write(
        "root/app/tests/other.ql",
        r#"
use app.String.marker

fn main() -> Int {
    let text = "abcdefgh"
    return text.marker()
}
"#,
    );
    let checked_dir = temp.path().join("root");

    let mut command = ql_command(&workspace_root);
    command.arg("check").arg(&checked_dir);
    let output = run_command_capture(&mut command, "`ql check` two files of one package");
    let (stdout, stderr) = expect_success(
        "check-file-mode-package-cache",
        "`ql check` two files of one package",
        &output,
    )
    .expect("both files of the package should check cleanly");
    expect_stdout_contains_all(
        "check-file-mode-package-cache",
        &stdout,
        &["smoke.ql", "other.ql"],
    )
    .expect("both package files should be reported as checked");
    assert!(
        stderr.is_empty(),
        "a clean package should not report diagnostics, got: {stderr}"
    );
}
