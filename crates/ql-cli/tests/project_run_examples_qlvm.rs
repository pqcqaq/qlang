mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    expect_empty_stderr, expect_exit_code, expect_stdout_contains_all, ql_command,
    run_command_capture, workspace_root,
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

/// `examples/qlvm` is a pure-Qlang stack virtual machine, assembler and
/// disassembler: a multi-thousand-line program whose result channel is its
/// stdout check table plus the exit code (`0` when every self check passed).
///
/// It is exercised in place, from the workspace root, because `ql run` resolves
/// the manifest relative to the given directory. The example writes nothing but
/// stdout and `target/` (gitignored), so a run leaves no tracked artifact behind.
#[test]
fn run_committed_qlvm_example_end_to_end() {
    if !toolchain_available("`ql run` qlvm example test") {
        return;
    }

    let workspace_root = workspace_root();
    let example_root = workspace_root.join("examples/qlvm");
    assert!(
        example_root.join("src/lib.ql").is_file(),
        "[project-run-examples-qlvm] expected committed example source at `{}`",
        example_root.join("src/lib.ql").display()
    );

    let mut command = ql_command(&workspace_root);
    command.current_dir(&workspace_root);
    command.args(["run"]).arg(&example_root);
    let output = run_command_capture(&mut command, "`ql run` qlvm example");
    let (stdout, stderr) = expect_exit_code(
        "project-run-examples-qlvm",
        "committed qlvm example run",
        &output,
        0,
    )
    .expect("the committed qlvm example should build and run, exiting 0 when every check passes");
    expect_empty_stderr(
        "project-run-examples-qlvm",
        "committed qlvm example run",
        &stderr,
    )
    .expect("a passing qlvm run reports nothing on stderr");
    // The self-check table is the contract: pin one interpreter case, one
    // assembler diagnostic case, one disassembler case and the verdict line. A
    // run that stopped early would miss the verdict line even if it exited 0.
    expect_stdout_contains_all(
        "project-run-examples-qlvm",
        &stdout,
        &[
            "PASS arithmetic steps=49 code=73",
            "PASS primes steps=1139 code=80",
            "PASS error-unknown-mnemonic steps=1 code=0",
            "PASS roundtrip-primes steps=80 code=80",
            "checks failed: 0",
        ],
    )
    .expect("the qlvm example's check table should stay pinned");
}

/// The example carries its own smoke suite (`tests/smoke.ql`); it is the part
/// that keeps the VM's API honest when the compiler or the standard library
/// moves under it.
#[test]
fn committed_qlvm_example_passes_its_own_smoke_suite() {
    if !toolchain_available("`ql test` qlvm example test") {
        return;
    }

    let workspace_root = workspace_root();
    let example_root = workspace_root.join("examples/qlvm");

    let mut command = ql_command(&workspace_root);
    command.current_dir(&workspace_root);
    command.args(["test"]).arg(&example_root);
    let output = run_command_capture(&mut command, "`ql test` qlvm example");
    let (stdout, stderr) = expect_exit_code(
        "project-run-examples-qlvm",
        "committed qlvm example self check",
        &output,
        0,
    )
    .expect("the qlvm example's own smoke suite should pass, exiting 0");
    expect_empty_stderr(
        "project-run-examples-qlvm",
        "committed qlvm example self check",
        &stderr,
    )
    .expect("a passing `ql test` run reports nothing on stderr");
    expect_stdout_contains_all(
        "project-run-examples-qlvm",
        &stdout,
        &["test tests/smoke.ql ... ok", "1 passed; 0 failed"],
    )
    .expect("the qlvm example's self check should report one passing test");
}
