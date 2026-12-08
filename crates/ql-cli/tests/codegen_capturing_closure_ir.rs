mod support;

use support::codegen::{PassCase, run_pass_case};
use support::workspace_root;

#[test]
fn capturing_closure_ir_codegen_cases_match() {
    let workspace_root = workspace_root();
    let mut failures = Vec::new();

    for stem in capturing_closure_ir_stems() {
        let source_relative = format!("fixtures/codegen/pass/{stem}.ql");
        let expected_relative = format!("tests/codegen/pass/{stem}.ll");
        let case_name = format!("{stem}_llvm_ir");
        let pass_case = PassCase {
            name: &case_name,
            source_relative: &source_relative,
            emit: "llvm-ir",
            expected_relative: &expected_relative,
            mock_compiler: false,
            mock_archiver: false,
            archiver_style: None,
            header_surface: None,
            expected_header_relative: None,
        };

        if let Err(message) = run_pass_case(&workspace_root, &pass_case) {
            failures.push(format!("{} LLVM IR regression:\n\n{}", stem, message));
        }
    }

    assert!(
        failures.is_empty(),
        "capturing closure LLVM IR codegen regressions:\n\n{}",
        failures.join("\n\n")
    );
}

fn capturing_closure_ir_stems() -> &'static [&'static str] {
    &[
        "capturing_closure_reassigned_alias_call",
        "cleanup_reassigned_capturing_closure_value",
        // P2b2a：copy-like 捕获（无析构 struct / 定长数组 / 元组）按位复制进
        // env；这两个 golden 钉住 env 布局与跨函数边界的 callable 形状。
        "copylike_struct_capture_escape",
        "copylike_array_tuple_capture",
    ]
}

// 审计报告 §3.3 的 5 个此前零测试引用的 closure IR fixture。
//
// 它们的 `.ll` 在 P2a callable 16B 表示（`{ ptr, ptr }`，code+env）落地时没有
// 被 re-baseline：这些文件当时没有任何测试引用，重写金样的提交只覆盖了已注册
// 的 `.ll`，所以它们仍是裸函数指针（`alloca ptr` / `call %f(args)`）旧表示。
// 因此本用例在按下述命令重新 bless 之前是红的，红是预期结果（测试先落地、
// 金样随后刷新）：
//
//     target\debug\ql.exe build fixtures/codegen/pass/<stem>.ql --emit llvm-ir --output tests/codegen/pass/<stem>.ll
#[test]
fn orphan_closure_ir_codegen_cases_match() {
    let workspace_root = workspace_root();
    let mut failures = Vec::new();

    for stem in orphan_closure_ir_stems() {
        let source_relative = format!("fixtures/codegen/pass/{stem}.ql");
        let expected_relative = format!("tests/codegen/pass/{stem}.ll");
        let case_name = format!("{stem}_llvm_ir");
        let pass_case = PassCase {
            name: &case_name,
            source_relative: &source_relative,
            emit: "llvm-ir",
            expected_relative: &expected_relative,
            mock_compiler: false,
            mock_archiver: false,
            archiver_style: None,
            header_surface: None,
            expected_header_relative: None,
        };

        if let Err(message) = run_pass_case(&workspace_root, &pass_case) {
            failures.push(format!("{} LLVM IR regression:\n\n{}", stem, message));
        }
    }

    assert!(
        failures.is_empty(),
        "orphan closure LLVM IR codegen regressions (ll re-bless pending):\n\n{}",
        failures.join("\n\n")
    );
}

fn orphan_closure_ir_stems() -> &'static [&'static str] {
    &[
        "annotated_local_closure_build",
        "closure_backed_callable_const_static_build",
        "non_capturing_closure_build",
        "non_capturing_param_closure_build",
        "typed_non_capturing_param_closure_build",
    ]
}
