mod support;

use support::codegen::{PassCase, run_pass_case};
use support::workspace_root;

struct AssociatedCallIrCase {
    name: &'static str,
    source_relative: &'static str,
    expected_relative: &'static str,
    context: &'static str,
}

#[test]
fn associated_call_ir_codegen_cases_match() {
    let workspace_root = workspace_root();
    let mut failures = Vec::new();

    for case in associated_call_ir_cases() {
        let pass_case = PassCase {
            name: case.name,
            source_relative: case.source_relative,
            emit: "llvm-ir",
            expected_relative: case.expected_relative,
            mock_compiler: false,
            mock_archiver: false,
            archiver_style: None,
            header_surface: None,
            expected_header_relative: None,
        };

        if let Err(message) = run_pass_case(&workspace_root, &pass_case) {
            failures.push(format!("{}:\n\n{}", case.context, message));
        }
    }

    assert!(
        failures.is_empty(),
        "associated-call LLVM IR codegen regressions:\n\n{}",
        failures.join("\n\n")
    );
}

fn associated_call_ir_cases() -> &'static [AssociatedCallIrCase] {
    &[AssociatedCallIrCase {
        name: "associated_function_calls_llvm_ir",
        source_relative: "fixtures/codegen/pass/associated_function_calls.ql",
        expected_relative: "tests/codegen/pass/associated_function_calls.ll",
        context: "associated function calls through the type name LLVM IR regression",
    }]
}
