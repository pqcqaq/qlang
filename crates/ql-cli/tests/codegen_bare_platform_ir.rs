//! S5.0 平台化 codegen 的 CLI 层回归。
//!
//! 宿主 IR 在引入 `PlatformSpec` 之后必须保持逐字节不变（有独立的全量金样比对），
//! 这里额外钉住两点：`--platform thumbv7m` 只多出 triple/datalayout 两行、ABI
//! 宽度仍是 i64；未知平台在 CLI 边界被拒绝。

mod support;

use support::{
    TempDir, expect_exit_code, expect_snapshot_matches, expect_success, normalize_trimmed,
    ql_command, read_normalized_file, run_command_capture, workspace_root,
};

const FIXTURE: &str = "fixtures/codegen/bare/pass/thumbv7m_platform.ql";
const GOLDEN: &str = "tests/codegen/bare/pass/thumbv7m_platform.ll";

fn build_ir(case_name: &str, extra_args: &[&str]) -> String {
    let root = workspace_root();
    let temp = TempDir::new("bare-platform-ir");
    let output_path = temp.path().join("platform.ll");

    let mut command = ql_command(&root);
    command.args([
        "build",
        FIXTURE,
        "--emit",
        "llvm-ir",
        "--output",
        &output_path.to_string_lossy(),
    ]);
    command.args(extra_args);
    let output = run_command_capture(
        &mut command,
        format!("`ql build {FIXTURE} --emit llvm-ir {}`", extra_args.join(" ")),
    );
    expect_success(case_name, "successful build", &output).expect("build should succeed");
    normalize_trimmed(&read_normalized_file(&output_path, "generated IR"))
}

#[test]
fn thumbv7m_ir_snapshot_matches() {
    let root = workspace_root();
    let expected = normalize_trimmed(&read_normalized_file(&root.join(GOLDEN), "expected snapshot"));
    let actual = build_ir("thumbv7m_ir_snapshot", &["--platform", "thumbv7m"]);
    expect_snapshot_matches("thumbv7m_ir_snapshot", "artifact snapshot", &expected, &actual)
        .expect("thumbv7m IR should match its golden snapshot");
}

#[test]
fn equals_form_platform_flag_matches_snapshot() {
    let root = workspace_root();
    let expected = normalize_trimmed(&read_normalized_file(&root.join(GOLDEN), "expected snapshot"));
    let actual = build_ir("equals_form_platform", &["--platform=thumbv7m"]);
    expect_snapshot_matches("equals_form_platform", "artifact snapshot", &expected, &actual)
        .expect("--platform=thumbv7m should behave like the spaced form");
}

#[test]
fn host_ir_omits_platform_header_lines() {
    let actual = build_ir("host_ir_platform_neutral", &[]);
    assert!(
        !actual.contains("target datalayout"),
        "host IR must not gain a datalayout line:\n{actual}"
    );
    assert!(
        actual.contains("target triple = \"x86_64-pc-windows-msvc\"")
            || actual.contains("target triple = \"x86_64-pc-linux-gnu\""),
        "host IR should keep the host triple:\n{actual}"
    );
    // ABI v1.3：平台化后这些宽度在宿主上必须一字不变。
    assert!(actual.contains("declare ptr @qlrt_scope_spawn(ptr, ptr, i64, i64, i64)"));
    assert!(actual.contains("declare i32 @memcmp(ptr, ptr, i64)"));
}

#[test]
fn unknown_platform_is_rejected() {
    let root = workspace_root();
    let temp = TempDir::new("bare-platform-unknown");
    let output_path = temp.path().join("platform.ll");
    let mut command = ql_command(&root);
    command.args([
        "build",
        FIXTURE,
        "--emit",
        "llvm-ir",
        "--platform",
        "not-a-platform",
        "--output",
        &output_path.to_string_lossy(),
    ]);
    let output = run_command_capture(&mut command, "`ql build --platform not-a-platform`");
    let (_, stderr) = expect_exit_code(
        "unknown_platform",
        "unknown platform rejection",
        &output,
        1,
    )
    .expect("unknown platform should exit with 1");
    assert!(
        stderr.contains("unknown platform `not-a-platform`")
            && stderr.contains("known platforms: host, thumbv7m"),
        "unexpected diagnostics:\n{stderr}"
    );
}
