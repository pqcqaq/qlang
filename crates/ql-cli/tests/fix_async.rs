//! `ql fix --async` codemod behavior: mechanical rewrites and must-review sites.

mod support;

use std::fs;

use support::{
    TempDir, expect_exit_code, expect_stderr_contains, expect_stdout_contains_all, ql_command,
    run_command_capture, workspace_root,
};

#[test]
fn fix_async_rewrites_mechanical_forms() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-fix-async-rewrite");
    let source = temp.write(
        "program.ql",
        "async fn work(value: Int) -> Int {\n    return value + 1\n}\nasync fn main() -> Int {\n    let task = spawn work(41)\n    return await task\n}\n",
    );

    let mut command = ql_command(&workspace_root);
    command
        .arg("fix")
        .arg("--async")
        .arg("--write")
        .arg(&source);
    let output = run_command_capture(
        &mut command,
        "`ql fix --async --write` on a mechanical program",
    );
    let (stdout, stderr) = expect_exit_code(
        "ql-fix-async-rewrite",
        "`ql fix --async --write` on a mechanical program",
        &output,
        0,
    )
    .unwrap_or_else(|error| panic!("{error}"));
    expect_stdout_contains_all(
        "ql-fix-async-rewrite",
        &stdout,
        &["1 file(s) scanned, 1 rewritten"],
    )
    .unwrap_or_else(|error| panic!("{error}"));
    assert!(stderr.trim().is_empty(), "unexpected stderr: {stderr}");

    let rewritten = fs::read_to_string(&source).expect("rewritten source");
    assert_eq!(
        rewritten,
        "fn work(value: Int) -> Int {\n    return value + 1\n}\nfn main() -> Int {\n    let task = go work(41)\n    return task.join()\n}\n"
    );
}

#[test]
fn fix_async_reports_must_review_sites_without_writing() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-fix-async-review");
    let source = temp.write(
        "program.ql",
        "async fn main() -> Int {\n    let task = spawn existing\n    for await value in [1, 2] {\n        return value\n    }\n    return 0\n}\n",
    );
    let original = fs::read_to_string(&source).expect("original source");

    let mut command = ql_command(&workspace_root);
    command.arg("fix").arg("--async").arg(&source);
    let output = run_command_capture(&mut command, "`ql fix --async` on untyped sites");
    let (stdout, stderr) = expect_exit_code(
        "ql-fix-async-review",
        "`ql fix --async` on untyped sites",
        &output,
        1,
    )
    .unwrap_or_else(|error| panic!("{error}"));
    expect_stdout_contains_all(
        "ql-fix-async-review",
        &stdout,
        &["for value in [1, 2]", "fn main() -> Int"],
    )
    .unwrap_or_else(|error| panic!("{error}"));
    expect_stderr_contains(
        "ql-fix-async-review",
        "must-review report",
        &stderr,
        "must-review:",
    )
    .unwrap_or_else(|error| panic!("{error}"));
    assert!(stderr.contains("`spawn` on an existing value"));
    assert!(stderr.contains("`for await` was rewritten to `for`"));
    assert_eq!(
        fs::read_to_string(&source).expect("original source"),
        original,
        "dry-run must not modify the source"
    );
}

#[test]
fn fix_requires_a_mode_and_a_path() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-fix-async-usage");
    let source = temp.write("program.ql", "fn main() -> Int {\n    return 0\n}\n");

    let mut command = ql_command(&workspace_root);
    command.arg("fix").arg(&source);
    let output = run_command_capture(&mut command, "`ql fix` without a mode");
    let (_, stderr) = expect_exit_code("ql-fix-async-usage", "`ql fix` without a mode", &output, 1)
        .unwrap_or_else(|error| panic!("{error}"));
    expect_stderr_contains(
        "ql-fix-async-usage",
        "missing migration mode",
        &stderr,
        "only `--async` is supported",
    )
    .unwrap_or_else(|error| panic!("{error}"));
}
