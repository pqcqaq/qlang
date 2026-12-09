//! End-to-end CLI tests: spawn the built binary and check `--check` semantics,
//! determinism, and exit codes.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use abi_gen::{CONTRACT_PATH, DOC_PATH, HEADER_PATH, QL_PATH};

const ALL_PATHS: [&str; 4] = [HEADER_PATH, QL_PATH, DOC_PATH, CONTRACT_PATH];

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_abi-gen")
}

fn fixture_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/minimal.abi")
}

fn temp_dir(tag: &str) -> PathBuf {
    let mut path = std::env::temp_dir();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    path.push(format!("abi-gen-cli-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn run(arguments: &[String]) -> Output {
    Command::new(binary())
        .args(arguments)
        .output()
        .unwrap_or_else(|error| panic!("cannot spawn {}: {error}", binary()))
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn abi_and_out(out_dir: &Path) -> Vec<String> {
    vec![
        fixture_path().to_string_lossy().into_owned(),
        "--out".to_string(),
        out_dir.to_string_lossy().into_owned(),
    ]
}

#[test]
fn check_detects_missing_then_fresh_then_drift() {
    let dir = temp_dir("check-flow");

    // 1. Nothing committed yet: --check fails, reports every missing file,
    //    and must not write anything.
    let mut arguments = abi_and_out(&dir);
    arguments.push("--check".to_string());
    let output = run(&arguments);
    assert_eq!(output.status.code(), Some(1), "stderr: {}", stderr(&output));
    let report = stderr(&output);
    assert!(report.contains("missing"), "{report}");
    for path in ALL_PATHS {
        assert!(report.contains(path), "{report} does not mention {path}");
    }
    assert!(
        !dir.join(HEADER_PATH).exists(),
        "--check must never write files"
    );

    // 2. Generate the committed outputs.
    let output = run(&abi_and_out(&dir));
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).contains("wrote 4 files"),
        "{}",
        stdout(&output)
    );
    for path in ALL_PATHS {
        let written = dir.join(path);
        assert!(written.is_file(), "{path} was not generated");
        let text = std::fs::read(&written).unwrap();
        assert!(
            !text.windows(2).any(|window| window == b"\r\n"),
            "{path} is not LF-only"
        );
    }

    // 3. A second --check is clean.
    let output = run(&arguments);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(
        stdout(&output).contains("up to date"),
        "{}",
        stdout(&output)
    );

    // 4. Hand-editing one committed artifact makes --check fail with a diff
    //    summary naming that file.
    let header = dir.join(HEADER_PATH);
    let mut drifted = std::fs::read_to_string(&header).unwrap();
    drifted.push_str("/* drift */\n");
    std::fs::write(&header, drifted).unwrap();
    let output = run(&arguments);
    assert_eq!(output.status.code(), Some(1), "stderr: {}", stderr(&output));
    let report = stderr(&output);
    assert!(report.contains(HEADER_PATH), "{report}");
    assert!(report.contains("first diff at line"), "{report}");
    assert!(report.contains("rerun without `--check`"), "{report}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn generation_is_deterministic_across_directories() {
    let first = temp_dir("deterministic-a");
    let second = temp_dir("deterministic-b");
    assert!(run(&abi_and_out(&first)).status.success());
    assert!(run(&abi_and_out(&second)).status.success());

    for path in ALL_PATHS {
        let a = std::fs::read(first.join(path)).unwrap();
        let b = std::fs::read(second.join(path)).unwrap();
        assert_eq!(a, b, "{path} differs between two runs");
    }

    let _ = std::fs::remove_dir_all(&first);
    let _ = std::fs::remove_dir_all(&second);
}

#[test]
fn check_accepts_a_crlf_checkout() {
    let dir = temp_dir("crlf");
    assert!(run(&abi_and_out(&dir)).status.success());

    // Simulate a CRLF checkout of every committed file.
    for path in ALL_PATHS {
        let file = dir.join(path);
        let text = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, text.replace('\n', "\r\n")).unwrap();
    }

    let mut arguments = abi_and_out(&dir);
    arguments.push("--check".to_string());
    let output = run(&arguments);
    assert!(output.status.success(), "stderr: {}", stderr(&output));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn usage_and_input_errors_exit_2() {
    let dir = temp_dir("errors");
    let out = dir.to_string_lossy().into_owned();

    // No arguments at all.
    let output = run(&[]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("missing <abi-file>"),
        "{}",
        stderr(&output)
    );

    // Unknown option.
    let output = run(&[
        "x.abi".to_string(),
        "--out".to_string(),
        out.clone(),
        "--nope".to_string(),
    ]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("unknown option"),
        "{}",
        stderr(&output)
    );

    // Unreadable ABI file.
    let output = run(&[
        "does-not-exist.abi".to_string(),
        "--out".to_string(),
        out.clone(),
    ]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("cannot read"),
        "{}",
        stderr(&output)
    );

    // Malformed ABI file: the error carries a line number.
    let broken = dir.join("broken.abi");
    std::fs::write(&broken, "[functions]\nbad row\n").unwrap();
    let output = run(&[
        broken.to_string_lossy().into_owned(),
        "--out".to_string(),
        out,
    ]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("problem(s)"),
        "{}",
        stderr(&output)
    );
    assert!(
        stderr(&output).contains("broken.abi:"),
        "{}",
        stderr(&output)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn help_exits_zero() {
    let output = run(&["--help".to_string()]);
    assert!(output.status.success());
    assert!(stdout(&output).contains("Usage:"), "{}", stdout(&output));
    assert!(stdout(&output).contains("--check"), "{}", stdout(&output));
}
