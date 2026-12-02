mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, expect_empty_stdout, expect_exit_code, expect_silent_output, expect_stderr_contains,
    ql_command, run_command_capture, workspace_root,
};

fn toolchain_available(context: &str) -> bool {
    let Ok(_toolchain) = discover_toolchain(&ToolchainOptions::default()) else {
        eprintln!(
            "skipping {context}: no clang-style compiler found via ql-driver toolchain discovery"
        );
        return false;
    };
    true
}

/// A bound the argument does not satisfy is a type error, not a backend error.
///
/// The generic body's receiver member lookup happens in the CLI's source-splice
/// path, so a call that never satisfies the bound used to pass `ql check` and
/// fail later in the backend. Both stages now report the call site.
#[test]
fn check_rejects_a_call_that_does_not_implement_the_bound() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-check-trait-bound-unsatisfied");
    let source = temp.write(
        "src/main.ql",
        r#"
trait Named {
    fn name(self) -> Int;
}

struct Value {
    n: Int,
}

fn shout[T: Named](value: T) -> Int {
    return value.name()
}

fn main() -> Int {
    let value: Value = Value { n: 1 }
    return shout(value)
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.arg("check").arg(&source);
    let output = run_command_capture(&mut command, "`ql check` unsatisfied generic bound");
    let (stdout, stderr) = expect_exit_code(
        "check-trait-bound-unsatisfied",
        "`ql check` unsatisfied generic bound",
        &output,
        1,
    )
    .expect("a call that does not implement the bound should fail `ql check`");
    expect_empty_stdout(
        "check-trait-bound-unsatisfied",
        "`ql check` unsatisfied generic bound",
        &stdout,
    )
    .expect("a rejected program should not print an `ok:` line");
    expect_stderr_contains(
        "check-trait-bound-unsatisfied",
        "`ql check` unsatisfied generic bound",
        &stderr,
        "type `Value` does not implement `Named`, which the bound on `T` requires",
    )
    .expect("the diagnostic should name the unsatisfied bound");
    expect_stderr_contains(
        "check-trait-bound-unsatisfied",
        "`ql check` unsatisfied generic bound",
        &stderr,
        "argument has no matching `impl`",
    )
    .expect("the diagnostic should point at the argument");
}

/// A trait method that carries a body is a member of an implementing type, so the
/// call builds and runs like a method the `impl` restates.
#[test]
fn run_supports_a_trait_default_method() {
    if !toolchain_available("`ql run` trait default method test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-run-trait-default-method");
    let source = temp.write(
        "src/main.ql",
        r#"
trait Named {
    fn name(self) -> Int;
    fn loud(self) -> Int {
        return self.name() + 1
    }
}

struct Value {
    n: Int,
}

impl Named for Value {
    fn name(self) -> Int {
        return self.n
    }
}

fn shout[T: Named](value: T) -> Int {
    return value.loud()
}

fn main() -> Int {
    let value: Value = Value { n: 41 }
    return shout(value)
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.args(["run"]).arg(&source);
    let output = run_command_capture(&mut command, "`ql run` trait default method");
    let (stdout, stderr) = expect_exit_code(
        "run-trait-default-method",
        "`ql run` trait default method",
        &output,
        42,
    )
    .expect("a trait default method should build and run");
    expect_silent_output(
        "run-trait-default-method",
        "`ql run` trait default method",
        &stdout,
        &stderr,
    )
    .expect("the default method program should leave stdout/stderr to the program");
}
