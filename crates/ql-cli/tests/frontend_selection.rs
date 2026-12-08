//! `ql build --frontend` / `--qlf` selection and failure-mode contract tests.
//!
//! The self-hosted frontend is an external process. These tests pin the part of
//! the contract that does not need a working `qlf`: the default stays the
//! in-tree frontend, switch values are validated eagerly, and every way the
//! external frontend can fail becomes a diagnostic instead of a silent fallback
//! to the in-tree path.

mod support;

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use support::{
    TempDir, expect_empty_stdout, expect_exit_code, expect_stderr_contains, expect_success,
    ql_command, run_command_capture, workspace_root,
};

const SOURCE: &str = "\nfn main() -> Int {\n    return 0\n}\n";
const SOURCE_FILE: &str = "src/main.ql";

fn single_source(temp: &TempDir) -> PathBuf {
    temp.write(SOURCE_FILE, SOURCE)
}

fn artifact_path(temp: &TempDir) -> PathBuf {
    temp.path().join("artifacts/main.ll")
}

fn build_to_with(
    command: &mut std::process::Command,
    source: &Path,
    artifact: &Path,
    extra: &[&OsStr],
) {
    command.arg("build").arg(source);
    for argument in extra {
        command.arg(argument);
    }
    command
        .args(["--emit", "llvm-ir"])
        .arg("-o")
        .arg(artifact);
}

fn build_to(command: &mut std::process::Command, source: &Path, artifact: &Path) {
    build_to_with(command, source, artifact, &[]);
}

/// Writes a mock `qlf` executable.
///
/// `stderr_text` is printed to stderr when non-empty, `write_frame` makes the
/// mock write a deliberately invalid wire frame to the output directory, and
/// the process exits with `code`. The `--version`/`--help` probes used for the
/// process-contract check answer `0` with no output, so every test below still
/// exercises the stage invocation it is named after.
fn write_mock_qlf(
    root: &Path,
    name: &str,
    code: i32,
    stderr_text: Option<&str>,
    write_frame: bool,
) -> PathBuf {
    if cfg!(windows) {
        let mut body = String::from("@echo off\r\n");
        body.push_str("if \"%~1\"==\"--version\" exit /b 0\r\n");
        body.push_str("if \"%~1\"==\"--help\" exit /b 0\r\n");
        if let Some(text) = stderr_text {
            body.push_str(&format!("echo {text} 1>&2\r\n"));
        }
        if write_frame {
            body.push_str(">\"%8\\%9.qfw\" echo not a wire frame\r\n");
        }
        body.push_str(&format!("exit /b {code}\r\n"));
        let script = root.join(format!("{name}.cmd"));
        fs::write(&script, body).expect("write mock qlf wrapper");
        script
    } else {
        let mut body = String::from("#!/bin/sh\n");
        body.push_str("case \"$1\" in --version|--help) exit 0;; esac\n");
        if let Some(text) = stderr_text {
            body.push_str(&format!("echo \"{text}\" 1>&2\n"));
        }
        if write_frame {
            body.push_str("printf 'not a wire frame' > \"$8/$9.qfw\"\n");
        }
        body.push_str(&format!("exit {code}\n"));
        let script = root.join(format!("{name}.sh"));
        fs::write(&script, body).expect("write mock qlf script");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = fs::metadata(&script)
                .expect("read mock qlf metadata")
                .permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(&script, permissions).expect("mark mock qlf executable");
        }
        script
    }
}

/// Writes a `qlf` stand-in whose script body is supplied verbatim.
///
/// `windows_body` is batch text (the helper adds `@echo off` and CRLF line
/// endings); `unix_body` is POSIX shell text (the helper adds the shebang and
/// marks the script executable). Used for the process-contract probes.
fn write_qlf_script(root: &Path, name: &str, windows_body: &str, unix_body: &str) -> PathBuf {
    if cfg!(windows) {
        let script = root.join(format!("{name}.cmd"));
        fs::write(&script, format!("@echo off\r\n{windows_body}\r\n"))
            .expect("write qlf wrapper");
        script
    } else {
        let script = root.join(format!("{name}.sh"));
        fs::write(&script, format!("#!/bin/sh\n{unix_body}\n")).expect("write qlf script");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut permissions = fs::metadata(&script)
                .expect("read qlf script metadata")
                .permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(&script, permissions).expect("mark qlf script executable");
        }
        script
    }
}


fn selfhost_extra<'a>(qlf: &'a OsStr) -> [&'a OsStr; 3] {
    [OsStr::new("--frontend=selfhost"), OsStr::new("--qlf"), qlf]
}

#[test]
fn build_frontend_default_and_explicit_rust_produce_identical_ir() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-frontend-default-rust");
    let source = single_source(&temp);
    let artifact = artifact_path(&temp);

    let mut command = ql_command(&workspace_root);
    build_to(&mut command, &source, &artifact);
    let output =
        run_command_capture(&mut command, "`ql build --emit llvm-ir` with the default frontend");
    expect_success(
        "frontend-default-rust",
        "`ql build --emit llvm-ir` with the default frontend",
        &output,
    )
    .expect("the default frontend build should succeed");
    let default_ir = fs::read(&artifact).expect("default build should write llvm-ir");

    let mut command = ql_command(&workspace_root);
    build_to_with(
        &mut command,
        &source,
        &artifact,
        &[OsStr::new("--frontend=rust")],
    );
    let output = run_command_capture(&mut command, "`ql build --frontend=rust --emit llvm-ir`");
    expect_success(
        "frontend-explicit-rust",
        "`ql build --frontend=rust --emit llvm-ir`",
        &output,
    )
    .expect("an explicit `--frontend=rust` build should succeed");
    let explicit_ir = fs::read(&artifact).expect("explicit rust build should write llvm-ir");

    assert_eq!(
        default_ir, explicit_ir,
        "`--frontend=rust` must be byte-identical to the default frontend"
    );
}

#[test]
fn build_frontend_rejects_invalid_values() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-frontend-invalid-values");
    let source = single_source(&temp);

    let cases = [
        (
            vec!["build", source.to_str().unwrap(), "--frontend"],
            "error: `ql build --frontend` expects `rust` or `selfhost`",
        ),
        (
            vec!["build", source.to_str().unwrap(), "--frontend=clang"],
            "error: unknown `ql build` frontend `clang`; expected `rust` or `selfhost`",
        ),
        (
            vec!["build", source.to_str().unwrap(), "--qlf"],
            "error: `ql build --qlf` expects the path of the `qlf` executable",
        ),
    ];

    for (args, expected) in cases {
        let mut command = ql_command(&workspace_root);
        command.args(args);
        let output = run_command_capture(&mut command, "`ql build` with an invalid frontend switch");
        let (stdout, stderr) = expect_exit_code(
            "frontend-invalid-values",
            "`ql build` with an invalid frontend switch",
            &output,
            1,
        )
        .expect("an invalid frontend switch should fail the build");
        expect_empty_stdout(
            "frontend-invalid-values",
            "`ql build` with an invalid frontend switch",
            &stdout,
        )
        .expect("an invalid frontend switch should not print stdout");
        expect_stderr_contains(
            "frontend-invalid-values",
            "`ql build` with an invalid frontend switch",
            &stderr,
            expected,
        )
        .expect("an invalid frontend switch should identify the rejected value");
    }
}

#[test]
fn build_frontend_selfhost_requires_a_qlf_path() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-frontend-needs-qlf");
    let source = single_source(&temp);
    let artifact = artifact_path(&temp);

    let mut command = ql_command(&workspace_root);
    command.env_remove("QL_QLF");
    command.env_remove("QL_QLF_TIMEOUT_MS");
    // Run from a directory without a built frontend so the default artifact
    // lookup cannot accidentally find the tester's `selfhost/frontend` build.
    command.current_dir(temp.path());
    build_to_with(
        &mut command,
        &source,
        &artifact,
        &[OsStr::new("--frontend=selfhost")],
    );
    let output = run_command_capture(
        &mut command,
        "`ql build --frontend=selfhost` without `--qlf`",
    );
    let (_, stderr) = expect_exit_code(
        "frontend-needs-qlf",
        "`ql build --frontend=selfhost` without `--qlf`",
        &output,
        1,
    )
    .expect("a self-hosted build without `--qlf` should fail");
    expect_stderr_contains(
        "frontend-needs-qlf",
        "`ql build --frontend=selfhost` without `--qlf`",
        &stderr,
        "needs `--qlf <path>`",
    )
    .expect("a missing `qlf` path should be named in the diagnostic");
    expect_stderr_contains(
        "frontend-needs-qlf",
        "`ql build --frontend=selfhost` without `--qlf`",
        &stderr,
        "selfhost/frontend/target/ql/debug/main.exe",
    )
    .expect("the default frontend locations should be named in the diagnostic");
    assert!(
        !artifact.exists(),
        "a failed frontend selection must not write an artifact"
    );
}

#[test]
fn build_frontend_qlf_path_must_exist() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-frontend-missing-qlf");
    let source = single_source(&temp);
    let missing = temp.path().join("no-such-qlf");
    let artifact = artifact_path(&temp);

    for extra in [vec!["--frontend=selfhost", "--qlf"], vec!["--qlf"]] {
        let mut command = ql_command(&workspace_root);
        command.env_remove("QL_QLF");
        let mut arguments: Vec<&OsStr> = extra.iter().map(|value| OsStr::new(*value)).collect();
        arguments.push(missing.as_os_str());
        build_to_with(&mut command, &source, &artifact, &arguments);
        let output = run_command_capture(
            &mut command,
            "`ql build --frontend=selfhost --qlf <missing>`",
        );
        let (_, stderr) = expect_exit_code(
            "frontend-missing-qlf",
            "`ql build --frontend=selfhost --qlf <missing>`",
            &output,
            1,
        )
        .expect("a non-existent `qlf` path should fail the build");
        expect_stderr_contains(
            "frontend-missing-qlf",
            "`ql build --frontend=selfhost --qlf <missing>`",
            &stderr,
            "does not exist",
        )
        .expect("a non-existent `qlf` path should be reported");
        assert!(
            !artifact.exists(),
            "a failed frontend launch must not write an artifact"
        );
    }
}

#[test]
fn build_frontend_qlf_stderr_is_a_failure() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-frontend-qlf-stderr");
    let source = single_source(&temp);
    let qlf = write_mock_qlf(
        temp.path(),
        "noisy-qlf",
        0,
        Some("mock qlf cannot lower this file"),
        false,
    );
    let artifact = artifact_path(&temp);

    let mut command = ql_command(&workspace_root);
    build_to_with(
        &mut command,
        &source,
        &artifact,
        &selfhost_extra(qlf.as_os_str()),
    );
    let output = run_command_capture(
        &mut command,
        "`ql build --frontend=selfhost` with a noisy `qlf`",
    );
    let (_, stderr) = expect_exit_code(
        "frontend-qlf-stderr",
        "`ql build --frontend=selfhost` with a noisy `qlf`",
        &output,
        1,
    )
    .expect("stderr from `qlf` should fail the build");
    expect_stderr_contains(
        "frontend-qlf-stderr",
        "`ql build --frontend=selfhost` with a noisy `qlf`",
        &stderr,
        "wrote to stderr: mock qlf cannot lower this file",
    )
    .expect("the captured `qlf` stderr should be reported");
}

#[test]
fn build_frontend_qlf_exit_codes_map_to_frontend_diagnostics() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-frontend-qlf-exit");
    let source = single_source(&temp);

    let cases = [
        (2, "rejected the invocation (exit code 2"),
        (3, "could not read or write an input (exit code 3)"),
        (7, "failed with exit code 7"),
    ];

    for (code, expected) in cases {
        let qlf = write_mock_qlf(
            temp.path(),
            &format!("exit-{code}-qlf"),
            code,
            None,
            false,
        );
        let artifact = artifact_path(&temp);
        let mut command = ql_command(&workspace_root);
        build_to_with(
            &mut command,
            &source,
            &artifact,
            &selfhost_extra(qlf.as_os_str()),
        );
        let output = run_command_capture(
            &mut command,
            "`ql build --frontend=selfhost` with a failing `qlf`",
        );
        let (_, stderr) = expect_exit_code(
            "frontend-qlf-exit",
            "`ql build --frontend=selfhost` with a failing `qlf`",
            &output,
            1,
        )
        .expect("a failing `qlf` should fail the build");
        expect_stderr_contains(
            "frontend-qlf-exit",
            "`ql build --frontend=selfhost` with a failing `qlf`",
            &stderr,
            expected,
        )
        .expect("the `qlf` exit code should be mapped to a diagnostic");
        assert!(
            !artifact.exists(),
            "a failed self-hosted build must not write an artifact"
        );
    }
}

#[test]
fn build_frontend_qlf_missing_frame_is_a_failure() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-frontend-qlf-no-frame");
    let source = single_source(&temp);
    let qlf = write_mock_qlf(temp.path(), "silent-qlf", 0, None, false);
    let artifact = artifact_path(&temp);

    let mut command = ql_command(&workspace_root);
    build_to_with(
        &mut command,
        &source,
        &artifact,
        &selfhost_extra(qlf.as_os_str()),
    );
    let output = run_command_capture(
        &mut command,
        "`ql build --frontend=selfhost` with a silent `qlf`",
    );
    let (_, stderr) = expect_exit_code(
        "frontend-qlf-no-frame",
        "`ql build --frontend=selfhost` with a silent `qlf`",
        &output,
        1,
    )
    .expect("a `qlf` that writes no frame should fail the build");
    expect_stderr_contains(
        "frontend-qlf-no-frame",
        "`ql build --frontend=selfhost` with a silent `qlf`",
        &stderr,
        "did not produce",
    )
    .expect("a missing wire frame should be reported");
}

#[test]
fn build_frontend_qlf_invalid_frame_is_a_failure() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-frontend-qlf-bad-frame");
    let source = single_source(&temp);
    let qlf = write_mock_qlf(temp.path(), "garbage-qlf", 0, None, true);
    let artifact = artifact_path(&temp);

    let mut command = ql_command(&workspace_root);
    build_to_with(
        &mut command,
        &source,
        &artifact,
        &selfhost_extra(qlf.as_os_str()),
    );
    let output = run_command_capture(
        &mut command,
        "`ql build --frontend=selfhost` with a garbage `qlf` frame",
    );
    let (_, stderr) = expect_exit_code(
        "frontend-qlf-bad-frame",
        "`ql build --frontend=selfhost` with a garbage `qlf` frame",
        &output,
        1,
    )
    .expect("an invalid wire frame should fail the build");
    expect_stderr_contains(
        "frontend-qlf-bad-frame",
        "`ql build --frontend=selfhost` with a garbage `qlf` frame",
        &stderr,
        "invalid AST wire frame",
    )
    .expect("an invalid wire frame should be reported");
    assert!(
        !artifact.exists(),
        "a failed wire decode must not write an artifact"
    );
}

#[test]
fn build_frontend_qlf_spawn_failure_is_reported() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-frontend-qlf-spawn");
    let source = single_source(&temp);
    let not_an_executable = temp.write("not-an-executable.txt", "this is not a program");
    let artifact = artifact_path(&temp);

    let mut command = ql_command(&workspace_root);
    build_to_with(
        &mut command,
        &source,
        &artifact,
        &selfhost_extra(not_an_executable.as_os_str()),
    );
    let output = run_command_capture(
        &mut command,
        "`ql build --frontend=selfhost` with an unrunnable `qlf`",
    );
    let (_, stderr) = expect_exit_code(
        "frontend-qlf-spawn",
        "`ql build --frontend=selfhost` with an unrunnable `qlf`",
        &output,
        1,
    )
    .expect("an unrunnable `qlf` should fail the build");
    expect_stderr_contains(
        "frontend-qlf-spawn",
        "`ql build --frontend=selfhost` with an unrunnable `qlf`",
        &stderr,
        "failed to run the self-hosted frontend",
    )
    .expect("a `qlf` spawn failure should be reported");
}

#[test]
fn build_frontend_qlf_contract_version_mismatch_is_a_failure() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-frontend-qlf-version");
    let source = single_source(&temp);
    let qlf = write_qlf_script(
        temp.path(),
        "wrong-version-qlf",
        "if \"%~1\"==\"--version\" echo qlf 2\r\n\
         if \"%~1\"==\"--version\" exit /b 0\r\n\
         exit /b 7",
        "if [ \"$1\" = \"--version\" ]; then\n\
         \x20 echo \"qlf 2\"\n\
         \x20 exit 0\n\
         fi\n\
         exit 7",
    );
    let artifact = artifact_path(&temp);

    let mut command = ql_command(&workspace_root);
    build_to_with(
        &mut command,
        &source,
        &artifact,
        &selfhost_extra(qlf.as_os_str()),
    );
    let output = run_command_capture(
        &mut command,
        "`ql build --frontend=selfhost` with a version-mismatched `qlf`",
    );
    let (_, stderr) = expect_exit_code(
        "frontend-qlf-version",
        "`ql build --frontend=selfhost` with a version-mismatched `qlf`",
        &output,
        1,
    )
    .expect("a version-mismatched `qlf` should fail the build");
    expect_stderr_contains(
        "frontend-qlf-version",
        "`ql build --frontend=selfhost` with a version-mismatched `qlf`",
        &stderr,
        "reports qlf contract version 2",
    )
    .expect("the reported contract version should be named");
    expect_stderr_contains(
        "frontend-qlf-version",
        "`ql build --frontend=selfhost` with a version-mismatched `qlf`",
        &stderr,
        "requires version 1",
    )
    .expect("the required contract version should be named");
    assert!(
        !artifact.exists(),
        "a version mismatch must not write an artifact"
    );
}

#[test]
fn build_frontend_qlf_capability_mismatch_is_a_failure() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-frontend-qlf-contract");
    let source = single_source(&temp);
    let qlf = write_qlf_script(
        temp.path(),
        "old-contract-qlf",
        "if \"%~1\"==\"--version\" exit /b 2\r\n\
         if \"%~1\"==\"--help\" echo usage: qlf --stage tokens\r\n\
         if \"%~1\"==\"--help\" exit /b 0\r\n\
         exit /b 7",
        "if [ \"$1\" = \"--version\" ]; then exit 2; fi\n\
         if [ \"$1\" = \"--help\" ]; then echo \"usage: qlf [--stage tokens]\"; exit 0; fi\n\
         exit 7",
    );
    let artifact = artifact_path(&temp);

    let mut command = ql_command(&workspace_root);
    build_to_with(
        &mut command,
        &source,
        &artifact,
        &selfhost_extra(qlf.as_os_str()),
    );
    let output = run_command_capture(
        &mut command,
        "`ql build --frontend=selfhost` with an old-contract `qlf`",
    );
    let (_, stderr) = expect_exit_code(
        "frontend-qlf-contract",
        "`ql build --frontend=selfhost` with an old-contract `qlf`",
        &output,
        1,
    )
    .expect("an old-contract `qlf` should fail the build");
    expect_stderr_contains(
        "frontend-qlf-contract",
        "`ql build --frontend=selfhost` with an old-contract `qlf`",
        &stderr,
        "does not speak the wire stage contract",
    )
    .expect("a missing `--emit wire` capability should be reported");
    assert!(
        !artifact.exists(),
        "a capability mismatch must not write an artifact"
    );
}

#[test]
fn build_frontend_qlf_timeout_is_a_failure() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-frontend-qlf-timeout");
    let source = single_source(&temp);
    let qlf = write_qlf_script(
        temp.path(),
        "slow-qlf",
        "ping -n 6 127.0.0.1 >NUL\r\nexit /b 0",
        "sleep 5\nexit 0",
    );
    let artifact = artifact_path(&temp);

    let mut command = ql_command(&workspace_root);
    command.env("QL_QLF_TIMEOUT_MS", "200");
    build_to_with(
        &mut command,
        &source,
        &artifact,
        &selfhost_extra(qlf.as_os_str()),
    );
    let output = run_command_capture(
        &mut command,
        "`ql build --frontend=selfhost` with a slow `qlf`",
    );
    let (_, stderr) = expect_exit_code(
        "frontend-qlf-timeout",
        "`ql build --frontend=selfhost` with a slow `qlf`",
        &output,
        1,
    )
    .expect("a slow `qlf` should fail the build instead of hanging");
    expect_stderr_contains(
        "frontend-qlf-timeout",
        "`ql build --frontend=selfhost` with a slow `qlf`",
        &stderr,
        "timed out after 200 ms",
    )
    .expect("the timeout should be reported with its bound");
    expect_stderr_contains(
        "frontend-qlf-timeout",
        "`ql build --frontend=selfhost` with a slow `qlf`",
        &stderr,
        "QL_QLF_TIMEOUT_MS",
    )
    .expect("the timeout environment variable should be named");
    assert!(
        !artifact.exists(),
        "a timed-out frontend must not write an artifact"
    );
}

#[test]
fn build_frontend_invalid_timeout_environment_is_a_failure() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-frontend-timeout-env");
    let source = single_source(&temp);
    let qlf = write_mock_qlf(temp.path(), "silent-qlf", 0, None, false);
    let artifact = artifact_path(&temp);

    let mut command = ql_command(&workspace_root);
    command.env("QL_QLF_TIMEOUT_MS", "soon");
    build_to_with(
        &mut command,
        &source,
        &artifact,
        &selfhost_extra(qlf.as_os_str()),
    );
    let output = run_command_capture(
        &mut command,
        "`ql build --frontend=selfhost` with an invalid timeout",
    );
    let (_, stderr) = expect_exit_code(
        "frontend-timeout-env",
        "`ql build --frontend=selfhost` with an invalid timeout",
        &output,
        1,
    )
    .expect("an invalid timeout should fail the build");
    expect_stderr_contains(
        "frontend-timeout-env",
        "`ql build --frontend=selfhost` with an invalid timeout",
        &stderr,
        "QL_QLF_TIMEOUT_MS",
    )
    .expect("the invalid timeout variable should be named");
    expect_stderr_contains(
        "frontend-timeout-env",
        "`ql build --frontend=selfhost` with an invalid timeout",
        &stderr,
        "milliseconds",
    )
    .expect("the expected unit should be named");
}

#[test]
fn build_frontend_qlf_paths_with_spaces_and_unicode_work() {
    let workspace_root = workspace_root();
    let cases = [
        ("ql-frontend path with spaces", "space-path-marker"),
        ("ql-frontend 中文路径", "unicode-path-marker"),
    ];

    for (prefix, marker) in cases {
        let temp = TempDir::new(prefix);
        let source = single_source(&temp);
        let qlf = write_qlf_script(
            temp.path(),
            "marker qlf",
            &format!(
                "if \"%~1\"==\"--version\" exit /b 0\r\n\
                 if \"%~1\"==\"--help\" exit /b 0\r\n\
                 echo {marker} 1>&2\r\n\
                 exit /b 0"
            ),
            &format!(
                "case \"$1\" in --version|--help) exit 0;; esac\n\
                 echo \"{marker}\" 1>&2\n\
                 exit 0"
            ),
        );
        let artifact = artifact_path(&temp);

        let mut command = ql_command(&workspace_root);
        build_to_with(
            &mut command,
            &source,
            &artifact,
            &selfhost_extra(qlf.as_os_str()),
        );
        let output = run_command_capture(
            &mut command,
            "`ql build --frontend=selfhost` with a path containing spaces or Unicode",
        );
        let (_, stderr) = expect_exit_code(
            "frontend-qlf-path",
            "`ql build --frontend=selfhost` with a path containing spaces or Unicode",
            &output,
            1,
        )
        .expect("the marker `qlf` should run and then fail the build");
        expect_stderr_contains(
            "frontend-qlf-path",
            "`ql build --frontend=selfhost` with a path containing spaces or Unicode",
            &stderr,
            &format!("wrote to stderr: {marker}"),
        )
        .expect("a `qlf` living under a spaced/Unicode path must still be started");
    }
}

#[test]
fn build_frontend_selfhost_failure_has_no_implicit_fallback() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-frontend-no-fallback");
    let source = single_source(&temp);
    let qlf = write_mock_qlf(
        temp.path(),
        "failing-qlf",
        1,
        Some("mock qlf failure"),
        false,
    );
    let artifact = artifact_path(&temp);

    let mut command = ql_command(&workspace_root);
    build_to_with(
        &mut command,
        &source,
        &artifact,
        &selfhost_extra(qlf.as_os_str()),
    );
    let output = run_command_capture(&mut command, "`ql build --frontend=selfhost` failing run");
    let (stdout, stderr) = expect_exit_code(
        "frontend-no-fallback",
        "`ql build --frontend=selfhost` failing run",
        &output,
        1,
    )
    .expect("a self-hosted build failure should fail the build");
    assert!(
        !stdout.contains("wrote llvm-ir:") && !stderr.contains("wrote llvm-ir:"),
        "a failed self-hosted build must not fall back to the in-tree frontend"
    );
    assert!(
        !artifact.exists(),
        "a failed self-hosted build must not write an artifact"
    );
}
