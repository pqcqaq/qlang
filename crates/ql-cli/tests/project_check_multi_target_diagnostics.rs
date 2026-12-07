mod support;

use support::{
    TempDir, expect_exit_code, expect_stderr_contains, expect_stderr_not_contains,
    expect_stdout_contains_all, ql_command, run_command_capture, workspace_root,
};

/// A package with a broken library target and a broken binary target used to
/// report only the first failing source (`src/lib.ql`); the binary's type error
/// stayed masked. Both targets are now checked and their diagnostics are
/// aggregated under stable `path (kind)` labels.
#[test]
fn check_package_dir_reports_every_failing_target() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-check-multi-target-diagnostics");
    let app_root = temp.path().join("workspace").join("app");
    let lib_source = app_root.join("src").join("lib.ql");
    let bin_source = app_root.join("src").join("main.ql");
    std::fs::create_dir_all(app_root.join("src"))
        .expect("create package source root for multi-target test");

    temp.write(
        "workspace/app/qlang.toml",
        r#"
[package]
name = "app"

[[bin]]
path = "src/main.ql"
"#,
    );
    temp.write(
        "workspace/app/src/lib.ql",
        r#"
package demo.app

pub fn broken( -> Int {
    return 1
}
"#,
    );
    temp.write(
        "workspace/app/src/main.ql",
        r#"
fn main() -> Int {
    let bad: Bool = 1
    return 0
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.args(["check"]).arg(&app_root);
    let output = run_command_capture(&mut command, "`ql check` package multi-target diagnostics");
    let (_stdout, stderr) = expect_exit_code(
        "project-check-multi-target-diagnostics",
        "direct package ql check with multiple failing targets",
        &output,
        1,
    )
    .expect("direct package ql check with multiple failing targets should fail");
    let normalized_stderr = stderr.replace('\\', "/");
    let manifest_display = app_root
        .join("qlang.toml")
        .display()
        .to_string()
        .replace('\\', "/");
    let lib_display = lib_source.display().to_string().replace('\\', "/");
    let bin_display = bin_source.display().to_string().replace('\\', "/");
    let lib_label = format!("{lib_display} (lib)");
    let bin_label = format!("{bin_display} (bin)");
    let summary = "error: `ql check` found 2 failing source file(s)";
    let labels = format!("note: failing source files: {lib_label}, {bin_label}");
    let package_note = format!("note: failing package manifest: {manifest_display}");
    let rerun_hint =
        format!("hint: rerun `ql check {manifest_display}` after fixing the package sources");

    expect_stderr_contains(
        "project-check-multi-target-diagnostics",
        "direct package ql check with multiple failing targets",
        &normalized_stderr,
        &format!("{lib_display}:"),
    )
    .expect("the failing library target should be reported");
    expect_stderr_contains(
        "project-check-multi-target-diagnostics",
        "direct package ql check with multiple failing targets",
        &normalized_stderr,
        &format!("{bin_display}:"),
    )
    .expect("the failing binary target should be reported instead of being masked");
    expect_stderr_contains(
        "project-check-multi-target-diagnostics",
        "direct package ql check with multiple failing targets",
        &normalized_stderr,
        summary,
    )
    .expect("the failure summary should count every failing target");
    expect_stderr_contains(
        "project-check-multi-target-diagnostics",
        "direct package ql check with multiple failing targets",
        &normalized_stderr,
        &labels,
    )
    .expect("every failing target should carry a stable path and target-kind label");
    expect_stderr_contains(
        "project-check-multi-target-diagnostics",
        "direct package ql check with multiple failing targets",
        &normalized_stderr,
        &package_note,
    )
    .expect("the aggregated failure should still point at the package manifest");
    expect_stderr_contains(
        "project-check-multi-target-diagnostics",
        "direct package ql check with multiple failing targets",
        &normalized_stderr,
        &rerun_hint,
    )
    .expect("the aggregated failure should still suggest rerunning the package");

    let summary_index = normalized_stderr
        .find(summary)
        .expect("multi-target failure summary should be present");
    let labels_index = normalized_stderr
        .find(&labels)
        .expect("multi-target failing source labels should be present");
    let rerun_hint_index = normalized_stderr
        .find(&rerun_hint)
        .expect("multi-target rerun hint should be present");
    assert!(
        package_note_is_before(&normalized_stderr, &package_note, summary_index)
            && summary_index < labels_index
            && labels_index < rerun_hint_index,
        "expected manifest note, summary, labels and rerun hint in order, got:\n{stderr}"
    );
}

fn package_note_is_before(stderr: &str, package_note: &str, summary_index: usize) -> bool {
    stderr
        .find(package_note)
        .is_some_and(|note_index| note_index < summary_index)
}

#[test]
fn check_package_dir_json_reports_every_failing_target() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-check-multi-target-json");
    let app_root = temp.path().join("workspace").join("app");
    let lib_source = app_root.join("src").join("lib.ql");
    let bin_source = app_root.join("src").join("main.ql");
    std::fs::create_dir_all(app_root.join("src"))
        .expect("create package source root for multi-target json test");

    temp.write(
        "workspace/app/qlang.toml",
        r#"
[package]
name = "app"

[[bin]]
path = "src/main.ql"
"#,
    );
    temp.write(
        "workspace/app/src/lib.ql",
        r#"
package demo.app

pub fn broken( -> Int {
    return 1
}
"#,
    );
    temp.write(
        "workspace/app/src/main.ql",
        r#"
fn main() -> Int {
    let bad: Bool = 1
    return 0
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.args(["check", "--json"]).arg(&app_root);
    let output = run_command_capture(
        &mut command,
        "`ql check --json` package multi-target diagnostics",
    );
    let (stdout, stderr) = expect_exit_code(
        "project-check-multi-target-json",
        "direct package ql check json with multiple failing targets",
        &output,
        1,
    )
    .expect("direct package ql check json with multiple failing targets should fail");
    assert!(
        stderr.is_empty(),
        "json mode should keep stderr empty, got:\n{stderr}"
    );
    let normalized_stdout = stdout.replace('\\', "/");
    expect_stdout_contains_all(
        "project-check-multi-target-json",
        &normalized_stdout,
        &[
            "\"schema\": \"ql.check.v1\"",
            "\"status\": \"diagnostics\"",
            &format!(
                "\"{}\"",
                lib_source.display().to_string().replace('\\', "/")
            ),
            &format!(
                "\"{}\"",
                bin_source.display().to_string().replace('\\', "/")
            ),
            &format!(
                "\"{}\"",
                app_root
                    .join("qlang.toml")
                    .display()
                    .to_string()
                    .replace('\\', "/")
            ),
        ],
    )
    .expect("json mode should carry both failing target files and their owner manifest");
}

/// The workspace summary must count a member with several failing targets only
/// once, while still surfacing every failing target's diagnostics and labels.
#[test]
fn check_workspace_root_reports_every_failing_target_once_per_member() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-check-workspace-multi-target-diagnostics");
    let workspace_manifest = temp.path().join("workspace");
    let app_root = temp.path().join("workspace").join("packages").join("app");
    let broken_root = temp
        .path()
        .join("workspace")
        .join("packages")
        .join("broken");
    let broken_lib = broken_root.join("src").join("lib.ql");
    let broken_bin = broken_root.join("src").join("main.ql");
    let app_source = app_root.join("src").join("lib.ql");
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

[[bin]]
path = "src/main.ql"
"#,
    );
    temp.write(
        "workspace/packages/broken/src/lib.ql",
        r#"
package demo.broken

pub fn broken( -> Int {
    return 2
}
"#,
    );
    temp.write(
        "workspace/packages/broken/src/main.ql",
        r#"
fn main() -> Int {
    let bad: Bool = 1
    return 0
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.args(["check"]).arg(&workspace_manifest);
    let output = run_command_capture(
        &mut command,
        "`ql check` workspace root with multi-target diagnostics",
    );
    let (stdout, stderr) = expect_exit_code(
        "project-check-workspace-multi-target-diagnostics",
        "workspace-root ql check with multi-target diagnostics",
        &output,
        1,
    )
    .expect("workspace-root ql check with multi-target diagnostics should fail");
    let normalized_stderr = stderr.replace('\\', "/");
    let normalized_stdout = stdout.replace('\\', "/");
    expect_stdout_contains_all(
        "project-check-workspace-multi-target-diagnostics",
        &normalized_stdout,
        &[&format!(
            "ok: {}",
            app_source.display().to_string().replace('\\', "/")
        )],
    )
    .expect("workspace-root ql check should still check the healthy member");

    let broken_manifest = broken_root
        .join("qlang.toml")
        .display()
        .to_string()
        .replace('\\', "/");
    let lib_display = broken_lib.display().to_string().replace('\\', "/");
    let bin_display = broken_bin.display().to_string().replace('\\', "/");
    expect_stderr_contains(
        "project-check-workspace-multi-target-diagnostics",
        "workspace-root ql check with multi-target diagnostics",
        &normalized_stderr,
        &format!("note: failing package manifest: {broken_manifest}"),
    )
    .expect("the member manifest should be reported once");
    expect_stderr_contains(
        "project-check-workspace-multi-target-diagnostics",
        "workspace-root ql check with multi-target diagnostics",
        &normalized_stderr,
        &format!("note: failing workspace member manifest: {broken_manifest}"),
    )
    .expect("the workspace member note should still be reported");
    expect_stderr_contains(
        "project-check-workspace-multi-target-diagnostics",
        "workspace-root ql check with multi-target diagnostics",
        &normalized_stderr,
        &format!("{lib_display}:"),
    )
    .expect("the failing member library target should be reported");
    expect_stderr_contains(
        "project-check-workspace-multi-target-diagnostics",
        "workspace-root ql check with multi-target diagnostics",
        &normalized_stderr,
        &format!("{bin_display}:"),
    )
    .expect("the failing member binary target should be reported");
    expect_stderr_contains(
        "project-check-workspace-multi-target-diagnostics",
        "workspace-root ql check with multi-target diagnostics",
        &normalized_stderr,
        "error: `ql check` found 2 failing source file(s)",
    )
    .expect("the member-level summary should count both failing targets");
    expect_stderr_contains(
        "project-check-workspace-multi-target-diagnostics",
        "workspace-root ql check with multi-target diagnostics",
        &normalized_stderr,
        &format!("note: failing source files: {lib_display} (lib), {bin_display} (bin)"),
    )
    .expect("every failing target should carry a stable path and target-kind label");
    expect_stderr_contains(
        "project-check-workspace-multi-target-diagnostics",
        "workspace-root ql check with multi-target diagnostics",
        &normalized_stderr,
        "error: `ql check` found 1 failing member(s)",
    )
    .expect("a member with several failing targets must be counted only once");
    expect_stderr_not_contains(
        "project-check-workspace-multi-target-diagnostics",
        "workspace-root ql check with multi-target diagnostics",
        &normalized_stderr,
        "note: first failing member manifest:",
    )
    .expect("an aggregated source-diagnostic member should not repeat the manifest in the final summary");
}
