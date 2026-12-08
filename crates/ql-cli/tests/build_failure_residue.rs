mod support;

use std::fs;
use std::path::{Path, PathBuf};

use support::{
    TempDir, expect_exit_code, expect_stderr_contains, ql_command, run_command_capture,
    workspace_root,
};

/// Writes a compiler wrapper that always fails, mimicking a broken host toolchain.
fn write_failing_mock_compiler(root: &Path) -> PathBuf {
    if cfg!(windows) {
        let script = root.join("failing-clang.ps1");
        fs::write(
            &script,
            r#"
Write-Error 'mock clang failure'
exit 1
"#,
        )
        .expect("write failing mock clang powershell script");
        let wrapper = root.join("failing-clang.cmd");
        fs::write(
            &wrapper,
            format!(
                "@echo off\r\npowershell.exe -ExecutionPolicy Bypass -File \"{}\" %*\r\n",
                script.display()
            ),
        )
        .expect("write failing mock clang wrapper");
        wrapper
    } else {
        let script = root.join("failing-clang.sh");
        fs::write(
            &script,
            r#"#!/bin/sh
echo "mock clang failure" 1>&2
exit 1
"#,
        )
        .expect("write failing mock clang shell script");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = fs::metadata(&script)
                .expect("read failing mock clang metadata")
                .permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(&script, permissions).expect("mark failing mock clang executable");
        }
        script
    }
}

fn collect_codegen_artifacts(root: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries {
        let path = entry.expect("read test directory entry").path();
        if path.is_dir() {
            collect_codegen_artifacts(&path, found);
        } else if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.contains(".codegen."))
        {
            found.push(path);
        }
    }
}

fn collect_staging_dirs(root: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries {
        let path = entry.expect("read test directory entry").path();
        if !path.is_dir() {
            continue;
        }
        if path.file_name().and_then(|name| name.to_str()) == Some(".tmp") {
            found.push(path);
            continue;
        }
        collect_staging_dirs(&path, found);
    }
}

#[test]
fn failing_build_leaves_no_codegen_residue_in_the_project_tree() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-build-failure-residue");
    let source = temp.write("src/main.ql", "fn main() -> Int { return 0 }\n");
    let output_path = temp.path().join("artifacts/main.obj");
    let compiler = write_failing_mock_compiler(temp.path());

    let mut command = ql_command(&workspace_root);
    command
        .arg("build")
        .arg(&source)
        .args(["--emit", "obj", "-o"])
        .arg(&output_path)
        .env("QLANG_CLANG", &compiler);
    let output = run_command_capture(
        &mut command,
        "`ql build --emit obj` with a failing compiler",
    );
    let (_, stderr) = expect_exit_code(
        "build-failure-residue",
        "`ql build --emit obj` with a failing compiler",
        &output,
        1,
    )
    .expect("a failing compiler should fail the build");
    expect_stderr_contains(
        "build-failure-residue",
        "`ql build --emit obj` with a failing compiler",
        &stderr,
        "note: preserved intermediate artifact at `",
    )
    .expect("a failed build should still point at its preserved intermediates");

    assert!(
        !output_path.is_file(),
        "failed build should not create `{}`",
        output_path.display()
    );

    let mut artifacts = Vec::new();
    collect_codegen_artifacts(temp.path(), &mut artifacts);
    assert!(
        artifacts.is_empty(),
        "failed build should not leave codegen intermediates in the project tree: {artifacts:?}"
    );

    let mut staging_dirs = Vec::new();
    collect_staging_dirs(temp.path(), &mut staging_dirs);
    assert!(
        staging_dirs.is_empty(),
        "failed build should not leave a `.tmp` staging directory in the project tree: {staging_dirs:?}"
    );
}

#[test]
fn failing_build_with_keep_codegen_keeps_intermediates_under_the_output_directory() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-build-failure-keep-codegen");
    let source = temp.write("src/main.ql", "fn main() -> Int { return 0 }\n");
    let output_path = temp.path().join("artifacts/main.obj");
    let compiler = write_failing_mock_compiler(temp.path());

    let mut command = ql_command(&workspace_root);
    command
        .arg("build")
        .arg(&source)
        .args(["--emit", "obj", "-o"])
        .arg(&output_path)
        .arg("--keep-codegen")
        .env("QLANG_CLANG", &compiler);
    let output = run_command_capture(
        &mut command,
        "`ql build --emit obj --keep-codegen` with a failing compiler",
    );
    let (_, stderr) = expect_exit_code(
        "build-failure-keep-codegen",
        "`ql build --emit obj --keep-codegen` with a failing compiler",
        &output,
        1,
    )
    .expect("a failing compiler should fail the build");
    expect_stderr_contains(
        "build-failure-keep-codegen",
        "`ql build --emit obj --keep-codegen` with a failing compiler",
        &stderr,
        "note: preserved intermediate artifact at `",
    )
    .expect("a failed build should still point at its preserved intermediates");

    let mut artifacts = Vec::new();
    collect_codegen_artifacts(temp.path(), &mut artifacts);
    assert!(
        !artifacts.is_empty(),
        "`--keep-codegen` should keep the failed build's intermediates in the project tree"
    );
    let mut staging_dirs = Vec::new();
    collect_staging_dirs(temp.path(), &mut staging_dirs);
    assert!(
        !staging_dirs.is_empty(),
        "`--keep-codegen` should keep the failed build's `.tmp` staging directory"
    );
}
