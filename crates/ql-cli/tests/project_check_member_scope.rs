mod support;

use std::path::PathBuf;

use support::{
    TempDir, expect_exit_code, expect_stdout_contains_all, expect_success, ql_command,
    run_command_capture, workspace_root,
};

/// A workspace with two members where `packages/broken` has a source error.
///
/// `ql check` must follow the same target-set rule as `ql build` and `ql test`:
/// a workspace path names every member, a package path names only that package. A
/// broken sibling therefore fails `ql check <workspace>` but must not fail
/// `ql check <healthy member>`.
struct MemberScopeProject {
    _temp: TempDir,
    workspace_dir: PathBuf,
    app_root: PathBuf,
    app_source: PathBuf,
    broken_source: PathBuf,
}

fn write_member_scope_project(prefix: &str) -> MemberScopeProject {
    let temp = TempDir::new(prefix);
    let workspace_dir = temp.path().join("workspace");
    let app_root = workspace_dir.join("packages").join("app");
    let broken_root = workspace_dir.join("packages").join("broken");
    let app_source = app_root.join("src").join("lib.ql");
    let broken_source = broken_root.join("src").join("lib.ql");
    std::fs::create_dir_all(app_root.join("src")).expect("create app source directory");
    std::fs::create_dir_all(broken_root.join("src")).expect("create broken source directory");

    temp.write(
        "workspace/qlang.toml",
        r#"
[workspace]
members = ["packages/app", "packages/broken"]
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
        "workspace/packages/app/src/lib.ql",
        r#"
package demo.app

pub fn main() -> Int {
    return 1
}
"#,
    );
    temp.write(
        "workspace/packages/broken/qlang.toml",
        r#"
[package]
name = "broken"
"#,
    );
    temp.write(
        "workspace/packages/broken/src/lib.ql",
        r#"
package demo.broken

pub fn broken() -> Int {
    return not_a_thing
}
"#,
    );

    MemberScopeProject {
        _temp: temp,
        workspace_dir,
        app_root,
        app_source,
        broken_source,
    }
}

#[test]
fn check_member_directory_leaves_broken_sibling_unchecked() {
    let workspace_root = workspace_root();
    let fixture = write_member_scope_project("ql-project-check-member-scope-dir");

    let mut command = ql_command(&workspace_root);
    command.args(["check"]).arg(&fixture.app_root);
    let output = run_command_capture(&mut command, "`ql check` healthy member directory");
    let (stdout, stderr) = expect_success(
        "project-check-member-scope-dir",
        "healthy member ql check",
        &output,
    )
    .expect("ql check on a healthy member should succeed despite a broken sibling");
    let normalized_stdout = stdout.replace('\\', "/");
    expect_stdout_contains_all(
        "project-check-member-scope-dir",
        &normalized_stdout,
        &[&format!(
            "ok: {}",
            fixture.app_source.display().to_string().replace('\\', "/")
        )],
    )
    .expect("member ql check should report the named member's source");
    assert!(
        !normalized_stdout.contains(
            &fixture
                .broken_source
                .display()
                .to_string()
                .replace('\\', "/")
        ),
        "expected member ql check to leave the broken sibling unchecked, got:\n{stdout}"
    );
    assert!(
        stderr.trim().is_empty(),
        "expected member ql check stderr to stay empty, got:\n{stderr}"
    );
}

#[test]
fn check_member_source_file_leaves_broken_sibling_unchecked() {
    let workspace_root = workspace_root();
    let fixture = write_member_scope_project("ql-project-check-member-scope-source");

    let mut command = ql_command(&workspace_root);
    command.args(["check"]).arg(&fixture.app_source);
    let output = run_command_capture(&mut command, "`ql check` healthy member source file");
    expect_success(
        "project-check-member-scope-source",
        "healthy member source ql check",
        &output,
    )
    .expect("ql check on a healthy member source file should succeed despite a broken sibling");
}

#[test]
fn check_broken_member_reports_only_that_member() {
    let workspace_root = workspace_root();
    let fixture = write_member_scope_project("ql-project-check-member-scope-broken");

    let mut command = ql_command(&workspace_root);
    command.args(["check"]).arg(&fixture.broken_source);
    let output = run_command_capture(&mut command, "`ql check` broken member source file");
    let (stdout, stderr) = expect_exit_code(
        "project-check-member-scope-broken",
        "broken member ql check",
        &output,
        1,
    )
    .expect("ql check on a broken member should fail");
    let normalized_stderr = stderr.replace('\\', "/");
    let broken_source = fixture
        .broken_source
        .display()
        .to_string()
        .replace('\\', "/");
    assert!(
        normalized_stderr.contains(&format!("{broken_source}:")),
        "expected broken member ql check to report its own source, got:\n{stderr}"
    );
    assert!(
        normalized_stderr.contains("unresolved value `not_a_thing`"),
        "expected broken member ql check to report the source error, got:\n{stderr}"
    );
    assert!(
        !stdout
            .replace('\\', "/")
            .contains(&fixture.app_source.display().to_string().replace('\\', "/")),
        "expected broken member ql check to leave the healthy sibling unchecked, got:\n{stdout}"
    );
}

#[test]
fn check_workspace_path_still_checks_every_member() {
    let workspace_root = workspace_root();
    let fixture = write_member_scope_project("ql-project-check-member-scope-workspace");

    let mut command = ql_command(&workspace_root);
    command.args(["check"]).arg(&fixture.workspace_dir);
    let output = run_command_capture(&mut command, "`ql check` workspace root");
    let (stdout, stderr) = expect_exit_code(
        "project-check-member-scope-workspace",
        "workspace-root ql check",
        &output,
        1,
    )
    .expect("ql check on a workspace with a broken member should fail");
    let normalized_stdout = stdout.replace('\\', "/");
    expect_stdout_contains_all(
        "project-check-member-scope-workspace",
        &normalized_stdout,
        &[&format!(
            "ok: {}",
            fixture.app_source.display().to_string().replace('\\', "/")
        )],
    )
    .expect("workspace ql check should still check the healthy member");
    assert!(
        stderr.replace('\\', "/").contains(
            &fixture
                .broken_source
                .display()
                .to_string()
                .replace('\\', "/")
        ),
        "expected workspace ql check to check the broken member too, got:\n{stderr}"
    );
    assert!(
        stderr.contains("found 1 failing member(s)"),
        "expected workspace ql check to summarize the failing member, got:\n{stderr}"
    );
}
