mod support;

use support::codegen::{PassCase, run_pass_case};
use support::workspace_root;

struct CoreIrCase {
    name: &'static str,
    source_relative: &'static str,
    expected_relative: &'static str,
    context: &'static str,
}

#[test]
fn core_ir_codegen_cases_match() {
    let workspace_root = workspace_root();
    let mut failures = Vec::new();

    for case in core_ir_cases() {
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
        "core LLVM IR codegen regressions:\n\n{}",
        failures.join("\n\n")
    );
}

fn core_ir_cases() -> &'static [CoreIrCase] {
    &[
        CoreIrCase {
            name: "minimal_build_llvm_ir",
            source_relative: "fixtures/codegen/pass/minimal_build.ql",
            expected_relative: "tests/codegen/pass/minimal_build.ll",
            context: "minimal build LLVM IR regression",
        },
        CoreIrCase {
            name: "extern_c_build_llvm_ir",
            source_relative: "fixtures/codegen/pass/extern_c_build.ql",
            expected_relative: "tests/codegen/pass/extern_c_build.ll",
            context: "extern C build LLVM IR regression",
        },
        CoreIrCase {
            name: "extern_c_export_llvm_ir",
            source_relative: "fixtures/codegen/pass/extern_c_export.ql",
            expected_relative: "tests/codegen/pass/extern_c_export.ll",
            context: "extern C export LLVM IR regression",
        },
        CoreIrCase {
            name: "projection_reads_llvm_ir",
            source_relative: "fixtures/codegen/pass/projection_reads.ql",
            expected_relative: "tests/codegen/pass/projection_reads.ll",
            context: "projection read LLVM IR regression",
        },
        CoreIrCase {
            name: "nested_projection_reads_llvm_ir",
            source_relative: "fixtures/codegen/pass/nested_projection_reads.ql",
            expected_relative: "tests/codegen/pass/nested_projection_reads.ll",
            context: "nested projection read LLVM IR regression",
        },
        CoreIrCase {
            name: "empty_array_expected_llvm_ir",
            source_relative: "fixtures/codegen/pass/empty_array_expected.ql",
            expected_relative: "tests/codegen/pass/empty_array_expected.ll",
            context: "empty array expected LLVM IR regression",
        },
        CoreIrCase {
            name: "for_array_llvm_ir",
            source_relative: "fixtures/codegen/pass/for_array.ql",
            expected_relative: "tests/codegen/pass/for_array.ll",
            context: "for-array LLVM IR regression",
        },
        CoreIrCase {
            name: "integer_literal_radix_normalization_llvm_ir",
            source_relative: "fixtures/codegen/pass/integer_literal_radix_normalization.ql",
            expected_relative: "tests/codegen/pass/integer_literal_radix_normalization.ll",
            context: "integer literal radix normalization LLVM IR regression",
        },
        CoreIrCase {
            name: "bitwise_operators_llvm_ir",
            source_relative: "fixtures/codegen/pass/bitwise_operators.ql",
            expected_relative: "tests/codegen/pass/bitwise_operators.ll",
            context: "bitwise and shift operator LLVM IR regression",
        },
        CoreIrCase {
            name: "integer_cast_operators_llvm_ir",
            source_relative: "fixtures/codegen/pass/integer_cast_operators.ql",
            expected_relative: "tests/codegen/pass/integer_cast_operators.ll",
            context: "integer cast and narrow literal LLVM IR regression",
        },
        CoreIrCase {
            name: "raw_pointers_llvm_ir",
            source_relative: "fixtures/codegen/pass/raw_pointers.ql",
            expected_relative: "tests/codegen/pass/raw_pointers.ll",
            context: "raw pointer address-of, dereference, and `none` LLVM IR regression",
        },
        CoreIrCase {
            name: "vec_grow_container_llvm_ir",
            source_relative: "fixtures/codegen/pass/vec_grow_container.ql",
            expected_relative: "tests/codegen/pass/vec_grow_container.ll",
            context: "growable vector container LLVM IR regression",
        },
        CoreIrCase {
            name: "pointer_casts_llvm_ir",
            source_relative: "fixtures/codegen/pass/pointer_casts.ql",
            expected_relative: "tests/codegen/pass/pointer_casts.ll",
            context: "raw pointer retyping, pointer to integer casts, and element offsets LLVM IR regression",
        },
        CoreIrCase {
            name: "pointer_equality_and_const_none_llvm_ir",
            source_relative: "fixtures/codegen/pass/pointer_equality_and_const_none.ql",
            expected_relative: "tests/codegen/pass/pointer_equality_and_const_none.ll",
            context: "raw pointer equality across constness and `none` const initializers LLVM IR regression",
        },
        CoreIrCase {
            name: "pointer_address_of_in_loop_llvm_ir",
            source_relative: "fixtures/codegen/pass/pointer_address_of_in_loop.ql",
            expected_relative: "tests/codegen/pass/pointer_address_of_in_loop.ll",
            context: "raw pointer address-of inside loop bodies keeps every alloca in the entry block",
        },
        CoreIrCase {
            name: "pointer_write_through_and_arithmetic_llvm_ir",
            source_relative: "fixtures/codegen/pass/pointer_write_through_and_arithmetic.ql",
            expected_relative: "tests/codegen/pass/pointer_write_through_and_arithmetic.ll",
            context: "raw pointer write through, element-scaled offsets, pointer difference, and ordered comparisons LLVM IR regression",
        },
        CoreIrCase {
            name: "raw_pointer_heap_allocation_llvm_ir",
            source_relative: "fixtures/codegen/pass/raw_pointer_heap_allocation.ql",
            expected_relative: "tests/codegen/pass/raw_pointer_heap_allocation.ll",
            context: "C-ABI `malloc`/`free` declarations with heap allocation, write through a retyped raw pointer, read back, and release LLVM IR regression",
        },
        CoreIrCase {
            name: "var_self_receiver_write_back_llvm_ir",
            source_relative: "fixtures/codegen/pass/var_self_receiver_write_back.ql",
            expected_relative: "tests/codegen/pass/var_self_receiver_write_back.ll",
            context: "`var self` receiver passed by reference with caller-visible write back through bindings, member projections, and array elements LLVM IR regression",
        },
    ]
}

#[test]
fn pointer_ir_keeps_every_alloca_in_the_entry_block() {
    let workspace_root = workspace_root();
    let mut failures = Vec::new();

    for case in core_ir_cases() {
        if !case.context.contains("alloca in the entry block") {
            continue;
        }
        let path = workspace_root.join(case.expected_relative);
        let text = support::read_normalized_file(&path, "generated artifact");
        let mut block = String::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("define ") || trimmed.starts_with("declare ") {
                block = "signature".to_owned();
                continue;
            }
            if trimmed.ends_with(':') && !trimmed.starts_with(';') {
                block = trimmed.trim_end_matches(':').to_owned();
                continue;
            }
            if trimmed.starts_with("alloca ") || trimmed.contains(" = alloca ") {
                if block != "entry" {
                    failures.push(format!(
                        "{}: `{}` lowered outside the entry block (in `{}`)",
                        case.context, trimmed, block
                    ));
                }
            }
        }
    }

    assert!(
        failures.is_empty(),
        "alloca placement regressions:\n\n{}",
        failures.join("\n\n")
    );
}
