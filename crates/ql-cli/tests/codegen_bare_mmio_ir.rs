//! S5.3a-MMIO（ABI v1.5）的 thumbv7m 黄金 IR 回归。
//!
//! 32 位指针目标上，6 个 `qlrt_mmio_*` 符号必须以 `declare` 出现、地址参数仍是
//! i64（QL `Int` 宽度不随平台缩窄）、值宽度仍是 i8/i16/i32。真正的一次 volatile
//! 访问由 `crates/ql-runtime/src/mmio.rs` 的单测与宿主 smoke 验证，不靠 IR 断言。

mod support;

use std::fs;

use support::{
    TempDir, expect_snapshot_matches, expect_success, normalize_trimmed, ql_command,
    read_normalized_file, run_command_capture, workspace_root,
};

const FIXTURE: &str = "fixtures/codegen/bare/pass/thumbv7m_mmio_abi.ql";
const GOLDEN: &str = "tests/codegen/bare/pass/thumbv7m_mmio_abi.ll";

fn build_bare_ir() -> String {
    let root = workspace_root();
    let temp = TempDir::new("bare-mmio-ir");
    let output_path = temp.path().join("mmio.ll");

    let mut command = ql_command(&root);
    command.args([
        "build",
        FIXTURE,
        "--emit",
        "llvm-ir",
        "--platform",
        "thumbv7m",
        "--output",
        &output_path.to_string_lossy(),
    ]);
    let output = run_command_capture(
        &mut command,
        format!("`ql build {FIXTURE} --emit llvm-ir --platform thumbv7m`"),
    );
    expect_success("thumbv7m_mmio_ir", "successful build", &output)
        .expect("bare MMIO build should succeed");
    normalize_trimmed(&read_normalized_file(&output_path, "generated IR"))
}

#[test]
fn thumbv7m_mmio_ir_matches_golden() {
    let root = workspace_root();
    let expected = normalize_trimmed(&read_normalized_file(
        &root.join(GOLDEN),
        "expected snapshot",
    ));
    let actual = build_bare_ir();
    expect_snapshot_matches("thumbv7m_mmio_ir", "artifact snapshot", &expected, &actual)
        .expect("thumbv7m MMIO IR should match its golden snapshot");
}

#[test]
fn thumbv7m_mmio_signatures_keep_i64_addresses() {
    let path = workspace_root().join(GOLDEN);
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read golden `{}`: {error}", path.display()));

    assert!(
        text.contains("target triple = \"thumbv7m-none-unknown-eabi\""),
        "bare golden must carry the thumbv7m triple:\n{text}"
    );
    // S5.0 的 ABI 宽度规则：32 位指针目标也不缩窄 `Int`/`usize`。
    let signatures = [
        "declare i8 @qlrt_mmio_read8(i64)",
        "declare i16 @qlrt_mmio_read16(i64)",
        "declare i32 @qlrt_mmio_read32(i64)",
        "declare void @qlrt_mmio_write8(i64, i8)",
        "declare void @qlrt_mmio_write16(i64, i16)",
        "declare void @qlrt_mmio_write32(i64, i32)",
    ];
    for signature in signatures {
        assert!(
            text.contains(signature),
            "`{GOLDEN}` must declare `{signature}`"
        );
    }
    assert!(
        !text.contains("define i8 @qlrt_mmio_") && !text.contains("define void @qlrt_mmio_"),
        "`{GOLDEN}` must not inline the MMIO runtime"
    );
}
