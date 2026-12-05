//! 长度泛型（W2）在 LLVM IR 后端的实例化行为：长度参数折叠成运行期常量，
//! 隐式泛型 `extend` 块按具体接收者实例化。
//!
//! 这些用例都关掉 CLI 的文本特化路径（`QLANG_LEGACY_LOCAL_GENERIC_SPECIALIZATION=off`），
//! 所以金样锁定的是后端自己按长度单体化的输出：符号带 `_lenN`，数组 ABI 是
//! `[N x i64]`，方法体里的 `N`/`N - 1` 是具体数字，且不出现 `__ql_bridge_local_`。

mod support;

use support::codegen::{PassCase, run_pass_case_with_env};
use support::workspace_root;

const LEGACY_SPECIALIZATION_OFF: &[(&str, &str)] =
    &[("QLANG_LEGACY_LOCAL_GENERIC_SPECIALIZATION", "off")];

/// 长度参数作为值出现时按实例化折叠：`[value; N]` 生成 N 个 `insertvalue`，
/// `values[N - 1]` 变成 `sub i64 N, 1`，`return N` 直接返回长度常量。
#[test]
fn length_parameters_fold_to_constants_in_instantiated_bodies() {
    run_length_generics_case(
        "length_generics_values_llvm_ir",
        "fixtures/codegen/pass/length_generics_values.ql",
        "tests/codegen/pass/length_generics_values.ll",
        "length generics value folding",
    );
}

/// 隐式泛型 `extend` 块（`extend [Int; N]`、`extend [T, N] [T; N]`）在接收者
/// 敲定后按长度实例化：每个长度一个方法体，`self[N - 1]` 折叠成具体下标，
/// 返回类型 `T` 换成具体元素类型。
#[test]
fn implicit_generic_extend_blocks_instantiate_per_receiver() {
    run_length_generics_case(
        "length_generics_extend_methods_llvm_ir",
        "fixtures/codegen/pass/length_generics_extend_methods.ql",
        "tests/codegen/pass/length_generics_extend_methods.ll",
        "array length extend method instantiation",
    );
}

fn run_length_generics_case(
    name: &'static str,
    source_relative: &'static str,
    expected_relative: &'static str,
    context: &'static str,
) {
    let workspace_root = workspace_root();
    let case = PassCase {
        name,
        source_relative,
        emit: "llvm-ir",
        expected_relative,
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };
    if let Err(message) = run_pass_case_with_env(&workspace_root, &case, LEGACY_SPECIALIZATION_OFF) {
        panic!("{context} LLVM IR regression:\n\n{message}");
    }
}
