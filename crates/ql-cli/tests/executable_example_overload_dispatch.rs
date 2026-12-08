//! End-to-end check that overloaded functions dispatch to the selected declaration.

mod support;

use std::process::Command;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, executable_output_path, expect_exit_code, expect_file_exists, expect_silent_output,
    expect_success, run_command_capture, run_ql_build_capture, workspace_root,
};

const CASE: &str = "sync_function_overload_dispatch";
const SOURCE: &str = "ramdon_tests/executable_examples/68_sync_function_overload_dispatch.ql";

#[test]
fn sync_function_overload_dispatch_builds_and_runs() {
    let workspace = workspace_root();
    let source = workspace.join(SOURCE);
    assert!(
        source.is_file(),
        "expected the overload dispatch example under `{}`",
        source.display()
    );

    if discover_toolchain(&ToolchainOptions::default()).is_err() {
        eprintln!(
            "skipping {CASE}: no clang-style compiler found via ql-driver toolchain discovery"
        );
        return;
    }

    let temp = TempDir::new(CASE);
    let artifact = executable_output_path(temp.path(), CASE);
    let build = run_ql_build_capture(&workspace, SOURCE, "exe", &artifact, &[]);
    expect_success(CASE, "build", &build).expect("the overload example should build");
    expect_file_exists(CASE, &artifact, "built executable", "build")
        .expect("the build should write the executable");

    let mut run = Command::new(&artifact);
    run.current_dir(&workspace);
    let run = run_command_capture(
        &mut run,
        format!("built executable `{}`", artifact.display()),
    );
    // 成功路径返回 42（语义结果约定）：空操作 `return 0` 不再能冒充通过。
    let (stdout, stderr) =
        expect_exit_code(CASE, "runtime executable", &run, 42).expect("the example should exit 42");
    expect_silent_output(CASE, "executable run", &stdout, &stderr)
        .expect("the example should stay silent");
}
