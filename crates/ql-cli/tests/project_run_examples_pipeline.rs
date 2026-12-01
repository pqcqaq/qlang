mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    expect_exit_code, expect_file_exists, expect_silent_output, expect_snapshot_matches,
    ql_command, read_normalized_file, run_command_capture, workspace_root,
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

/// The phase-A exit gate is a pure-Qlang program that `ql build` + `ql run` end to
/// end. `examples/stdlib-pipeline` is that program: it is not a workspace member,
/// it depends on two std packages, and its whole result channel is the exit code
/// plus `target/examples/stdlib-pipeline/summary.tsv`.
///
/// The example is exercised in place, from the workspace root, because it reads its
/// input (`examples/stdlib-pipeline/data/sales.tsv`) and writes its output
/// (`target/examples/...`) relative to the working directory. Both directories are
/// gitignored, so the run leaves no tracked artifact behind.
#[test]
fn run_committed_stdlib_pipeline_example_end_to_end() {
    if !toolchain_available("`ql run` stdlib-pipeline example test") {
        return;
    }

    let workspace_root = workspace_root();
    let example_root = workspace_root.join("examples/stdlib-pipeline");
    assert!(
        example_root.join("src/main.ql").is_file(),
        "[project-run-examples-pipeline] expected committed example source at `{}`",
        example_root.join("src/main.ql").display()
    );

    let output_path = workspace_root.join("target/examples/stdlib-pipeline/summary.tsv");
    // A stale summary from an earlier run would make the run look successful even
    // if it silently stopped writing, so the file has to be produced by this run.
    let _ = std::fs::remove_file(&output_path);

    let mut command = ql_command(&workspace_root);
    command.current_dir(&workspace_root);
    command.args(["run"]).arg(&example_root);
    let output = run_command_capture(&mut command, "`ql run` stdlib-pipeline example");
    let (stdout, stderr) = expect_exit_code(
        "project-run-examples-pipeline",
        "committed stdlib-pipeline example run",
        &output,
        42,
    )
    .expect("the committed stdlib-pipeline example should build and run, exiting 42 on success");
    expect_silent_output(
        "project-run-examples-pipeline",
        "committed stdlib-pipeline example run",
        &stdout,
        &stderr,
    )
    .expect(
        "the stdlib-pipeline program prints nothing; the exit code is its whole result channel",
    );
    expect_file_exists(
        "project-run-examples-pipeline",
        &output_path,
        "pipeline summary",
        "committed stdlib-pipeline example run",
    )
    .expect("the stdlib-pipeline example should write its summary to `target/examples/`");

    let summary = read_normalized_file(&output_path, "stdlib-pipeline summary");
    let header: String = summary
        .lines()
        .take(4)
        .map(|line| format!("{line}\n"))
        .collect();
    expect_snapshot_matches(
        "project-run-examples-pipeline",
        "stdlib-pipeline summary header",
        "# records: 7\n# skipped: 5\n# keys: 4\n# total: 139\n",
        &header,
    )
    .expect("the pipeline's grouping result should stay pinned");
}
