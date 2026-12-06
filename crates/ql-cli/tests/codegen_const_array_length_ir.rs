//! 常量长度出现在数组类型与重复数组字面量里时，HIR 在 lowering 阶段把模块级
//! 整数字面量 `const` 折成具体长度：`[Int; CAP]` 的结构体字段、函数参数与返回
//! 类型在后端都变成 `[4 x i64]`，`[1; CAP]` 也展开成同样的具体长度，不再留下
//! 让校验器/ABI 层拒绝的未解析长度名。

mod support;

use support::codegen::{PassCase, run_pass_case};
use support::workspace_root;

/// `const CAP: Int = 4` 同时用在结构体字段、参数和返回类型上：IR 里字段 ABI
/// 是 `[4 x i64]`，`values[CAP - 1]` 的下标是具体常量 3。
#[test]
fn const_array_lengths_resolve_in_type_positions() {
    let workspace_root = workspace_root();
    let case = PassCase {
        name: "const_array_field_length_llvm_ir",
        source_relative: "fixtures/codegen/pass/const_array_field_length.ql",
        emit: "llvm-ir",
        expected_relative: "tests/codegen/pass/const_array_field_length.ll",
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };
    if let Err(message) = run_pass_case(&workspace_root, &case) {
        panic!("const array length type-position LLVM IR regression:\n\n{message}");
    }
}

/// `[1; CAP]` 的重复长度来自整数字面量 `const`：IR 里重复数组是 5 个
/// `insertvalue`、参数 ABI 是 `[5 x i64]`，不再停在“必须是长度泛型”的诊断。
#[test]
fn const_array_lengths_resolve_in_repeat_literals() {
    let workspace_root = workspace_root();
    let case = PassCase {
        name: "const_array_repeat_length_llvm_ir",
        source_relative: "fixtures/codegen/pass/const_array_repeat_length.ql",
        emit: "llvm-ir",
        expected_relative: "tests/codegen/pass/const_array_repeat_length.ll",
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };
    if let Err(message) = run_pass_case(&workspace_root, &case) {
        panic!("const array length repeat-literal LLVM IR regression:\n\n{message}");
    }
}
