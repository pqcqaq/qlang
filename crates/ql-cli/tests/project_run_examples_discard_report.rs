mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    expect_empty_stderr, expect_exit_code, expect_silent_output, expect_stdout_contains_all,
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

/// `examples/discard-report` 是 M6b1 的包模式样例：它依赖 `std.array` /
/// `std.core` / `std.option`，在 `ql run`（真实包构建 + bridge）里验证
/// 「丢弃临时值在丢弃点析构」与安全闸同时成立。
///
/// `ql check` 先跑一遍：包检查（文件模式给文件包上下文）要在不生成产物的情况下
/// 接受同一份源码。退出码是程序的结论通道：本地四种丢弃形状各析构一次，
/// `&self` 方法交回的值不析构，合计 10；安全闸失效会变成 17，漏掉析构会是 0。
#[test]
fn committed_discard_report_example_checks_and_runs() {
    if !toolchain_available("`ql check`/`ql run` discard-report example test") {
        return;
    }

    let workspace_root = workspace_root();
    let example_root = workspace_root.join("examples/discard-report");
    assert!(
        example_root.join("src/lib.ql").is_file(),
        "[project-run-examples-discard-report] expected committed example source at `{}`",
        example_root.join("src/lib.ql").display()
    );

    let mut check = ql_command(&workspace_root);
    check.current_dir(&workspace_root);
    check.args(["check"]).arg(&example_root);
    let check_output = run_command_capture(&mut check, "`ql check` discard-report example");
    let (check_stdout, check_stderr) = expect_exit_code(
        "project-run-examples-discard-report",
        "committed discard-report example check",
        &check_output,
        0,
    )
    .expect("the package check should accept the committed discard-report example");
    expect_empty_stderr(
        "project-run-examples-discard-report",
        "committed discard-report example check",
        &check_stderr,
    )
    .expect("a clean `ql check` reports nothing on stderr");
    expect_stdout_contains_all(
        "project-run-examples-discard-report",
        &check_stdout,
        &["ok:", "discard-report", "lib.ql"],
    )
    .expect("the package check should report the file it accepted");

    let mut run = ql_command(&workspace_root);
    run.current_dir(&workspace_root);
    run.args(["run"]).arg(&example_root);
    let run_output = run_command_capture(&mut run, "`ql run` discard-report example");
    let (run_stdout, run_stderr) = expect_exit_code(
        "project-run-examples-discard-report",
        "committed discard-report example run",
        &run_output,
        10,
    )
    .expect("the example reports its destructor count as exit code 10");
    expect_silent_output(
        "project-run-examples-discard-report",
        "committed discard-report example run",
        &run_stdout,
        &run_stderr,
    )
    .expect("the example prints nothing; the exit code is its whole result channel");
}
