mod support;

use std::path::Path;
use std::process::Command;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, executable_output_path, expect_exit_code, expect_file_exists, expect_silent_output,
    expect_success, run_command_capture, run_ql_build_capture, workspace_root,
};

#[test]
fn executable_examples_build_and_run() {
    let workspace_root = workspace_root();
    let examples_root = workspace_root.join("ramdon_tests/executable_examples");
    assert!(
        examples_root.is_dir(),
        "expected sync executable examples under `{}`",
        examples_root.display()
    );

    if !toolchain_available("sync executable example test") {
        return;
    }

    let cases = [
        ExecutableExampleCase {
            name: "sync_minimal",
            source_relative: "ramdon_tests/executable_examples/01_sync_minimal.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_data_shapes",
            source_relative: "ramdon_tests/executable_examples/02_sync_data_shapes.ql",
            expected_exit: 32,
        },
        ExecutableExampleCase {
            name: "sync_extern_c_export",
            source_relative: "ramdon_tests/executable_examples/03_sync_extern_c_export.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_static_item_values",
            source_relative: "ramdon_tests/executable_examples/04_sync_static_item_values.ql",
            expected_exit: 5,
        },
        ExecutableExampleCase {
            name: "sync_named_call_arguments",
            source_relative: "ramdon_tests/executable_examples/05_sync_named_call_arguments.ql",
            expected_exit: 47,
        },
        ExecutableExampleCase {
            name: "sync_import_alias_named_call_arguments",
            source_relative: "ramdon_tests/executable_examples/06_sync_import_alias_named_call_arguments.ql",
            expected_exit: 49,
        },
        ExecutableExampleCase {
            name: "sync_for_fixed_array",
            source_relative: "ramdon_tests/executable_examples/07_sync_for_fixed_array.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_for_tuple",
            source_relative: "ramdon_tests/executable_examples/08_sync_for_tuple.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_for_projected_fixed_shape",
            source_relative: "ramdon_tests/executable_examples/09_sync_for_projected_fixed_shape.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_for_const_static_fixed_shape",
            source_relative: "ramdon_tests/executable_examples/10_sync_for_const_static_fixed_shape.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_scrutinee_self_guard",
            source_relative: "ramdon_tests/executable_examples/11_sync_match_scrutinee_self_guard.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_scrutinee_bool_comparison_guard",
            source_relative: "ramdon_tests/executable_examples/12_sync_match_scrutinee_bool_comparison_guard.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_partial_dynamic_guard",
            source_relative: "ramdon_tests/executable_examples/13_sync_match_partial_dynamic_guard.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_partial_integer_dynamic_guard",
            source_relative: "ramdon_tests/executable_examples/14_sync_match_partial_integer_dynamic_guard.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_guard_binding_projection_roots",
            source_relative: "ramdon_tests/executable_examples/15_sync_match_guard_binding_projection_roots.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_binding_catch_all_aggregate_scrutinees",
            source_relative: "ramdon_tests/executable_examples/16_sync_match_binding_catch_all_aggregate_scrutinees.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_guard_runtime_index_item_roots",
            source_relative: "ramdon_tests/executable_examples/17_sync_match_guard_runtime_index_item_roots.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_guard_direct_calls",
            source_relative: "ramdon_tests/executable_examples/18_sync_match_guard_direct_calls.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_guard_call_projection_roots",
            source_relative: "ramdon_tests/executable_examples/19_sync_match_guard_call_projection_roots.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_guard_aggregate_call_args",
            source_relative: "ramdon_tests/executable_examples/20_sync_match_guard_aggregate_call_args.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_guard_inline_aggregate_call_args",
            source_relative: "ramdon_tests/executable_examples/21_sync_match_guard_inline_aggregate_call_args.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_guard_inline_projection_roots",
            source_relative: "ramdon_tests/executable_examples/22_sync_match_guard_inline_projection_roots.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_guard_item_backed_inline_combos",
            source_relative: "ramdon_tests/executable_examples/23_sync_match_guard_item_backed_inline_combos.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_guard_call_backed_combos",
            source_relative: "ramdon_tests/executable_examples/24_sync_match_guard_call_backed_combos.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_guard_call_root_nested_runtime_projection",
            source_relative: "ramdon_tests/executable_examples/25_sync_match_guard_call_root_nested_runtime_projection.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_guard_nested_call_root_inline_combos",
            source_relative: "ramdon_tests/executable_examples/26_sync_match_guard_nested_call_root_inline_combos.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_guard_item_backed_nested_call_root_combos",
            source_relative: "ramdon_tests/executable_examples/27_sync_match_guard_item_backed_nested_call_root_combos.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_guard_call_backed_nested_call_root_combos",
            source_relative: "ramdon_tests/executable_examples/28_sync_match_guard_call_backed_nested_call_root_combos.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_guard_alias_backed_nested_call_root_combos",
            source_relative: "ramdon_tests/executable_examples/29_sync_match_guard_alias_backed_nested_call_root_combos.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_guard_binding_backed_nested_call_root_combos",
            source_relative: "ramdon_tests/executable_examples/30_sync_match_guard_binding_backed_nested_call_root_combos.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_guard_projection_backed_nested_call_root_combos",
            source_relative: "ramdon_tests/executable_examples/31_sync_match_guard_projection_backed_nested_call_root_combos.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_for_call_root_fixed_shapes",
            source_relative: "ramdon_tests/executable_examples/32_sync_for_call_root_fixed_shapes.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_import_alias_call_root_fixed_shapes",
            source_relative: "ramdon_tests/executable_examples/33_sync_import_alias_call_root_fixed_shapes.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_nested_call_root_fixed_shapes",
            source_relative: "ramdon_tests/executable_examples/34_sync_nested_call_root_fixed_shapes.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_import_alias_nested_call_root_fixed_shapes",
            source_relative: "ramdon_tests/executable_examples/35_sync_import_alias_nested_call_root_fixed_shapes.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_inline_projected_fixed_shapes",
            source_relative: "ramdon_tests/executable_examples/36_sync_inline_projected_fixed_shapes.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_import_alias_inline_projected_fixed_shapes",
            source_relative: "ramdon_tests/executable_examples/37_sync_import_alias_inline_projected_fixed_shapes.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_inline_projected_fixed_shapes_without_parens",
            source_relative: "ramdon_tests/executable_examples/38_sync_inline_projected_fixed_shapes_without_parens.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_unparenthesized_inline_projected_control_flow_heads",
            source_relative: "ramdon_tests/executable_examples/39_sync_unparenthesized_inline_projected_control_flow_heads.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_unsafe_function_bodies",
            source_relative: "ramdon_tests/executable_examples/40_sync_unsafe_function_bodies.ql",
            expected_exit: 5,
        },
        ExecutableExampleCase {
            name: "sync_assignment_expressions",
            source_relative: "ramdon_tests/executable_examples/41_sync_assignment_expressions.ql",
            expected_exit: 38,
        },
        ExecutableExampleCase {
            name: "sync_dynamic_array_assignments",
            source_relative: "ramdon_tests/executable_examples/42_sync_dynamic_array_assignments.ql",
            expected_exit: 18,
        },
        ExecutableExampleCase {
            name: "sync_tuple_assignment_expressions",
            source_relative: "ramdon_tests/executable_examples/43_sync_tuple_assignment_expressions.ql",
            expected_exit: 19,
        },
        ExecutableExampleCase {
            name: "sync_projected_root_dynamic_array_assignments",
            source_relative: "ramdon_tests/executable_examples/44_sync_projected_root_dynamic_array_assignments.ql",
            expected_exit: 8,
        },
        ExecutableExampleCase {
            name: "sync_projected_root_tuple_assignment_expressions",
            source_relative: "ramdon_tests/executable_examples/45_sync_projected_root_tuple_assignment_expressions.ql",
            expected_exit: 19,
        },
        ExecutableExampleCase {
            name: "sync_projected_root_assignment_expressions",
            source_relative: "ramdon_tests/executable_examples/46_sync_projected_root_assignment_expressions.ql",
            expected_exit: 13,
        },
        ExecutableExampleCase {
            name: "sync_dynamic_assignment_expressions",
            source_relative: "ramdon_tests/executable_examples/47_sync_dynamic_assignment_expressions.ql",
            expected_exit: 38,
        },
        ExecutableExampleCase {
            name: "sync_nested_projected_dynamic_assignment_expressions",
            source_relative: "ramdon_tests/executable_examples/48_sync_nested_projected_dynamic_assignment_expressions.ql",
            expected_exit: 16,
        },
        ExecutableExampleCase {
            name: "sync_nested_projected_tuple_assignment_expressions",
            source_relative: "ramdon_tests/executable_examples/49_sync_nested_projected_tuple_assignment_expressions.ql",
            expected_exit: 20,
        },
        ExecutableExampleCase {
            name: "sync_nested_projected_assignment_expressions",
            source_relative: "ramdon_tests/executable_examples/50_sync_nested_projected_assignment_expressions.ql",
            expected_exit: 14,
        },
        ExecutableExampleCase {
            name: "sync_call_root_nested_projected_assignment_expressions",
            source_relative: "ramdon_tests/executable_examples/51_sync_call_root_nested_projected_assignment_expressions.ql",
            expected_exit: 14,
        },
        ExecutableExampleCase {
            name: "sync_import_alias_call_root_nested_projected_assignment_expressions",
            source_relative: "ramdon_tests/executable_examples/52_sync_import_alias_call_root_nested_projected_assignment_expressions.ql",
            expected_exit: 14,
        },
        ExecutableExampleCase {
            name: "sync_inline_nested_projected_assignment_expressions",
            source_relative: "ramdon_tests/executable_examples/53_sync_inline_nested_projected_assignment_expressions.ql",
            expected_exit: 14,
        },
        ExecutableExampleCase {
            name: "sync_call_root_nested_projected_dynamic_assignment_expressions",
            source_relative: "ramdon_tests/executable_examples/54_sync_call_root_nested_projected_dynamic_assignment_expressions.ql",
            expected_exit: 12,
        },
        ExecutableExampleCase {
            name: "sync_import_alias_call_root_nested_projected_dynamic_assignment_expressions",
            source_relative: "ramdon_tests/executable_examples/55_sync_import_alias_call_root_nested_projected_dynamic_assignment_expressions.ql",
            expected_exit: 12,
        },
        ExecutableExampleCase {
            name: "sync_inline_nested_projected_dynamic_assignment_expressions",
            source_relative: "ramdon_tests/executable_examples/56_sync_inline_nested_projected_dynamic_assignment_expressions.ql",
            expected_exit: 12,
        },
        ExecutableExampleCase {
            name: "sync_call_root_nested_projected_tuple_assignment_expressions",
            source_relative: "ramdon_tests/executable_examples/57_sync_call_root_nested_projected_tuple_assignment_expressions.ql",
            expected_exit: 20,
        },
        ExecutableExampleCase {
            name: "sync_import_alias_call_root_nested_projected_tuple_assignment_expressions",
            source_relative: "ramdon_tests/executable_examples/58_sync_import_alias_call_root_nested_projected_tuple_assignment_expressions.ql",
            expected_exit: 20,
        },
        ExecutableExampleCase {
            name: "sync_inline_nested_projected_tuple_assignment_expressions",
            source_relative: "ramdon_tests/executable_examples/59_sync_inline_nested_projected_tuple_assignment_expressions.ql",
            expected_exit: 20,
        },
        ExecutableExampleCase {
            name: "sync_const_backed_tuple_assignment_expressions",
            source_relative: "ramdon_tests/executable_examples/60_sync_const_backed_tuple_assignment_expressions.ql",
            expected_exit: 20,
        },
        ExecutableExampleCase {
            name: "sync_integer_literal_radix_normalization",
            source_relative: "ramdon_tests/executable_examples/61_sync_integer_literal_radix_normalization.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_bitwise_and_shift_expressions",
            source_relative: "ramdon_tests/executable_examples/62_sync_bitwise_and_shift_expressions.ql",
            expected_exit: 24,
        },
        ExecutableExampleCase {
            name: "sync_integer_cast_and_narrow_literals",
            source_relative: "ramdon_tests/executable_examples/63_sync_integer_cast_and_narrow_literals.ql",
            expected_exit: 7,
        },
        ExecutableExampleCase {
            name: "sync_raw_pointer_address_and_deref",
            source_relative: "ramdon_tests/executable_examples/64_sync_raw_pointer_address_and_deref.ql",
            expected_exit: 66,
        },
        ExecutableExampleCase {
            name: "sync_raw_pointer_none_null_values",
            source_relative: "ramdon_tests/executable_examples/65_sync_raw_pointer_none_null_values.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_raw_pointer_write_through_and_arithmetic",
            source_relative: "ramdon_tests/executable_examples/66_sync_raw_pointer_write_through_and_arithmetic.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_raw_pointer_binding_address_identity",
            source_relative: "ramdon_tests/executable_examples/67_sync_raw_pointer_binding_address_identity.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_function_overload_dispatch",
            source_relative: "ramdon_tests/executable_examples/68_sync_function_overload_dispatch.ql",
            expected_exit: 0,
        },
        ExecutableExampleCase {
            name: "sync_growable_vec_with_heap_allocation",
            source_relative: "ramdon_tests/executable_examples/69_sync_growable_vec_with_heap_allocation.ql",
            expected_exit: 142,
        },
        ExecutableExampleCase {
            name: "sync_raw_pointer_retype_and_address_casts",
            source_relative: "ramdon_tests/executable_examples/70_sync_raw_pointer_retype_and_address_casts.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_raw_pointer_loop_address_of",
            source_relative: "ramdon_tests/executable_examples/71_sync_raw_pointer_loop_address_of.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_var_self_receiver_write_back",
            source_relative: "ramdon_tests/executable_examples/72_sync_var_self_receiver_write_back.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_stdlib_string_operations",
            source_relative: "ramdon_tests/executable_examples/73_sync_stdlib_string_operations.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_deferred_method_calls",
            source_relative: "ramdon_tests/executable_examples/74_sync_deferred_method_calls.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_associated_function_calls",
            source_relative: "ramdon_tests/executable_examples/75_sync_associated_function_calls.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_recursive_struct_via_pointer",
            source_relative: "ramdon_tests/executable_examples/76_sync_recursive_struct_via_pointer.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_generic_impl_method_instantiations",
            source_relative: "ramdon_tests/executable_examples/78_sync_generic_impl_method_instantiations.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_destructors_run_at_scope_exit",
            source_relative: "ramdon_tests/executable_examples/77_sync_destructors_run_at_scope_exit.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_struct_destructuring",
            source_relative: "ramdon_tests/executable_examples/79_sync_match_struct_destructuring.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_moves_and_field_drops_run_once",
            source_relative: "ramdon_tests/executable_examples/80_sync_moves_and_field_drops_run_once.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_array_elements_drop_in_index_order",
            source_relative: "ramdon_tests/executable_examples/81_sync_array_elements_drop_in_index_order.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_question_mark_early_return_cleanup",
            source_relative: "ramdon_tests/executable_examples/82_sync_question_mark_early_return_cleanup.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_generic_enum_question_mark_unit_error",
            source_relative: "ramdon_tests/executable_examples/84_sync_generic_enum_question_mark_unit_error.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_result_question_mark_across_packages",
            source_relative: "ramdon_tests/executable_examples/83_sync_result_question_mark_across_packages.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_never_returning_function",
            source_relative: "ramdon_tests/executable_examples/85_sync_never_returning_function.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_console_out_and_in",
            source_relative: "ramdon_tests/executable_examples/86_sync_console_out_and_in.ql",
            expected_exit: 0,
        },
        ExecutableExampleCase {
            name: "sync_static_drop_counter",
            source_relative: "ramdon_tests/executable_examples/87_sync_static_drop_counter.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_unsigned_and_narrow_bitwise",
            source_relative: "ramdon_tests/executable_examples/88_sync_unsigned_and_narrow_bitwise.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_narrow_constant_keeps_its_width",
            source_relative: "ramdon_tests/executable_examples/89_sync_narrow_constant_keeps_its_width.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_address_of_field_and_element",
            source_relative: "ramdon_tests/executable_examples/90_sync_address_of_field_and_element.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_type_alias_transparent",
            source_relative: "ramdon_tests/executable_examples/91_sync_type_alias_transparent.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_flow_diverging_arms",
            source_relative: "ramdon_tests/executable_examples/92_sync_match_flow_diverging_arms.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_semicolonless_call_statements",
            source_relative: "ramdon_tests/executable_examples/93_sync_semicolonless_call_statements.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_diverging_if_without_annotation",
            source_relative: "ramdon_tests/executable_examples/94_sync_diverging_if_without_annotation.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_sizeof_builtin",
            source_relative: "ramdon_tests/executable_examples/95_sync_sizeof_builtin.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_aggregate_equality",
            source_relative: "ramdon_tests/executable_examples/96_sync_aggregate_equality.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_nested_enum_payload",
            source_relative: "ramdon_tests/executable_examples/97_sync_match_nested_enum_payload.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_move_self_receiver_forwarding",
            source_relative: "ramdon_tests/executable_examples/98_sync_move_self_receiver_forwarding.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_result_void_payload",
            source_relative: "ramdon_tests/executable_examples/98_sync_result_void_payload.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_string_index_and_iterator",
            source_relative: "ramdon_tests/executable_examples/99_sync_string_index_and_iterator.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_string_iteration_in_main",
            source_relative: "ramdon_tests/executable_examples/100_sync_string_iteration_in_main.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_string_iteration_over_local_binding",
            source_relative: "ramdon_tests/executable_examples/101_sync_string_iteration_over_local_binding.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_ref_self_receiver",
            source_relative: "ramdon_tests/executable_examples/102_sync_ref_self_receiver.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_string_index_bounds_trap",
            source_relative: "ramdon_tests/executable_examples/103_sync_string_index_bounds_trap.ql",
            expected_exit: -1073741795,
        },
        ExecutableExampleCase {
            name: "sync_generic_array_length",
            source_relative: "ramdon_tests/executable_examples/104_sync_generic_array_length.ql",
            expected_exit: 49,
        },
        ExecutableExampleCase {
            name: "sync_free_of_non_owned_string_is_refused",
            source_relative: "ramdon_tests/executable_examples/105_sync_free_of_non_owned_string_is_refused.ql",
            expected_exit: 42,
        },
    ];

    assert_example_cases_run(
        &workspace_root,
        &cases,
        "sync executable example regressions",
    );
}

#[test]
fn fiber_concurrency_examples_build_and_run() {
    let workspace_root = workspace_root();
    let examples_root = workspace_root.join("ramdon_tests/executable_examples");
    assert!(
        examples_root.is_dir(),
        "expected sync executable examples under `{}`",
        examples_root.display()
    );

    if !toolchain_available("fiber concurrency executable example test") {
        return;
    }

    // `go`/`scope` 生成的程序需要链接 ql-runtime 的静态库（ABI v1.1 的
    // qlrt_task_* / qlrt_scope_* 符号），这里按需构建一次并作为 --link-input 传入。
    let Some(staticlib) = support::fiber_runtime_staticlib() else {
        eprintln!("skipping fiber concurrency examples: ql-runtime staticlib unavailable");
        return;
    };
    let link_inputs = vec!["--link-input".to_string(), staticlib.display().to_string()];

    let cases = [
        ExecutableExampleCase {
            name: "sync_go_handle_join",
            source_relative: "ramdon_tests/executable_examples/106_sync_go_handle_join.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_go_statement_scope",
            source_relative: "ramdon_tests/executable_examples/107_sync_go_statement_scope.ql",
            expected_exit: 7,
        },
        ExecutableExampleCase {
            name: "sync_go_cancel",
            source_relative: "ramdon_tests/executable_examples/108_sync_go_cancel.ql",
            expected_exit: 0,
        },
        ExecutableExampleCase {
            name: "sync_go_nested_scope",
            source_relative: "ramdon_tests/executable_examples/109_sync_go_nested_scope.ql",
            expected_exit: 5,
        },
    ];

    assert_fiber_example_cases_run(
        &workspace_root,
        &cases,
        &link_inputs,
        "fiber concurrency executable example regressions",
    );
}

fn toolchain_available(context: &str) -> bool {
    let Ok(_toolchain) = discover_toolchain(&ToolchainOptions::default()) else {
        eprintln!(
            "skipping {context}: no clang-style compiler found via ql-driver toolchain discovery"
        );
        return false;
    };
    true
}

fn assert_example_cases_run(
    workspace_root: &Path,
    cases: &[ExecutableExampleCase],
    failure_header: &str,
) {
    let mut failures = Vec::new();
    for case in cases {
        if let Err(message) = run_executable_example_case(workspace_root, case) {
            failures.push(message);
        }
    }

    assert!(
        failures.is_empty(),
        "{failure_header}:\n\n{}",
        failures.join("\n\n")
    );
}

/// 运行需要 `--link-input` 的并发可执行样例（ql-runtime 静态库）。
fn assert_fiber_example_cases_run(
    workspace_root: &Path,
    cases: &[ExecutableExampleCase],
    link_inputs: &[String],
    failure_header: &str,
) {
    let mut failures = Vec::new();
    for case in cases {
        if let Err(message) =
            run_executable_example_case_with_inputs(workspace_root, case, link_inputs)
        {
            failures.push(message);
        }
    }

    assert!(
        failures.is_empty(),
        "{failure_header}:\n\n{}",
        failures.join("\n\n")
    );
}

#[derive(Clone, Copy)]
struct ExecutableExampleCase {
    name: &'static str,
    source_relative: &'static str,
    expected_exit: i32,
}

fn run_executable_example_case(
    workspace_root: &Path,
    case: &ExecutableExampleCase,
) -> Result<(), String> {
    run_executable_example_case_with_inputs(workspace_root, case, &[])
}

fn run_executable_example_case_with_inputs(
    workspace_root: &Path,
    case: &ExecutableExampleCase,
    link_inputs: &[String],
) -> Result<(), String> {
    let temp = TempDir::new(&format!("ql-executable-example-{}", case.name));
    let output_path = executable_output_path(temp.path(), "artifact");
    let build_output = run_ql_build_capture(
        workspace_root,
        case.source_relative,
        "exe",
        &output_path,
        link_inputs,
    );
    let (build_stdout, build_stderr) = expect_success(case.name, "build", &build_output)?;

    let expected_build_stdout = format!("wrote executable: {}", output_path.display());
    if build_stdout.trim() != expected_build_stdout || !build_stderr.trim().is_empty() {
        return Err(format!(
            "[{}] unexpected successful build output\n--- expected stdout ---\n{}\n--- actual stdout ---\n{}\n--- stderr ---\n{}",
            case.name, expected_build_stdout, build_stdout, build_stderr
        ));
    }

    expect_file_exists(case.name, &output_path, "built executable", "build")?;

    let mut run_command = Command::new(&output_path);
    run_command.current_dir(workspace_root);
    let run_output = run_command_capture(
        &mut run_command,
        format!("built executable `{}`", output_path.display()),
    );
    let (run_stdout, run_stderr) = expect_exit_code(
        case.name,
        "runtime executable",
        &run_output,
        case.expected_exit,
    )?;
    expect_silent_output(case.name, "executable run", &run_stdout, &run_stderr)?;

    Ok(())
}
