mod support;

use std::fs;
use std::path::{Path, PathBuf};

use support::{
    TempDir, executable_output_path, expect_empty_stderr, expect_empty_stdout, expect_exit_code,
    expect_stderr_contains, expect_stdout_contains_all, expect_success, ql_command,
    run_command_capture, workspace_root,
};

/// Writes a compiler wrapper that appends its argv to `log` and then emulates a
/// successful host compiler, so `ql test --link-arg` can be observed end to end.
fn write_recording_mock_compiler(root: &Path) -> PathBuf {
    if cfg!(windows) {
        let script = root.join("recording-clang.ps1");
        fs::write(
            &script,
            r#"
Add-Content -Path $env:QLANG_MOCK_COMPILER_LOG -Value ($args -join ' ')
$out = $null
$isCompile = $false
$isShared = $false
for ($i = 0; $i -lt $args.Count; $i++) {
    if ($args[$i] -eq '-c') { $isCompile = $true }
    if ($args[$i] -eq '-shared' -or $args[$i] -eq '-dynamiclib') { $isShared = $true }
    if ($args[$i] -eq '-o') { $out = $args[$i + 1] }
}
if ($null -eq $out) { Write-Error 'missing -o'; exit 1 }
if ($isCompile) {
    Set-Content -Path $out -NoNewline -Value 'mock-object'
} elseif ($isShared) {
    Set-Content -Path $out -NoNewline -Value 'mock-dylib'
} else {
    Set-Content -Path $out -NoNewline -Value 'mock-executable'
}
"#,
        )
        .expect("write recording mock clang powershell script");
        let wrapper = root.join("recording-clang.cmd");
        fs::write(
            &wrapper,
            format!(
                "@echo off\r\npowershell.exe -ExecutionPolicy Bypass -File \"{}\" %*\r\n",
                script.display()
            ),
        )
        .expect("write recording mock clang wrapper");
        wrapper
    } else {
        let script = root.join("recording-clang.sh");
        fs::write(
            &script,
            r#"#!/bin/sh
printf '%s\n' "$*" >> "$QLANG_MOCK_COMPILER_LOG"
out=""
is_compile=0
is_shared=0
while [ "$#" -gt 0 ]; do
  if [ "$1" = "-c" ]; then
    is_compile=1
    shift
    continue
  fi
  if [ "$1" = "-shared" ] || [ "$1" = "-dynamiclib" ]; then
    is_shared=1
    shift
    continue
  fi
  if [ "$1" = "-o" ]; then
    out="$2"
    shift 2
    continue
  fi
  shift
done
if [ "$out" = "" ]; then
  echo "missing -o" 1>&2
  exit 1
fi
if [ "$is_compile" -eq 1 ]; then
  printf 'mock-object' > "$out"
elif [ "$is_shared" -eq 1 ]; then
  printf 'mock-dylib' > "$out"
else
  printf 'mock-executable' > "$out"
fi
"#,
        )
        .expect("write recording mock clang shell script");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = fs::metadata(&script)
                .expect("read recording mock clang metadata")
                .permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(&script, permissions)
                .expect("mark recording mock clang executable");
        }
        script
    }
}

fn write_test_package(prefix: &str) -> TempDir {
    let temp = TempDir::new(prefix);
    temp.write(
        "qlang.toml",
        r#"
[package]
name = "app"
"#,
    );
    temp.write("src/lib.ql", "pub fn helper() -> Int { return 1 }\n");
    temp.write("tests/smoke.ql", "fn main() -> Int { return 0 }\n");
    temp.write("tests/api/extra.ql", "fn main() -> Int { return 0 }\n");
    temp
}

#[test]
fn test_command_lists_selected_package_tests_without_toolchain() {
    let workspace_root = workspace_root();
    let temp = write_test_package("ql-test-command-list");
    let smoke_output = executable_output_path(&temp.path().join("target/ql/debug/tests"), "smoke");

    let mut command = ql_command(&workspace_root);
    command.arg("test").arg(temp.path()).args([
        "--list",
        "--filter",
        "smoke",
        "--target",
        "tests/smoke.ql",
    ]);
    let output = run_command_capture(&mut command, "`ql test --list` selected package tests");
    let (stdout, stderr) = expect_success(
        "test-command-list-selected-package-tests",
        "`ql test --list` selected package tests",
        &output,
    )
    .expect("selected package test listing should succeed without invoking the native toolchain");
    let normalized_stdout = stdout.replace('\\', "/");
    expect_stdout_contains_all(
        "test-command-list-selected-package-tests",
        &normalized_stdout,
        &["tests/smoke.ql"],
    )
    .expect("selected package test listing should include the selected smoke test");
    expect_empty_stderr(
        "test-command-list-selected-package-tests",
        "`ql test --list` selected package tests",
        &stderr,
    )
    .expect("selected package test listing should keep stderr empty");
    assert!(
        !normalized_stdout.contains("tests/api/extra.ql"),
        "selected package test listing should exclude filtered tests: {stdout}"
    );
    assert!(
        !smoke_output.exists(),
        "test listing should not build `{}`",
        smoke_output.display()
    );
}

#[test]
fn test_command_rejects_invalid_arguments() {
    let workspace_root = workspace_root();
    let temp = write_test_package("ql-test-command-invalid-args");

    let cases = [
        (
            vec![
                "test".to_owned(),
                temp.path().display().to_string(),
                "--unknown".to_owned(),
            ],
            "error: unknown `ql test` option `--unknown`",
            None,
        ),
        (
            vec![
                "test".to_owned(),
                temp.path().display().to_string(),
                "other.ql".to_owned(),
            ],
            "error: unknown `ql test` argument `other.ql`",
            None,
        ),
        (
            vec!["test".to_owned()],
            "error: `ql test` expects a file or directory path",
            None,
        ),
        (
            vec![
                "test".to_owned(),
                temp.path().display().to_string(),
                "--profile".to_owned(),
            ],
            "error: `ql test --profile` expects `debug` or `release`",
            None,
        ),
        (
            vec![
                "test".to_owned(),
                temp.path().display().to_string(),
                "--profile".to_owned(),
                "fast".to_owned(),
            ],
            "error: `ql test` unsupported profile `fast`",
            Some("hint: supported profiles are `debug` and `release`"),
        ),
        (
            vec![
                "test".to_owned(),
                temp.path().display().to_string(),
                "--release".to_owned(),
                "--profile".to_owned(),
                "debug".to_owned(),
            ],
            "error: `ql test` received multiple profile selectors",
            None,
        ),
        (
            vec![
                "test".to_owned(),
                temp.path().display().to_string(),
                "--package".to_owned(),
            ],
            "error: `ql test --package` expects a package name",
            None,
        ),
        (
            vec![
                "test".to_owned(),
                temp.path().display().to_string(),
                "--package".to_owned(),
                "app".to_owned(),
                "--package".to_owned(),
                "tool".to_owned(),
            ],
            "error: `ql test` received multiple `--package` selectors",
            None,
        ),
        (
            vec![
                "test".to_owned(),
                temp.path().display().to_string(),
                "--filter".to_owned(),
            ],
            "error: `ql test --filter` expects a substring",
            None,
        ),
        (
            vec![
                "test".to_owned(),
                temp.path().display().to_string(),
                "--target".to_owned(),
            ],
            "error: `ql test --target` expects a test path",
            None,
        ),
        (
            vec![
                "test".to_owned(),
                temp.path().display().to_string(),
                "--target".to_owned(),
                "tests/smoke.ql".to_owned(),
                "--target".to_owned(),
                "tests/api/extra.ql".to_owned(),
            ],
            "error: `ql test` received multiple `--target` selectors",
            None,
        ),
    ];

    for (args, expected_error, expected_hint) in cases {
        let mut command = ql_command(&workspace_root);
        command.args(args);
        let output = run_command_capture(&mut command, "`ql test` with invalid arguments");
        let (stdout, stderr) = expect_exit_code(
            "test-command-argument-validation",
            "`ql test` with invalid arguments",
            &output,
            1,
        )
        .expect("invalid test arguments should fail");
        expect_empty_stdout(
            "test-command-argument-validation",
            "`ql test` with invalid arguments",
            &stdout,
        )
        .expect("invalid test arguments should not print stdout");
        expect_stderr_contains(
            "test-command-argument-validation",
            "`ql test` with invalid arguments",
            &stderr,
            expected_error,
        )
        .expect("invalid test arguments should identify the rejected input");
        if let Some(expected_hint) = expected_hint {
            expect_stderr_contains(
                "test-command-argument-validation",
                "`ql test` with invalid arguments",
                &stderr,
                expected_hint,
            )
            .expect("invalid test arguments should include the expected hint");
        }
    }
}

#[test]
fn test_command_forwards_link_args_to_the_host_linker() {
    let workspace_root = workspace_root();
    let temp = write_test_package("ql-test-link-arg");
    let log = temp.path().join("clang-args.log");
    let compiler = write_recording_mock_compiler(temp.path());

    let mut command = ql_command(&workspace_root);
    command
        .arg("test")
        .arg(temp.path())
        .arg("--link-arg=--qlang-test-link-marker")
        .env("QLANG_CLANG", &compiler)
        .env("QLANG_MOCK_COMPILER_LOG", &log);
    let output = run_command_capture(&mut command, "`ql test --link-arg` passthrough");
    // The mock executable cannot run, so the test binaries themselves fail; the
    // point of the assertion is which arguments reached the host linker.
    assert!(
        !output.status.success(),
        "a mock test executable should not report passing tests"
    );

    let recorded = fs::read_to_string(&log).expect("mock compiler should record its argv");
    assert!(
        recorded.contains("--qlang-test-link-marker"),
        "`ql test --link-arg` should forward the argument to the host linker; recorded argv: {recorded}"
    );
}
