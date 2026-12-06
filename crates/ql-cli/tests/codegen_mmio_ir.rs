//! S5.3-MMIO（ABI v1.5）的 LLVM IR 黄金测试。
//!
//! golden 只锁定 ABI 接线形状：6 个 `qlrt_mmio_*` 符号必须以 `declare` 出现
//! （不允许内联进程序），地址参数是 i64，值宽度是 i8/i16/i32。volatile 访问
//! 的真实行为由运行时单测与宿主 smoke 验证，不靠 IR 断言。

mod support;

use std::fs;

use support::codegen::{PassCase, run_pass_case};
use support::workspace_root;

#[test]
fn mmio_ir_codegen_matches_golden() {
    let workspace_root = workspace_root();
    let pass_case = PassCase {
        name: "mmio_abi_llvm_ir",
        source_relative: "fixtures/codegen/pass/mmio_abi.ql",
        emit: "llvm-ir",
        expected_relative: "tests/codegen/pass/mmio_abi.ll",
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };
    if let Err(message) = run_pass_case(&workspace_root, &pass_case) {
        panic!("MMIO ABI LLVM IR regression:\n\n{message}");
    }
}

#[test]
fn mmio_ir_declares_the_six_volatile_abi_symbols() {
    let relative = "tests/codegen/pass/mmio_abi.ll";
    let path = workspace_root().join(relative);
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read golden `{}`: {error}", path.display()));

    // ABI v1.5 的宽度契约：地址 i64，值 i8/i16/i32。以后若有人把地址改成 i32
    // 或把宽度写错，这条断言会在 golden 更新之前先失败。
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
            "`{relative}` must declare `{signature}`"
        );
    }
    assert!(
        !text.contains("define i8 @qlrt_mmio_") && !text.contains("define void @qlrt_mmio_"),
        "`{relative}` must not inline the MMIO runtime"
    );
}
