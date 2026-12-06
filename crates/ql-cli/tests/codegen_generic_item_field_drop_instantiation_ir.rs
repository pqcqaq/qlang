//! 泛型 item 在 LLVM IR 后端里的字段类型：在 `Pair[Leaf]` 实例下读取 `Pair` 的
//! `value: T`，必须把 `Pair` 自己的参数绑定到实例实参（`T -> Leaf`），而不是外层
//! 函数体的替换（`T -> Pair[Leaf]`）。
//!
//! 这个用例关掉了 CLI 的文本级特化路径
//! （`QLANG_LEGACY_LOCAL_GENERIC_SPECIALIZATION=off`），让金样固定后端自己的
//! 单态化结果。修复前它在收集字段析构函数时把编译器栈撑爆：字段被代换回
//! `Pair[Leaf]` 本身，遍历永远在同一个实例上递归。

mod support;

use support::codegen::{PassCase, run_pass_case_with_env};
use support::workspace_root;

const LEGACY_SPECIALIZATION_OFF: &[(&str, &str)] =
    &[("QLANG_LEGACY_LOCAL_GENERIC_SPECIALIZATION", "off")];

/// 泛型函数体的 drop glue 用 item 自己的实参遍历其字段，所以 `Pair[Leaf]` 的字段是
/// `Leaf`，`shout` 的清理路径能到达它的析构函数。
#[test]
fn generic_item_fields_use_the_item_substitution_not_the_enclosing_body() {
    let workspace_root = workspace_root();
    let case = PassCase {
        name: "generic_item_field_drop_instantiation_llvm_ir",
        source_relative: "fixtures/codegen/pass/generic_item_field_drop_instantiation.ql",
        emit: "llvm-ir",
        expected_relative: "tests/codegen/pass/generic_item_field_drop_instantiation.ll",
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };
    if let Err(message) = run_pass_case_with_env(&workspace_root, &case, LEGACY_SPECIALIZATION_OFF)
    {
        panic!("generic item field drop instantiation LLVM IR regression:\n\n{message}");
    }
}
