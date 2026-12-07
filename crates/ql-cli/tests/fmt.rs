mod support;

use support::{
    TempDir, expect_empty_stderr, expect_empty_stdout, expect_exit_code, expect_stderr_contains,
    expect_success, ql_command, run_command_capture, workspace_root,
};

#[test]
fn fmt_write_leaves_an_already_formatted_source_untouched() {
    // `.qi` freshness is decided by comparing modification times, so a
    // `fmt --write` that changes nothing must not bump the source's time.
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-fmt-write-idempotent");
    let source_path = temp.write(
        "src/lib.ql",
        r#"
pub fn one() -> Int {
    return 1
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.arg("fmt").arg(&source_path).arg("--write");
    let first = run_command_capture(&mut command, "`ql fmt --write` on formatted source");
    let (stdout, stderr) = expect_success(
        "fmt-write-idempotent",
        "`ql fmt --write` on formatted source",
        &first,
    )
    .expect("formatting an already formatted source should succeed");
    expect_empty_stdout(
        "fmt-write-idempotent",
        "`ql fmt --write` on formatted source",
        &stdout,
    )
    .expect("formatting should not print the source when writing");
    expect_empty_stderr(
        "fmt-write-idempotent",
        "`ql fmt --write` on formatted source",
        &stderr,
    )
    .expect("formatting should keep stderr empty");

    let before = read_modified(&source_path);
    std::thread::sleep(std::time::Duration::from_millis(1_100));

    let mut command = ql_command(&workspace_root);
    command.arg("fmt").arg(&source_path).arg("--write");
    let second = run_command_capture(&mut command, "`ql fmt --write` on formatted source again");
    expect_success(
        "fmt-write-idempotent",
        "`ql fmt --write` on formatted source again",
        &second,
    )
    .expect("formatting an already formatted source should keep succeeding");

    let after = read_modified(&source_path);
    assert_eq!(
        before, after,
        "`ql fmt --write` rewrote a source it did not change"
    );
}

fn read_modified(path: &std::path::Path) -> std::time::SystemTime {
    std::fs::metadata(path)
        .unwrap_or_else(|error| panic!("stat `{}`: {error}", path.display()))
        .modified()
        .unwrap_or_else(|error| panic!("read modification time of `{}`: {error}", path.display()))
}

#[test]
fn fmt_rejects_unexpected_arguments_and_options() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-fmt-args");
    let source_path = temp.write(
        "src/main.ql",
        r#"
fn main()->Int{
return 0
}
"#,
    );

    let mut extra_arg_command = ql_command(&workspace_root);
    extra_arg_command
        .arg("fmt")
        .arg(&source_path)
        .arg("unexpected.ql");
    let extra_arg_output = run_command_capture(
        &mut extra_arg_command,
        "`ql fmt` with unexpected extra argument",
    );
    let (stdout, stderr) = expect_exit_code(
        "fmt-argument-validation",
        "`ql fmt` with unexpected extra argument",
        &extra_arg_output,
        1,
    )
    .expect("extra argument should fail");
    expect_empty_stdout(
        "fmt-argument-validation",
        "`ql fmt` with unexpected extra argument",
        &stdout,
    )
    .expect("extra argument failure should not print stdout");
    expect_stderr_contains(
        "fmt-argument-validation",
        "`ql fmt` with unexpected extra argument",
        &stderr,
        "error: unknown `ql fmt` argument `unexpected.ql`",
    )
    .expect("extra argument failure should identify the rejected argument");

    let mut unknown_option_command = ql_command(&workspace_root);
    unknown_option_command
        .arg("fmt")
        .arg(&source_path)
        .arg("--unknown");
    let unknown_option_output =
        run_command_capture(&mut unknown_option_command, "`ql fmt` with unknown option");
    let (stdout, stderr) = expect_exit_code(
        "fmt-argument-validation",
        "`ql fmt` with unknown option",
        &unknown_option_output,
        1,
    )
    .expect("unknown option should fail");
    expect_empty_stdout(
        "fmt-argument-validation",
        "`ql fmt` with unknown option",
        &stdout,
    )
    .expect("unknown option failure should not print stdout");
    expect_stderr_contains(
        "fmt-argument-validation",
        "`ql fmt` with unknown option",
        &stderr,
        "error: unknown `ql fmt` option `--unknown`",
    )
    .expect("unknown option failure should identify the rejected option");
}


#[test]
fn fmt_write_keeps_parentheses_around_postfix_operands() {
    // Regression: `(*work).field` used to be reprinted as `*work.field`, which
    // re-parses as `*(work.field)`: a different program that no longer
    // compiles. `fmt --write` has to put the parentheses back.
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-fmt-deref-member");
    let source = r#"
struct Work {
    field: Int,
}

fn read(work: *mut Work) -> Int {
    let x: Int = (*work).field
    return x + (*work).field + 1
}

fn nested(pp: *mut *mut Work) -> Int {
    return (**pp).field
}
"#;
    let source_path = temp.write("src/main.ql", source);

    let mut command = ql_command(&workspace_root);
    command.arg("fmt").arg(&source_path).arg("--write");
    let output = run_command_capture(&mut command, "`ql fmt --write` on deref member source");
    expect_success(
        "fmt-deref-member",
        "`ql fmt --write` on deref member source",
        &output,
    )
    .expect("formatting deref member source should succeed");

    let formatted =
        std::fs::read_to_string(&source_path).expect("read back the formatted deref member source");
    assert!(
        formatted.contains("(*work).field"),
        "expected `(*work).field` to keep its parentheses, got:\n{formatted}"
    );
    assert!(
        formatted.contains("(**pp).field"),
        "expected `(**pp).field` to keep its parentheses, got:\n{formatted}"
    );
    assert!(
        !formatted.contains("*work.field"),
        "`(*work).field` lost its parentheses:\n{formatted}"
    );

    let mut command = ql_command(&workspace_root);
    command.arg("fmt").arg(&source_path).arg("--write");
    let second = run_command_capture(&mut command, "`ql fmt --write` on deref member source again");
    expect_success(
        "fmt-deref-member",
        "`ql fmt --write` on deref member source again",
        &second,
    )
    .expect("formatting the formatted deref member source should succeed");
    let reformatted = std::fs::read_to_string(&source_path)
        .expect("read back the reformatted deref member source");
    assert_eq!(
        formatted, reformatted,
        "`ql fmt --write` should be a fixed point on deref member source"
    );
}

#[test]
fn fmt_check_reports_unformatted_files_without_writing_them() {
    // `ql fmt --check` is a CI gate: it must report the files whose formatting
    // would change, leave every file untouched, and fail when there is at least
    // one of them.
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-fmt-check");
    let formatted_path = temp.write(
        "src/formatted.ql",
        "fn one() -> Int {\n    return 1\n}\n",
    );
    let unformatted_path = temp.write(
        "src/unformatted.ql",
        "fn two()->Int{\nreturn 2\n}\n",
    );
    let unformatted_source = std::fs::read_to_string(&unformatted_path)
        .expect("read the unformatted source before checking");

    let mut command = ql_command(&workspace_root);
    command.arg("fmt").arg(temp.path()).arg("--check");
    let output = run_command_capture(&mut command, "`ql fmt --check` on a tree with one unformatted file");
    let (stdout, stderr) = expect_exit_code(
        "fmt-check",
        "`ql fmt --check` on a tree with one unformatted file",
        &output,
        1,
    )
    .expect("`ql fmt --check` should fail when a file is not formatted");
    expect_empty_stderr(
        "fmt-check",
        "`ql fmt --check` on a tree with one unformatted file",
        &stderr,
    )
    .expect("`ql fmt --check` should keep stderr empty");

    let reported: Vec<&str> = stdout.lines().filter(|line| !line.trim().is_empty()).collect();
    assert_eq!(
        reported.len(),
        1,
        "`ql fmt --check` should report exactly the unformatted file, got:\n{stdout}"
    );
    assert!(
        reported[0].ends_with("unformatted.ql"),
        "`ql fmt --check` reported the wrong file: {}",
        reported[0]
    );
    assert!(
        !reported[0].ends_with("/formatted.ql"),
        "`ql fmt --check` reported a file that is already formatted: {}",
        reported[0]
    );
    assert_eq!(
        std::fs::read_to_string(&unformatted_path).expect("read the unformatted source after checking"),
        unformatted_source,
        "`ql fmt --check` must not write the file it reports"
    );
    assert_eq!(
        std::fs::read_to_string(&formatted_path).expect("read the formatted source after checking"),
        "fn one() -> Int {\n    return 1\n}\n",
        "`ql fmt --check` must not rewrite an already formatted file"
    );

    let mut command = ql_command(&workspace_root);
    command.arg("fmt").arg(&unformatted_path).arg("--write");
    let output = run_command_capture(&mut command, "`ql fmt --write` before `--check`");
    expect_success("fmt-check", "`ql fmt --write` before `--check`", &output)
        .expect("`ql fmt --write` should format the reported file");

    let mut command = ql_command(&workspace_root);
    command.arg("fmt").arg(temp.path()).arg("--check");
    let output = run_command_capture(&mut command, "`ql fmt --check` after `--write`");
    let (stdout, stderr) = expect_success("fmt-check", "`ql fmt --check` after `--write`", &output)
        .expect("`ql fmt --check` should pass once every file is formatted");
    expect_empty_stdout("fmt-check", "`ql fmt --check` after `--write`", &stdout)
        .expect("`ql fmt --check` should not report anything when every file is formatted");
    expect_empty_stderr("fmt-check", "`ql fmt --check` after `--write`", &stderr)
        .expect("`ql fmt --check` should keep stderr empty when every file is formatted");
}

#[test]
fn fmt_check_rejects_mixing_check_and_write() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-fmt-check-conflict");
    let source_path = temp.write("src/main.ql", "fn main() -> Int {\n    return 0\n}\n");

    let mut command = ql_command(&workspace_root);
    command.arg("fmt").arg(&source_path).arg("--check").arg("--write");
    let output = run_command_capture(&mut command, "`ql fmt` with `--check` and `--write`");
    let (stdout, stderr) = expect_exit_code(
        "fmt-check-conflict",
        "`ql fmt` with `--check` and `--write`",
        &output,
        1,
    )
    .expect("`ql fmt --check --write` should be rejected");
    expect_empty_stdout(
        "fmt-check-conflict",
        "`ql fmt` with `--check` and `--write`",
        &stdout,
    )
    .expect("the conflicting-mode failure should not print stdout");
    expect_stderr_contains(
        "fmt-check-conflict",
        "`ql fmt` with `--check` and `--write`",
        &stderr,
        "accepts only one of `--check` and `--write`",
    )
    .expect("the conflicting-mode failure should explain the conflict");
}
