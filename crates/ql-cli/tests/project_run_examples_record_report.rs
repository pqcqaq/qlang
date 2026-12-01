mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    expect_empty_stderr, expect_exit_code, expect_file_exists, expect_silent_output,
    expect_snapshot_matches, expect_stdout_contains_all, ql_command, read_normalized_file,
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

/// The stage-A exit gate is a pure-Qlang program a reader would call a real
/// tool. `examples/record-report` is that program: it is not a workspace
/// member, it depends on seven std packages, and its result channel is the exit
/// code plus the fixed-column `report.txt` it renders and then verifies.
///
/// It is exercised in place, from the workspace root, because it resolves its
/// input (`examples/record-report/data/journal.txt`) and its output
/// (`examples/record-report/report.txt`) from there. Both the report and
/// `target/` are gitignored, so a run leaves no tracked artifact behind.
#[test]
fn run_committed_record_report_example_end_to_end() {
    if !toolchain_available("`ql run` record-report example test") {
        return;
    }

    let workspace_root = workspace_root();
    let example_root = workspace_root.join("examples/record-report");
    assert!(
        example_root.join("src/lib.ql").is_file(),
        "[project-run-examples-record-report] expected committed example source at `{}`",
        example_root.join("src/lib.ql").display()
    );

    let output_path = example_root.join("report.txt");
    // A stale report from an earlier run would make the run look successful
    // even if it silently stopped writing, so this run has to produce it.
    let _ = std::fs::remove_file(&output_path);

    let mut command = ql_command(&workspace_root);
    command.current_dir(&workspace_root);
    command.args(["run"]).arg(&example_root);
    let output = run_command_capture(&mut command, "`ql run` record-report example");
    let (stdout, stderr) = expect_exit_code(
        "project-run-examples-record-report",
        "committed record-report example run",
        &output,
        0,
    )
    .expect("the committed record-report example should build and run, exiting 0 on success");
    expect_silent_output(
        "project-run-examples-record-report",
        "committed record-report example run",
        &stdout,
        &stderr,
    )
    .expect("the record-report program prints nothing; the exit code is its whole result channel");
    expect_file_exists(
        "project-run-examples-record-report",
        &output_path,
        "summary report",
        "committed record-report example run",
    )
    .expect("the record-report example should write its report next to its manifest");

    let report = read_normalized_file(&output_path, "record-report report");
    let header: String = report
        .lines()
        .take(5)
        .map(|line| format!("{line}\n"))
        .collect();
    expect_snapshot_matches(
        "project-run-examples-record-report",
        "record-report report header",
        "# record-report 1\n# accepted 216\n# skipped 53\n# rejected 16\n# stores 8\n",
        &header,
    )
    .expect("the report's grouping result should stay pinned");
}

/// The example carries its own self check; it is the part that keeps the tool
/// honest when the compiler or the standard library moves under it.
#[test]
fn committed_record_report_example_passes_its_own_smoke_suite() {
    if !toolchain_available("`ql test` record-report example test") {
        return;
    }

    let workspace_root = workspace_root();
    let example_root = workspace_root.join("examples/record-report");

    let mut command = ql_command(&workspace_root);
    command.current_dir(&workspace_root);
    command.args(["test"]).arg(&example_root);
    let output = run_command_capture(&mut command, "`ql test` record-report example");
    let (stdout, stderr) = expect_exit_code(
        "project-run-examples-record-report",
        "committed record-report example self check",
        &output,
        0,
    )
    .expect("the record-report example's own smoke suite should pass, exiting 0");
    expect_empty_stderr(
        "project-run-examples-record-report",
        "committed record-report example self check",
        &stderr,
    )
    .expect("a passing `ql test` run reports nothing on stderr");
    // The test runner's own summary is part of the contract: a run that exits
    // 0 because it found no test at all is not a green self check.
    expect_stdout_contains_all(
        "project-run-examples-record-report",
        &stdout,
        &["test tests/smoke.ql ... ok", "1 passed; 0 failed"],
    )
    .expect("the record-report example's self check should report one passing test");
}
