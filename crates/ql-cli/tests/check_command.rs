mod support;

use support::{
    TempDir, expect_empty_stderr, expect_empty_stdout, expect_exit_code, expect_stderr_contains,
    expect_stdout_contains_all, expect_success, ql_command, run_command_capture, workspace_root,
};

#[test]
fn check_accepts_single_source_file_argument() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-check-command-success");
    let source = temp.write(
        "src/main.ql",
        r#"
fn main() -> Int {
    return 0
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.arg("check").arg(&source);
    let output = run_command_capture(&mut command, "`ql check` single source file");
    let (stdout, stderr) = expect_success(
        "check-command-single-source",
        "`ql check` single source file",
        &output,
    )
    .expect("single-source ql check should succeed");
    expect_stdout_contains_all("check-command-single-source", &stdout, &["ok:", "main.ql"])
        .expect("single-source ql check should report the checked source");
    expect_empty_stderr(
        "check-command-single-source",
        "`ql check` single source file",
        &stderr,
    )
    .expect("single-source ql check should keep stderr empty");
}

#[test]
fn check_rejects_unexpected_arguments_and_options() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-check-command-args");
    let source = temp.write(
        "src/main.ql",
        r#"
fn main() -> Int {
    return 0
}
"#,
    );

    let mut extra_arg_command = ql_command(&workspace_root);
    extra_arg_command
        .arg("check")
        .arg(&source)
        .arg("unexpected.ql");
    let extra_arg_output = run_command_capture(
        &mut extra_arg_command,
        "`ql check` with unexpected extra argument",
    );
    let (stdout, stderr) = expect_exit_code(
        "check-command-argument-validation",
        "`ql check` with unexpected extra argument",
        &extra_arg_output,
        1,
    )
    .expect("extra argument should fail");
    expect_empty_stdout(
        "check-command-argument-validation",
        "`ql check` with unexpected extra argument",
        &stdout,
    )
    .expect("extra argument failure should not print stdout");
    expect_stderr_contains(
        "check-command-argument-validation",
        "`ql check` with unexpected extra argument",
        &stderr,
        "error: unknown `ql check` argument `unexpected.ql`",
    )
    .expect("extra argument failure should identify the rejected argument");

    let mut unknown_option_command = ql_command(&workspace_root);
    unknown_option_command
        .arg("check")
        .arg(&source)
        .arg("--unknown");
    let unknown_option_output = run_command_capture(
        &mut unknown_option_command,
        "`ql check` with unknown option",
    );
    let (stdout, stderr) = expect_exit_code(
        "check-command-argument-validation",
        "`ql check` with unknown option",
        &unknown_option_output,
        1,
    )
    .expect("unknown option should fail");
    expect_empty_stdout(
        "check-command-argument-validation",
        "`ql check` with unknown option",
        &stdout,
    )
    .expect("unknown option failure should not print stdout");
    expect_stderr_contains(
        "check-command-argument-validation",
        "`ql check` with unknown option",
        &stderr,
        "error: unknown `ql check` option `--unknown`",
    )
    .expect("unknown option failure should identify the rejected option");
}

#[test]
fn check_reports_a_cyclic_constant_and_keeps_checking_other_files() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-check-command-cyclic-constant");
    temp.write(
        "src/a_ok.ql",
        r#"
fn main() -> Int {
    return 0
}
"#,
    );
    temp.write(
        "src/b_cycle.ql",
        r#"
const A: Int = A
"#,
    );
    temp.write(
        "src/c_ok.ql",
        r#"
fn main() -> Int {
    return 1
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.arg("check").arg(temp.path().join("src"));
    let output = run_command_capture(
        &mut command,
        "`ql check` over a directory with a cyclic constant",
    );
    let (stdout, stderr) = expect_exit_code(
        "check-command-cyclic-constant",
        "`ql check` over a directory with a cyclic constant",
        &output,
        1,
    )
    .expect("a cyclic constant should fail the check");

    expect_stdout_contains_all(
        "check-command-cyclic-constant",
        &stdout,
        &["ok:", "a_ok.ql", "c_ok.ql"],
    )
    .expect("the files around a cyclic constant should still be checked");
    expect_stderr_contains(
        "check-command-cyclic-constant",
        "`ql check` over a directory with a cyclic constant",
        &stderr,
        "cyclic constant definition `A`",
    )
    .expect("a cyclic constant should be reported as a diagnostic");
}

#[test]
fn check_directory_skips_tests_ui_negatives_unless_requested() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-check-ui-negatives");
    temp.write("src/app.ql", "fn main() -> Int { return 0 }\n");
    temp.write(
        "tests/ui/type_error.ql",
        "fn main() -> Int { return \"not an int\" }\n",
    );

    // File-mode checks skip `tests/ui` negative fixtures by default: they are
    // intentional compile errors and would widen the check baseline.
    let mut command = ql_command(&workspace_root);
    command.arg("check").arg(temp.path());
    let output = run_command_capture(&mut command, "`ql check` over a tree with tests/ui");
    let (stdout, stderr) = expect_success(
        "check-command-ui-negatives-default",
        "`ql check` over a tree with tests/ui",
        &output,
    )
    .expect("`tests/ui` should be skipped unless the check opts in");
    assert!(
        !stdout.contains("tests/ui") && !stderr.contains("tests/ui"),
        "default check output should not mention `tests/ui`: stdout={stdout} stderr={stderr}"
    );

    // The opt-in flag restores the negative fixtures.
    let mut command = ql_command(&workspace_root);
    command
        .arg("check")
        .arg(temp.path())
        .arg("--include-ui-negatives");
    let output = run_command_capture(
        &mut command,
        "`ql check --include-ui-negatives` over a tree with tests/ui",
    );
    let (stdout, stderr) = expect_exit_code(
        "check-command-ui-negatives-opt-in",
        "`ql check --include-ui-negatives` over a tree with tests/ui",
        &output,
        1,
    )
    .expect("`--include-ui-negatives` should analyse the negative fixture");
    assert!(
        stdout.contains("tests/ui") || stderr.contains("tests/ui"),
        "opt-in check should report the `tests/ui` fixture: stdout={stdout} stderr={stderr}"
    );

    // An explicitly requested `tests/ui` directory is always scanned.
    let mut command = ql_command(&workspace_root);
    command.arg("check").arg(temp.path().join("tests/ui"));
    let output = run_command_capture(&mut command, "`ql check tests/ui` explicitly");
    expect_exit_code(
        "check-command-ui-negatives-explicit",
        "`ql check tests/ui` explicitly",
        &output,
        1,
    )
    .expect("an explicit `tests/ui` path should be checked");
}
