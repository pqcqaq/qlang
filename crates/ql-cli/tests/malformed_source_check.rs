//! End-to-end coverage for malformed and boundary Qlang sources.
//!
//! The parser has unit-level robustness coverage in
//! `crates/ql-parser/tests/parser_robustness.rs`; these tests check the same
//! contract through the real `ql check` entry point: a malformed input must
//! fail with exit code 1 and a located diagnostic instead of panicking,
//! aborting or overflowing the stack.

mod support;

use support::{
    TempDir, expect_exit_code, ql_command, run_command_capture, workspace_root,
};

fn check_failing_source(
    prefix: &str,
    file_name: &str,
    source: &str,
    what: &str,
) -> (String, String) {
    let workspace_root = workspace_root();
    let temp = TempDir::new(prefix);
    let path = temp.write(file_name, source);

    let mut command = ql_command(&workspace_root);
    command.arg("check").arg(&path);
    let output = run_command_capture(&mut command, what.to_string());

    expect_exit_code(prefix, what, &output, 1).unwrap_or_else(|error| panic!("{error}"))
}

fn count_error_lines(stderr: &str) -> usize {
    stderr
        .lines()
        .filter(|line| line.trim_start().starts_with("error:"))
        .count()
}

#[test]
fn deep_nesting_is_rejected_without_overflowing_the_stack() {
    let source = format!(
        "fn main() -> Int {{\n    return {}1{};\n}}\n",
        "(".repeat(200),
        ")".repeat(200)
    );
    let (stdout, stderr) = check_failing_source(
        "ql-check-deep-nesting",
        "deep_nesting.ql",
        &source,
        "`ql check` on deeply nested expression",
    );

    assert!(
        stdout.is_empty(),
        "failing check must not write to stdout: {stdout:?}"
    );
    assert!(
        stderr.contains("nested too deeply"),
        "expected a depth-guard diagnostic, got: {stderr}"
    );
    assert!(
        stderr.contains("deep_nesting.ql:"),
        "expected the diagnostic to carry a source location, got: {stderr}"
    );
}

#[test]
fn malformed_literals_report_locations() {
    let source = "const A: Int = \"unterminated\nfn helper() -> Int { return 1 }\n";
    let (stdout, stderr) = check_failing_source(
        "ql-check-malformed-literals",
        "malformed_literals.ql",
        source,
        "`ql check` on unterminated string literal",
    );

    assert!(
        stdout.is_empty(),
        "failing check must not write to stdout: {stdout:?}"
    );
    assert!(
        stderr.contains("unterminated string"),
        "expected an unterminated-string diagnostic, got: {stderr}"
    );
    assert!(
        stderr.contains("malformed_literals.ql:"),
        "expected the diagnostic to carry a source location, got: {stderr}"
    );
}

#[test]
fn each_broken_item_gets_its_own_error() {
    let source = "fn () {}\nfn good() -> Int { return 1 }\nstruct { }\nfn g() -> Int { let x = ; }\n";
    let (stdout, stderr) = check_failing_source(
        "ql-check-recovery",
        "recovery.ql",
        source,
        "`ql check` on several independently broken items",
    );

    assert!(
        stdout.is_empty(),
        "failing check must not write to stdout: {stdout:?}"
    );
    assert!(
        count_error_lines(&stderr) >= 3,
        "expected each broken item to be reported separately, got: {stderr}"
    );
    for expected in ["recovery.ql:1:", "recovery.ql:3:", "recovery.ql:4:"] {
        assert!(
            stderr.contains(expected),
            "expected an error pointing at {expected}, got: {stderr}"
        );
    }
}
