mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, expect_empty_stderr, expect_stdout_contains_all, expect_success, ql_command,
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

/// A two-member workspace whose second member has a failing test.
///
/// `ql test <workspace>` has to run both, so it fails; `ql test <member>`
/// resolves its argument to that member the same way `ql build` and `ql check`
/// do, so it must run only that member's tests and leave the sibling alone.
struct MemberScopeFixture {
    _temp: TempDir,
    workspace_root: std::path::PathBuf,
    passing_member_root: std::path::PathBuf,
    failing_member_root: std::path::PathBuf,
}

fn write_member_scope_workspace(prefix: &str) -> MemberScopeFixture {
    let temp = TempDir::new(prefix);
    let workspace_root = temp.path().join("workspace");
    std::fs::create_dir_all(workspace_root.join("packages/app/src"))
        .expect("create app package source tree");
    std::fs::create_dir_all(workspace_root.join("packages/tool/src"))
        .expect("create tool package source tree");
    temp.write(
        "workspace/qlang.toml",
        r#"
[workspace]
members = ["packages/app", "packages/tool"]
"#,
    );
    temp.write(
        "workspace/packages/app/qlang.toml",
        r#"
[package]
name = "app"
"#,
    );
    temp.write(
        "workspace/packages/tool/qlang.toml",
        r#"
[package]
name = "tool"
"#,
    );
    temp.write(
        "workspace/packages/app/src/lib.ql",
        "pub fn helper() -> Int { return 1 }\n",
    );
    temp.write(
        "workspace/packages/tool/src/lib.ql",
        "pub fn helper() -> Int { return 2 }\n",
    );
    temp.write(
        "workspace/packages/app/tests/smoke.ql",
        "fn main() -> Int { return 0 }\n",
    );
    // The sibling's test fails: running it turns the whole command red, which is
    // exactly what a member-scoped `ql test` must not do.
    temp.write(
        "workspace/packages/tool/tests/fail.ql",
        "fn main() -> Int { return 7 }\n",
    );

    MemberScopeFixture {
        _temp: temp,
        workspace_root: workspace_root.clone(),
        passing_member_root: workspace_root.join("packages/app"),
        failing_member_root: workspace_root.join("packages/tool"),
    }
}

#[test]
fn test_member_directory_runs_only_that_members_tests() {
    if !toolchain_available("`ql test` workspace member directory scope test") {
        return;
    }

    let fixture = write_member_scope_workspace("ql-project-test-member-scope");
    let workspace_root = workspace_root();
    let mut command = ql_command(&workspace_root);
    command.current_dir(fixture._temp.path());
    command.args(["test"]).arg(&fixture.passing_member_root);
    let output = run_command_capture(&mut command, "`ql test` workspace member directory");
    let (stdout, stderr) = expect_success(
        "project-test-member-scope",
        "workspace member directory test",
        &output,
    )
    .expect(
        "`ql test <workspace member>` should run only that member; a failing sibling test must not \
         turn it red",
    );
    expect_empty_stderr(
        "project-test-member-scope",
        "workspace member directory test",
        &stderr,
    )
    .expect("`ql test <workspace member>` should not print stderr");
    expect_stdout_contains_all(
        "project-test-member-scope",
        &stdout.replace('\\', "/"),
        &[
            "test packages/app/tests/smoke.ql ... ok",
            "test result: ok. 1 passed; 0 failed",
        ],
    )
    .expect("`ql test <workspace member>` should run the named member's tests");
    assert!(
        !stdout
            .replace('\\', "/")
            .contains("packages/tool/tests/fail.ql"),
        "`ql test <workspace member>` should not discover sibling member tests: {stdout}"
    );
    assert!(
        !fixture.failing_member_root.join("target").exists(),
        "`ql test <workspace member>` should not build the sibling member"
    );
}

#[test]
fn test_workspace_member_directory_lists_only_that_members_tests() {
    if !toolchain_available("`ql test --list` workspace member directory scope test") {
        return;
    }

    let fixture = write_member_scope_workspace("ql-project-test-member-scope-list");
    let workspace_root = workspace_root();
    let mut command = ql_command(&workspace_root);
    command.current_dir(fixture._temp.path());
    command
        .args(["test"])
        .arg(&fixture.passing_member_root)
        .arg("--list");
    let output = run_command_capture(&mut command, "`ql test --list` workspace member directory");
    let (stdout, stderr) = expect_success(
        "project-test-member-scope-list",
        "workspace member directory listing",
        &output,
    )
    .expect("`ql test --list <workspace member>` should succeed");
    expect_empty_stderr(
        "project-test-member-scope-list",
        "workspace member directory listing",
        &stderr,
    )
    .expect("`ql test --list <workspace member>` should not print stderr");
    expect_stdout_contains_all(
        "project-test-member-scope-list",
        &stdout.replace('\\', "/"),
        &["packages/app/tests/smoke.ql", "test listing: 1 discovered"],
    )
    .expect("`ql test --list <workspace member>` should list the named member's tests");
}

#[test]
fn test_workspace_path_still_runs_every_member() {
    if !toolchain_available("`ql test` workspace path scope test") {
        return;
    }

    let fixture = write_member_scope_workspace("ql-project-test-member-scope-workspace");
    let workspace_root = workspace_root();
    let mut command = ql_command(&workspace_root);
    command.current_dir(fixture._temp.path());
    command.args(["test"]).arg(&fixture.workspace_root);
    let output = run_command_capture(&mut command, "`ql test` workspace path");
    let (_stdout, stderr) = support::expect_exit_code(
        "project-test-member-scope-workspace",
        "workspace path test",
        &output,
        1,
    )
    .expect("`ql test <workspace>` should run every member and report the failing one");
    support::expect_stderr_contains(
        "project-test-member-scope-workspace",
        "workspace path test",
        &stderr,
        "packages/tool/tests/fail.ql",
    )
    .expect("`ql test <workspace>` should run sibling member tests");
}
