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