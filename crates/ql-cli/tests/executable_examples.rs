mod support;

use std::path::Path;
use std::process::Command;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, executable_output_path, expect_exit_code, expect_file_exists, expect_silent_output,
    expect_success, ql_command, run_command_capture, run_ql_build_capture, workspace_root,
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
        // 成功路径返回 42（语义结果约定）：断言精确退出码，空操作 `return 0`
        // 不再能冒充通过。
        ExecutableExampleCase {
            name: "sync_function_overload_dispatch",
            source_relative: "ramdon_tests/executable_examples/68_sync_function_overload_dispatch.ql",
            expected_exit: 42,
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
        // 成功路径返回 42（语义结果约定）：内部 check 全过才返回 42，空操作
        // `return 0` 不再能冒充通过。
        ExecutableExampleCase {
            name: "sync_console_out_and_in",
            source_relative: "ramdon_tests/executable_examples/86_sync_console_out_and_in.ql",
            expected_exit: 42,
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
        ExecutableExampleCase {
            name: "length_generics_value_folding",
            source_relative: "ramdon_tests/executable_examples/110_length_generics_value_folding.ql",
            expected_exit: 345,
        },
        ExecutableExampleCase {
            name: "extend_array_length_methods",
            source_relative: "ramdon_tests/executable_examples/111_extend_array_length_methods.ql",
            expected_exit: 79,
        },
        ExecutableExampleCase {
            name: "sync_string_escapes",
            source_relative: "ramdon_tests/executable_examples/112_sync_string_escapes.ql",
            expected_exit: 215,
        },
        ExecutableExampleCase {
            name: "const_array_length_field",
            source_relative: "ramdon_tests/executable_examples/114_const_array_length_field.ql",
            expected_exit: 41,
        },
        ExecutableExampleCase {
            name: "const_array_repeat_length",
            source_relative: "ramdon_tests/executable_examples/115_const_array_repeat_length.ql",
            expected_exit: 41,
        },
        ExecutableExampleCase {
            name: "loop_body_tail_if_statement",
            source_relative: "ramdon_tests/executable_examples/116_loop_body_tail_if_statement.ql",
            expected_exit: 31,
        },
        // 带析构类型的整值移动链（绑定 → 绑定 → 参数 → `move self` 接收者）：
        // 析构器只跑两次，退出码 42 是唯一能同时满足 seen/closed/runs 三个断言的
        // 通道（见例内注释）。
        ExecutableExampleCase {
            name: "sync_drop_whole_value_move",
            source_relative: "ramdon_tests/executable_examples/117_sync_drop_whole_value_move.ql",
            expected_exit: 42,
        },
        // `std.string` 只读视图 `StringView`：零拷贝借字节、`*_view` 并列查询、
        // `copy()` 独立分配、视图进不了 `free` 入口（见例内注释）。
        ExecutableExampleCase {
            name: "sync_stdlib_string_view",
            source_relative: "ramdon_tests/executable_examples/118_sync_stdlib_string_view.ql",
            expected_exit: 42,
        },
        // 借用接收者（`&self` / `&mut self` / `var self`）只读、原地写、转发借用方法，
        // 以及整值移动（绑定 → 参数 → `move self`）都保持合法：析构器只跑两次，
        // 退出码 42 是唯一能同时满足 seen/via/bumped/bumped_via/absorbed/taken/runs
        // 全部断言的通道（见例内注释）。
        ExecutableExampleCase {
            name: "sync_borrow_receiver_whole_value_move",
            source_relative: "ramdon_tests/executable_examples/119_sync_borrow_receiver_whole_value_move.ql",
            expected_exit: 42,
        },
        // 重新赋值覆盖含析构的值：旧值在赋值点恰好析构一次，移走/自赋值不能
        // 多析构一次（循环体与 if 分支内的重赋值同样成立，见例内注释）。
        ExecutableExampleCase {
            name: "sync_reassign_drops_old_value",
            source_relative: "ramdon_tests/executable_examples/120_sync_reassign_drops_old_value.ql",
            expected_exit: 42,
        },
        // 参数默认值与命名参数：自由函数/方法/关联函数/字段的默认值在调用点
        // 内联，命名参数可以跳过中间的默认值形参并按名乱序传入（见例内注释）。
        ExecutableExampleCase {
            name: "sync_default_arguments",
            source_relative: "ramdon_tests/executable_examples/121_sync_default_params.ql",
            expected_exit: 121,
        },
        // 泛型 bound 方法调用的静态派发（M2-S1）：内联 bound、`where` bound、
        // 多上界和跨泛型函数转发都在 build 期落到具体类型的 impl 方法上。
        ExecutableExampleCase {
            name: "sync_trait_bound_static_dispatch",
            source_relative: "ramdon_tests/executable_examples/122_sync_trait_bound_static_dispatch.ql",
            expected_exit: 42,
        },
        // bound 调用命中 trait 默认方法时按「方法名 + 实例化接收者类型」落到
        // CLI forwarder 生成的 `extend Type` 副本（RFC §5.6）。
        ExecutableExampleCase {
            name: "sync_trait_bound_default_dispatch",
            source_relative: "ramdon_tests/executable_examples/123_sync_trait_bound_default_dispatch.ql",
            expected_exit: 42,
        },
        // 泛型 `impl` 块（`impl[T] Named for Pair[T]`）的默认方法由 forwarder
        // 复制成泛型 `extend [T] Pair[T]` 块，具体接收者直调与 bound 调用都按
        // 「方法名 + 实例化接收者类型」落到 `Pair[Int]`/`Pair[Bool]` 各自的副本，
        // 默认方法链（`twice → label → name`）逐层直调（M2-S2）。
        ExecutableExampleCase {
            name: "sync_trait_generic_impl_default_dispatch",
            source_relative: "ramdon_tests/executable_examples/124_sync_trait_generic_impl_default_dispatch.ql",
            expected_exit: 42,
        },
        // `String + String` 内建拼接（M4.1）：字面量/变量/参数/链式/空串的字节
        // 与长度、结果是独立的 `malloc` 块（与两个输入地址都不同）、可正常
        // `free`，且操作数在拼接后仍可读（见例内注释）。
        ExecutableExampleCase {
            name: "sync_string_concat",
            source_relative: "ramdon_tests/executable_examples/130_sync_string_concat.ql",
            expected_exit: 42,
        },
        // `String + String` 的 UTF-8 与空串口径（M4.1）：按字节拼接、多字节
        // 字符原样保留、空串两侧只做长度加法、双空串结果仍拥有非空堆块
        // （见例内注释）。
        ExecutableExampleCase {
            name: "sync_string_concat_unicode",
            source_relative: "ramdon_tests/executable_examples/131_sync_string_concat_unicode.ql",
            expected_exit: 42,
        },
        // M4.2a 算术操作符协议：`a + b` 等价于 `a.op_add(b)`。第一个例子覆盖
        // 同包结构体与三种接收者（`self`/`&self`/`var self`）和五个 op_* 方法；
        // 第二个例子覆盖泛型接收者 `extend [T] Pair[T]` 的多份实例化。
        ExecutableExampleCase {
            name: "sync_operators_struct",
            source_relative: "ramdon_tests/executable_examples/133_sync_operators_struct.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_operators_generic",
            source_relative: "ramdon_tests/executable_examples/134_sync_operators_generic.ql",
            expected_exit: 42,
        },
        // 被丢弃的临时值（M6b1）：表达式语句、`let _ = ...`、语句位置的 `if`
        // 与块表达式都在丢弃点析构一次；`&self` 方法交回的值不析构（可以是
        // 调用方仍持有的值的按位复制）。三个例子的退出码都是析构计数，基线
        // 全为 0（泄漏），M6b1 后分别为 10 / 11 / 7。
        ExecutableExampleCase {
            name: "sync_discarded_values_drop",
            source_relative: "ramdon_tests/executable_examples/138_sync_discarded_values_drop.ql",
            expected_exit: 10,
        },
        ExecutableExampleCase {
            name: "sync_let_underscore_move_drops_once",
            source_relative: "ramdon_tests/executable_examples/139_sync_let_underscore_move_drops_once.ql",
            expected_exit: 11,
        },
        ExecutableExampleCase {
            name: "sync_loop_body_discard_drops_each_iteration",
            source_relative: "ramdon_tests/executable_examples/140_sync_loop_body_discard_drops_each_iteration.ql",
            expected_exit: 7,
        },
        // M6c1：Vec 槽位写回/清空/释放前必须析构旧元素。三个例子各自用析构计数器
        // 断言「每个元素恰好析构一次」：`set` 旧值、`clear` 全量、`free` 全量；
        // 对照例（不析构）退出码为 3，说明差异来自手写析构而不是计数器偏差。
        ExecutableExampleCase {
            name: "sync_vec_set_drops_old",
            source_relative: "ramdon_tests/executable_examples/140_sync_vec_set_drops_old.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_vec_clear_drops_each",
            source_relative: "ramdon_tests/executable_examples/141_sync_vec_clear_drops_each.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_vec_free_drops_each",
            source_relative: "ramdon_tests/executable_examples/142_sync_vec_free_drops_each.ql",
            expected_exit: 42,
        },
        // M4.2b 比较操作符协议：`a < b` 等价于 `a.op_lt(b)`，四个比较方法必须返回
        // `Bool`。第一个例子钉同包结构体的四种比较与 `&self` 借用；第二个例子
        // 钉协议结果互相串联（`(a + b) >= c`）以及比较结果驱动 `while` 条件。
        ExecutableExampleCase {
            name: "sync_comparison_operators_struct",
            source_relative: "ramdon_tests/executable_examples/146_sync_comparison_operators_struct.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_comparison_operators_chain",
            source_relative: "ramdon_tests/executable_examples/147_sync_comparison_operators_chain.ql",
            expected_exit: 42,
        },
        // P2a：callable 16B 表示（code/env）+ env 堆分配/释放 + env-first 调用约定。
        // 148 捕获单个 Int 后经局部变量间接调用；149 两个异尺寸捕获（Int+String）
        // 拼 env 并整体 move 到别名；150 非捕获闭包作参数走 thunk/env 空指针路径。
        ExecutableExampleCase {
            name: "sync_captured_closure_env_call",
            source_relative: "ramdon_tests/executable_examples/148_sync_captured_closure_env_call.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_captured_closure_multi_capture",
            source_relative: "ramdon_tests/executable_examples/149_sync_captured_closure_multi_capture.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_noncapturing_closure_param_call",
            source_relative: "ramdon_tests/executable_examples/150_sync_noncapturing_closure_param_call.ql",
            expected_exit: 42,
        },
        // M6c2a：`for` 循环消费「元素带析构」的定长数组/元组。循环体每轮吃掉的
        // 元素随循环变量析构一次，`break` 早退时没走到的元素由循环的剩余清理
        // 按序析构一次：数组 1、2 被消费后 3 由剩余清理补上（10203），元组两个
        // 元素按序消费（102030708），退出码 42 是唯一同时满足两条日志断言的通道。
        ExecutableExampleCase {
            name: "sync_for_loop_consumes_owning_iterable",
            source_relative: "ramdon_tests/executable_examples/151_sync_for_loop_consumes_owning_iterable.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_multi_field_binding",
            source_relative: "ramdon_tests/executable_examples/158_sync_match_multi_field_binding.ql",
            expected_exit: 42,
        },
        // M6c2b：数字/补边/join 的输出逐字节钉住——十进制与十六进制覆盖 0、
        // 普通负数、i64 最小负数与 U64 最大值；补边宽度按字节、填充字节由
        // 调用者给、宽度不足时原样保留；join 的分隔符只落在相邻视角之间。
        // 唯一成功通道是退出码 42，任一拼写、宽度或归属不符都会返回独立码。
        ExecutableExampleCase {
            name: "sync_stdlib_number_pad_join",
            source_relative: "ramdon_tests/executable_examples/166_sync_stdlib_number_pad_join.ql",
            expected_exit: 42,
        },
        // 模式补全：或模式在 HIR 降级时展开成多个分支（每分支独立作用域，
        // 运行时按书写顺序短路）；区间模式降级成「绑定 + 比较守卫」，复用已有
        // 守卫代码生成；元组/结构体/嵌套模式复用已有 let 解构降级。五个用例
        // 分别锁定 or 路由、半开区间分类、元组交换、结构体解构、枚举载荷嵌套。
        ExecutableExampleCase {
            name: "sync_or_pattern_routing",
            source_relative: "ramdon_tests/executable_examples/169_sync_or_pattern_routing.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_range_pattern_classification",
            source_relative: "ramdon_tests/executable_examples/170_sync_range_pattern_classification.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_tuple_pattern_swap",
            source_relative: "ramdon_tests/executable_examples/171_sync_tuple_pattern_swap.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_struct_pattern_destructure",
            source_relative: "ramdon_tests/executable_examples/172_sync_struct_pattern_destructure.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_nested_enum_payload_destructure",
            source_relative: "ramdon_tests/executable_examples/173_sync_nested_enum_payload_destructure.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_partial_move_drop_completeness",
            source_relative: "ramdon_tests/executable_examples/161_sync_partial_move_drop_completeness.ql",
            expected_exit: 42,
        },
        // M6c2b：消费性 `for` 的 iterable 是投影（`holder.items`、深投影
        // `outer.inner.items`、元组槽 `holder.pair`、按值参数的字段）时，先把投影
        // 移进循环临时量，元素随循环变量析构一次、`break` 未走到的元素由剩余清理
        // 按序补析构一次；容器其它字段仍可用。旧实现退回 copy 路径，同一元素被
        // 析构两次。日志断言 102、102、102、102、102、304，唯一成功通道是退出码 42。
        ExecutableExampleCase {
            name: "sync_for_loop_consumes_projected_iterable",
            source_relative: "ramdon_tests/executable_examples/162_sync_for_loop_consumes_projected_iterable.ql",
            expected_exit: 42,
        },
        // P2b2a：copy-like 捕获（无析构 struct、定长数组、元组）可以进 env 并
        // 穿过函数边界；174 覆盖 struct 捕获的传参/返回/字段存储，175 覆盖
        // 数组与元组捕获（含 `move` 闭包）。任一 capture 值错位退出码都不是 42。
        ExecutableExampleCase {
            name: "sync_copylike_struct_capture_escape",
            source_relative: "ramdon_tests/executable_examples/174_sync_copylike_struct_capture_escape.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_copylike_array_tuple_capture",
            source_relative: "ramdon_tests/executable_examples/175_sync_copylike_array_tuple_capture.ql",
            expected_exit: 42,
        },
        // M6d：`Vec.push` 扩容在把元素 move 进新块之后释放旧块。1000 次 push
        // 跨 9 次扩容，每次扩容后旧块 `block_is_owned` = 0（修复前恒为 1，
        // 每次扩容泄漏一个 buffer）；len/capacity/元素逐位校验，free 后堆仍可
        // 分配。退出码 42 是唯一成功通道。
        ExecutableExampleCase {
            name: "sync_vec_grow_frees_old_buffer",
            source_relative: "ramdon_tests/executable_examples/176_sync_vec_grow_frees_old_buffer.ql",
            expected_exit: 42,
        },
        // P2a：枚举 payload 的析构验收。177 逐 variant 析构（单字段/双字段/空
        // variant），178 `?` 早退沿整条 scope 链析构已拥有的局部并搬出 error
        // payload，179 只凭 `pub extern enum` 接口声明也要生成 per-variant
        // glue（依赖包形状）。三例都用 `*mut Int` 计数器校验逐次析构顺序：
        // 泄漏或双 free 都会让退出码偏离 42。
        ExecutableExampleCase {
            name: "sync_enum_payload_drop_scope_exit",
            source_relative: "ramdon_tests/executable_examples/177_sync_enum_payload_drop_scope_exit.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_question_mark_drops_owned_locals",
            source_relative: "ramdon_tests/executable_examples/178_sync_question_mark_drops_owned_locals.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_extern_enum_payload_drop",
            source_relative: "ramdon_tests/executable_examples/179_sync_extern_enum_payload_drop.ql",
            expected_exit: 42,
        },
        // M6c：语句位置、无 else 的 `if` 的 then 分支尾临时值必须在其块
        // scope exit 析构（修复前 `if flag == 1 { make(sink) }` 的 `Leaf`
        // 完全漏析构：期望 1、实际 0）；函数体尾的隐式 Void `if` 走
        // lower_expr_into_target，同一根因、同一处修复。两种形状各断言恰好
        // 1 次析构，漏析构返回 1/2，重复析构同样非 42。
        ExecutableExampleCase {
            name: "sync_if_stmt_then_temp_drop",
            source_relative: "ramdon_tests/executable_examples/180_sync_if_stmt_then_temp_drop.ql",
            expected_exit: 42,
        },
        // P2 executable regressions for the remaining destruction points. 181
        // destroys the payload of an owning enum per active variant after the
        // value was matched by value; 182 destroys the arm-tail temporary of a
        // statement-position `match` once at the join; 183 destroys the value
        // an assignment overwrites, in order; 184 destroys the owning local a
        // `?` early return skips; 185 runs nested scopes inside out. Every case
        // records destruction order in a base-100 counter and returns 42 only
        // when every count and the order match: a leak and a double drop both
        // exit with a different code.
        ExecutableExampleCase {
            name: "sync_enum_drop_glue_match_consumes",
            source_relative: "ramdon_tests/executable_examples/181_sync_enum_drop_glue_match_consumes.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_match_arm_tail_temp_drop",
            source_relative: "ramdon_tests/executable_examples/182_sync_match_arm_tail_temp_drop.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_reassign_drops_old_value_once",
            source_relative: "ramdon_tests/executable_examples/183_sync_reassign_drops_old_value_once.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_question_mark_early_exit_guard_drop",
            source_relative: "ramdon_tests/executable_examples/184_sync_question_mark_early_exit_guard_drop.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_nested_scope_inner_first_drop",
            source_relative: "ramdon_tests/executable_examples/185_sync_nested_scope_inner_first_drop.ql",
            expected_exit: 42,
        },
        // P2 readonly borrow parameters: `&T` is the raw pointer ABI under a
        // read-only name, so `sum(&base, &base)` reads the caller's storage
        // through `*value` and `forward(&base)` forwards the borrow. A
        // regression in the pointer ABI, the deref load or the call lowering
        // changes the sum away from 63.
        ExecutableExampleCase {
            name: "sync_readonly_borrow_parameter",
            source_relative: "ramdon_tests/executable_examples/186_sync_readonly_borrow_parameter.ql",
            expected_exit: 63,
        },
        // G7b projection reassignment: overwriting a struct field, a tuple
        // element and a fixed-array element each destroys the old owning value
        // exactly once (the malloc'd drop counter reaches 3), while the stored
        // new values stay readable. A missing old-value drop leaks resources; a
        // duplicate one shows up as an over-count and exits non-42.
        ExecutableExampleCase {
            name: "sync_projection_reassign_drops_old_value",
            source_relative: "ramdon_tests/executable_examples/187_sync_projection_reassign_drops_old_value.ql",
            expected_exit: 42,
        },
        // S1 sync callback surface: closures capturing a scalar / fixed array
        // are passed as the callbacks of the inlined `std.array.any` /
        // `std.array.all` generic bodies. `any` must stop on the first hit and
        // `all` on the first miss; because HEAD closures cannot capture
        // pointers or `var` locals, the unvisited tail element is a poison that
        // `exit`s with a deterministic non-42 code if the short-circuit is
        // missed.
        ExecutableExampleCase {
            name: "sync_array_any_all_captured_callback",
            source_relative: "ramdon_tests/executable_examples/190_sync_array_any_all_captured_callback.ql",
            expected_exit: 42,
        },
        // S1: two chained `std.option.Option.map` calls whose callbacks capture
        // a scalar and a fixed array. The Some route applies them and produces
        // 42; on the None route both callbacks are replaced by guards that
        // `exit` a non-42 code, so a `map` that wrongly applies a callback to
        // `None` is caught instead of silently passing.
        ExecutableExampleCase {
            name: "sync_option_map_chained_callback",
            source_relative: "ramdon_tests/executable_examples/191_sync_option_map_chained_callback.ql",
            expected_exit: 42,
        },
        // S1: `std.result.Result.map_ok` on both routes. Ok applies a callback
        // capturing a fixed array / a scalar and yields 42; Err must invoke the
        // callback zero times and keep error value 7, so the Err callback is a
        // guard that `exit`s a non-42 code if it runs.
        ExecutableExampleCase {
            name: "sync_result_map_ok_callback",
            source_relative: "ramdon_tests/executable_examples/192_sync_result_map_ok_callback.ql",
            expected_exit: 42,
        },
        // S1 hashmap callback surface: a mirror of `HashMap.new`'s five
        // parameter shape (four callback hooks stored in function-typed struct
        // fields, floor-8 / round-up-to-power-of-two capacity) is built from
        // capturing closures and every hook is invoked through `&self`; the real
        // `HashMap[K, V]` is generic but only importable inside its package.
        ExecutableExampleCase {
            name: "sync_hashmap_new_callback_hooks",
            source_relative: "ramdon_tests/executable_examples/193_sync_hashmap_new_callback_hooks.ql",
            expected_exit: 42,
        },
        // S1 reachability control: a non-generic named function takes a
        // capturing closure whose body's only direct call is a helper nothing
        // else in the file calls. 190-193 exercise the same rule through
        // generic callbacks; this case drops the generic surface so a build
        // failure points straight at the closure-body walk in codegen.
        ExecutableExampleCase {
            name: "sync_nongeneric_closure_body_helper_call",
            source_relative: "ramdon_tests/executable_examples/194_sync_nongeneric_closure_body_helper_call.ql",
            expected_exit: 42,
        },
        // S2 `go` + callable: the callee may be a callable value instead of a
        // named function. A non-capturing `move` closure runs as a fiber task
        // whose frame stores the 16-byte callable (code pointer + null
        // environment); joining observes 42.
        ExecutableExampleCase {
            name: "go_move_closure_no_capture",
            source_relative: "ramdon_tests/executable_examples/195_go_move_closure_no_capture.ql",
            expected_exit: 42,
        },
        // S2 `go` + callable: a `move` closure over two copy-like scalars. E-04
        // copies the captured values into the task frame at the spawn point, so
        // the task never shares the caller's stack; the environment is released
        // exactly once when the task ends, and joining observes 40 + 2 = 42.
        ExecutableExampleCase {
            name: "go_move_closure_captures_scalars",
            source_relative: "ramdon_tests/executable_examples/196_go_move_closure_captures_scalars.ql",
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
        // 成功路径返回 42（语义结果约定）：走到 `go` + `cancel` 才返回 42，
        // 空操作 `return 0` 不再能冒充通过。
        ExecutableExampleCase {
            name: "sync_go_cancel",
            source_relative: "ramdon_tests/executable_examples/108_sync_go_cancel.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "sync_go_nested_scope",
            source_relative: "ramdon_tests/executable_examples/109_sync_go_nested_scope.ql",
            expected_exit: 5,
        },
        ExecutableExampleCase {
            name: "sync_go_try_join",
            source_relative: "ramdon_tests/executable_examples/112_sync_go_try_join.ql",
            expected_exit: 12,
        },
        ExecutableExampleCase {
            name: "sync_go_scope_value_early_exit",
            source_relative: "ramdon_tests/executable_examples/113_sync_go_scope_value_early_exit.ql",
            expected_exit: 11,
        },
        // S4.2：QL 函数值作为 C 函数指针派发到受控阻塞 worker（ABI v1.3
        // `qlrt_thread_spawn_blocking_borrowed`），owner 在 join 时等 OS 完成事件。
        ExecutableExampleCase {
            name: "sync_spawn_blocking",
            source_relative: "ramdon_tests/executable_examples/118_sync_spawn_blocking.ql",
            expected_exit: 42,
        },
        // S4.1：`std.sync` 的计数信号量 / WaitGroup 机制（ABI v1.3 的
        // `qlrt_atomic_*` + `qlrt_chan_*`，无新增符号）；单文件 build 不能 import
        // stdlib，所以示例内联 std.sync 的算法并直接声明这些 ABI 符号。
        ExecutableExampleCase {
            name: "sync_semaphore",
            source_relative: "ramdon_tests/executable_examples/135_sync_semaphore.ql",
            expected_exit: 42,
        },
        // S4.3 / ABI v1.6：大缓冲 `AsyncFile` 读（capacity ≥ 1 MiB 阈值）由受控
        // worker 池执行、fiber park 到完成；示例直接声明 `qlrt_io_*` 与 v1.6 新增的
        // `qlrt_io_worker_threshold` / `qlrt_io_worker_reads`，并断言 worker 计数 +1。
        ExecutableExampleCase {
            name: "sync_asyncfile_large_read_worker",
            source_relative: "ramdon_tests/executable_examples/160_sync_asyncfile_large_read_worker.ql",
            expected_exit: 42,
        },
    ];

    assert_fiber_example_cases_run(
        &workspace_root,
        &cases,
        &link_inputs,
        "fiber concurrency executable example regressions",
    );
}
#[test]
fn concurrency_program_surface_examples_build_and_run() {
    let workspace_root = workspace_root();
    let examples_root = workspace_root.join("ramdon_tests/async_program_surface_examples");
    assert!(
        examples_root.is_dir(),
        "expected concurrency program examples under `{}`",
        examples_root.display()
    );

    if !toolchain_available("concurrency executable example test") {
        return;
    }

    let cases = [
        ExecutableExampleCase {
            name: "async_main_basics",
            source_relative: "ramdon_tests/async_program_surface_examples/04_async_main_basics.ql",
            expected_exit: 28,
        },
        ExecutableExampleCase {
            name: "async_main_aggregates_and_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/05_async_main_aggregates_and_for_await.ql",
            expected_exit: 71,
        },
        ExecutableExampleCase {
            name: "async_main_task_handle_payloads",
            source_relative: "ramdon_tests/async_program_surface_examples/06_async_main_task_handle_payloads.ql",
            expected_exit: 39,
        },
        ExecutableExampleCase {
            name: "async_main_projection_reinit",
            source_relative: "ramdon_tests/async_program_surface_examples/07_async_main_projection_reinit.ql",
            expected_exit: 45,
        },
        ExecutableExampleCase {
            name: "async_main_dynamic_task_arrays",
            source_relative: "ramdon_tests/async_program_surface_examples/08_async_main_dynamic_task_arrays.ql",
            expected_exit: 70,
        },
        ExecutableExampleCase {
            name: "async_main_zero_sized",
            source_relative: "ramdon_tests/async_program_surface_examples/09_async_main_zero_sized.ql",
            expected_exit: 10,
        },
        ExecutableExampleCase {
            name: "async_main_guard_refined_projected_root",
            source_relative: "ramdon_tests/async_program_surface_examples/10_async_main_guard_refined_projected_root.ql",
            expected_exit: 49,
        },
        ExecutableExampleCase {
            name: "async_main_const_backed_projected_root",
            source_relative: "ramdon_tests/async_program_surface_examples/11_async_main_const_backed_projected_root.ql",
            expected_exit: 24,
        },
        ExecutableExampleCase {
            name: "async_main_aliased_projected_root",
            source_relative: "ramdon_tests/async_program_surface_examples/12_async_main_aliased_projected_root.ql",
            expected_exit: 17,
        },
        ExecutableExampleCase {
            name: "async_main_aliased_const_backed_projected_root",
            source_relative: "ramdon_tests/async_program_surface_examples/13_async_main_aliased_const_backed_projected_root.ql",
            expected_exit: 17,
        },
        ExecutableExampleCase {
            name: "async_main_aliased_guard_refined_projected_root",
            source_relative: "ramdon_tests/async_program_surface_examples/14_async_main_aliased_guard_refined_projected_root.ql",
            expected_exit: 21,
        },
        ExecutableExampleCase {
            name: "async_main_aliased_guard_refined_const_backed_projected_root",
            source_relative: "ramdon_tests/async_program_surface_examples/15_async_main_aliased_guard_refined_const_backed_projected_root.ql",
            expected_exit: 25,
        },
        ExecutableExampleCase {
            name: "async_main_aliased_projected_root_tuple_repackage_reinit",
            source_relative: "ramdon_tests/async_program_surface_examples/16_async_main_aliased_projected_root_tuple_repackage_reinit.ql",
            expected_exit: 31,
        },
        ExecutableExampleCase {
            name: "async_main_aliased_projected_root_struct_repackage_reinit",
            source_relative: "ramdon_tests/async_program_surface_examples/17_async_main_aliased_projected_root_struct_repackage_reinit.ql",
            expected_exit: 32,
        },
        ExecutableExampleCase {
            name: "async_main_aliased_projected_root_nested_repackage_reinit",
            source_relative: "ramdon_tests/async_program_surface_examples/18_async_main_aliased_projected_root_nested_repackage_reinit.ql",
            expected_exit: 33,
        },
        ExecutableExampleCase {
            name: "async_main_aliased_guard_refined_const_backed_nested_repackage_reinit",
            source_relative: "ramdon_tests/async_program_surface_examples/19_async_main_aliased_guard_refined_const_backed_nested_repackage_reinit.ql",
            expected_exit: 36,
        },
        ExecutableExampleCase {
            name: "async_main_aliased_projected_root_nested_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/20_async_main_aliased_projected_root_nested_repackage_spawn.ql",
            expected_exit: 34,
        },
        ExecutableExampleCase {
            name: "async_main_aliased_guard_refined_const_backed_nested_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/21_async_main_aliased_guard_refined_const_backed_nested_repackage_spawn.ql",
            expected_exit: 38,
        },
        ExecutableExampleCase {
            name: "async_main_aliased_projected_root_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/22_async_main_aliased_projected_root_array_repackage_spawn.ql",
            expected_exit: 37,
        },
        ExecutableExampleCase {
            name: "async_main_aliased_guard_refined_const_backed_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/23_async_main_aliased_guard_refined_const_backed_array_repackage_spawn.ql",
            expected_exit: 40,
        },
        ExecutableExampleCase {
            name: "async_main_aliased_projected_root_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/24_async_main_aliased_projected_root_nested_array_repackage_spawn.ql",
            expected_exit: 41,
        },
        ExecutableExampleCase {
            name: "async_main_aliased_guard_refined_const_backed_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/25_async_main_aliased_guard_refined_const_backed_nested_array_repackage_spawn.ql",
            expected_exit: 46,
        },
        ExecutableExampleCase {
            name: "async_main_composed_dynamic_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/26_async_main_composed_dynamic_nested_array_repackage_spawn.ql",
            expected_exit: 47,
        },
        ExecutableExampleCase {
            name: "async_main_alias_sourced_composed_dynamic_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/27_async_main_alias_sourced_composed_dynamic_nested_array_repackage_spawn.ql",
            expected_exit: 48,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_alias_sourced_composed_dynamic_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/28_async_main_guarded_alias_sourced_composed_dynamic_nested_array_repackage_spawn.ql",
            expected_exit: 50,
        },
        ExecutableExampleCase {
            name: "async_main_aliased_projected_root_forwarded_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/29_async_main_aliased_projected_root_forwarded_nested_array_repackage_spawn.ql",
            expected_exit: 52,
        },
        ExecutableExampleCase {
            name: "async_main_aliased_guard_refined_const_backed_forwarded_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/30_async_main_aliased_guard_refined_const_backed_forwarded_nested_array_repackage_spawn.ql",
            expected_exit: 54,
        },
        ExecutableExampleCase {
            name: "async_main_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn_with_tail_field",
            source_relative: "ramdon_tests/async_program_surface_examples/31_async_main_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn_with_tail_field.ql",
            expected_exit: 59,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn_with_tail_field",
            source_relative: "ramdon_tests/async_program_surface_examples/32_async_main_guarded_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn_with_tail_field.ql",
            expected_exit: 63,
        },
        ExecutableExampleCase {
            name: "async_main_const_backed_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/33_async_main_const_backed_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn.ql",
            expected_exit: 61,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/34_async_main_guarded_const_backed_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn.ql",
            expected_exit: 62,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_double_root_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/35_async_main_guarded_const_backed_double_root_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn.ql",
            expected_exit: 64,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_double_root_double_source_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/36_async_main_guarded_const_backed_double_root_double_source_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn.ql",
            expected_exit: 66,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_double_root_double_source_row_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/37_async_main_guarded_const_backed_double_root_double_source_row_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn.ql",
            expected_exit: 68,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_double_root_double_source_row_slot_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/38_async_main_guarded_const_backed_double_root_double_source_row_slot_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn.ql",
            expected_exit: 72,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_double_source_row_slot_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/39_async_main_guarded_const_backed_triple_root_double_source_row_slot_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn.ql",
            expected_exit: 74,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_row_slot_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/40_async_main_guarded_const_backed_triple_root_triple_source_row_slot_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn.ql",
            expected_exit: 76,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_row_slot_tail_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/41_async_main_guarded_const_backed_triple_root_triple_source_row_slot_tail_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn.ql",
            expected_exit: 78,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_row_slot_tail_alias_sourced_composed_dynamic_forwarded_alias_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/42_async_main_guarded_const_backed_triple_root_triple_source_row_slot_tail_alias_sourced_composed_dynamic_forwarded_alias_nested_array_repackage_spawn.ql",
            expected_exit: 80,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_queued_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/43_async_main_guarded_const_backed_triple_root_triple_source_tail_queued_spawn.ql",
            expected_exit: 82,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/44_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_spawn.ql",
            expected_exit: 84,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_alias_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/45_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_alias_spawn.ql",
            expected_exit: 86,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_chain_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/46_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_chain_spawn.ql",
            expected_exit: 88,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_queue_local_alias_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/47_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_local_alias_spawn.ql",
            expected_exit: 90,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_queue_local_chain_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/48_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_local_chain_spawn.ql",
            expected_exit: 92,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_queue_local_forward_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/49_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_local_forward_spawn.ql",
            expected_exit: 94,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_queue_local_inline_forward_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/50_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_local_inline_forward_spawn.ql",
            expected_exit: 96,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_inline_forward_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/51_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_inline_forward_spawn.ql",
            expected_exit: 98,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_slot_inline_forward_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/52_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_slot_inline_forward_spawn.ql",
            expected_exit: 100,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_direct_inline_forward_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/53_async_main_guarded_const_backed_triple_root_triple_source_tail_direct_inline_forward_spawn.ql",
            expected_exit: 102,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_direct_inline_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/54_async_main_guarded_const_backed_triple_root_triple_source_tail_direct_inline_forward_await.ql",
            expected_exit: 104,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_slot_inline_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/55_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_slot_inline_forward_await.ql",
            expected_exit: 106,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_inline_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/56_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_inline_forward_await.ql",
            expected_exit: 108,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_queue_local_inline_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/57_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_local_inline_forward_await.ql",
            expected_exit: 110,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_queue_local_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/58_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_local_forward_await.ql",
            expected_exit: 112,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_inline_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/59_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_inline_forward_await.ql",
            expected_exit: 114,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/60_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_forward_await.ql",
            expected_exit: 116,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_alias_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/61_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_alias_forward_await.ql",
            expected_exit: 118,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_chain_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/62_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_chain_forward_await.ql",
            expected_exit: 120,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_alias_inline_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/63_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_alias_inline_forward_await.ql",
            expected_exit: 122,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_chain_inline_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/64_async_main_guarded_const_backed_triple_root_triple_source_tail_queue_root_chain_inline_forward_await.ql",
            expected_exit: 124,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/65_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_forward_await.ql",
            expected_exit: 126,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_alias_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/66_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_alias_forward_await.ql",
            expected_exit: 128,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_chain_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/67_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_chain_forward_await.ql",
            expected_exit: 130,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_alias_inline_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/68_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_alias_inline_forward_await.ql",
            expected_exit: 132,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_chain_inline_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/69_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_chain_inline_forward_await.ql",
            expected_exit: 134,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_forward_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/70_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_forward_spawn.ql",
            expected_exit: 136,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_alias_forward_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/71_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_alias_forward_spawn.ql",
            expected_exit: 138,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_chain_forward_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/72_async_main_guarded_const_backed_triple_root_triple_source_tail_bundle_chain_forward_spawn.ql",
            expected_exit: 140,
        },
        ExecutableExampleCase {
            name: "async_main_aliased_guard_refined_static_alias_backed_projected_root",
            source_relative: "ramdon_tests/async_program_surface_examples/73_async_main_aliased_guard_refined_static_alias_backed_projected_root.ql",
            expected_exit: 35,
        },
        ExecutableExampleCase {
            name: "async_main_aliased_guard_refined_static_alias_backed_nested_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/74_async_main_aliased_guard_refined_static_alias_backed_nested_repackage_spawn.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_aliased_guard_refined_static_alias_backed_forwarded_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/75_async_main_aliased_guard_refined_static_alias_backed_forwarded_nested_array_repackage_spawn.ql",
            expected_exit: 58,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/76_async_main_guarded_static_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn.ql",
            expected_exit: 65,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_double_root_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/77_async_main_guarded_static_alias_backed_double_root_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn.ql",
            expected_exit: 69,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_double_root_double_source_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/78_async_main_guarded_static_alias_backed_double_root_double_source_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn.ql",
            expected_exit: 71,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_double_root_double_source_row_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/79_async_main_guarded_static_alias_backed_double_root_double_source_row_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn.ql",
            expected_exit: 73,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_double_root_double_source_row_slot_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/80_async_main_guarded_static_alias_backed_double_root_double_source_row_slot_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn.ql",
            expected_exit: 77,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_double_source_row_slot_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/81_async_main_guarded_static_alias_backed_triple_root_double_source_row_slot_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn.ql",
            expected_exit: 79,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_row_slot_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/82_async_main_guarded_static_alias_backed_triple_root_triple_source_row_slot_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn.ql",
            expected_exit: 81,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_row_slot_tail_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/83_async_main_guarded_static_alias_backed_triple_root_triple_source_row_slot_tail_alias_sourced_composed_dynamic_forwarded_nested_array_repackage_spawn.ql",
            expected_exit: 84,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_row_slot_tail_alias_sourced_composed_dynamic_forwarded_alias_nested_array_repackage_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/84_async_main_guarded_static_alias_backed_triple_root_triple_source_row_slot_tail_alias_sourced_composed_dynamic_forwarded_alias_nested_array_repackage_spawn.ql",
            expected_exit: 86,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queued_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/85_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queued_spawn.ql",
            expected_exit: 88,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/86_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_spawn.ql",
            expected_exit: 90,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_alias_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/87_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_alias_spawn.ql",
            expected_exit: 92,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_chain_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/88_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_chain_spawn.ql",
            expected_exit: 94,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_local_alias_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/89_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_local_alias_spawn.ql",
            expected_exit: 96,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_local_chain_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/90_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_local_chain_spawn.ql",
            expected_exit: 98,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_local_forward_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/91_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_local_forward_spawn.ql",
            expected_exit: 100,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_local_inline_forward_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/92_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_local_inline_forward_spawn.ql",
            expected_exit: 102,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_tail_bundle_inline_forward_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/93_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_bundle_inline_forward_spawn.ql",
            expected_exit: 104,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_tail_bundle_slot_inline_forward_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/94_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_bundle_slot_inline_forward_spawn.ql",
            expected_exit: 106,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_tail_direct_inline_forward_spawn",
            source_relative: "ramdon_tests/async_program_surface_examples/95_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_direct_inline_forward_spawn.ql",
            expected_exit: 108,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_tail_direct_inline_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/96_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_direct_inline_forward_await.ql",
            expected_exit: 110,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_tail_bundle_slot_inline_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/97_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_bundle_slot_inline_forward_await.ql",
            expected_exit: 112,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_tail_bundle_inline_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/98_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_bundle_inline_forward_await.ql",
            expected_exit: 114,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_local_inline_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/99_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_local_inline_forward_await.ql",
            expected_exit: 116,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_local_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/100_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_local_forward_await.ql",
            expected_exit: 118,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_inline_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/101_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_inline_forward_await.ql",
            expected_exit: 120,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/102_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_forward_await.ql",
            expected_exit: 122,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_alias_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/103_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_alias_forward_await.ql",
            expected_exit: 124,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_chain_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/104_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_chain_forward_await.ql",
            expected_exit: 126,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_alias_inline_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/105_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_alias_inline_forward_await.ql",
            expected_exit: 128,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_chain_inline_forward_await",
            source_relative: "ramdon_tests/async_program_surface_examples/106_async_main_guarded_static_alias_backed_triple_root_triple_source_tail_queue_root_chain_inline_forward_await.ql",
            expected_exit: 130,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_named_calls",
            source_relative: "ramdon_tests/async_program_surface_examples/107_async_main_import_alias_named_calls.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_direct_submit",
            source_relative: "ramdon_tests/async_program_surface_examples/108_async_main_import_alias_direct_submit.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_aggregate_submit",
            source_relative: "ramdon_tests/async_program_surface_examples/109_async_main_import_alias_aggregate_submit.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_array_submit",
            source_relative: "ramdon_tests/async_program_surface_examples/110_async_main_import_alias_array_submit.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_tuple_submit",
            source_relative: "ramdon_tests/async_program_surface_examples/111_async_main_import_alias_tuple_submit.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_forward_submit",
            source_relative: "ramdon_tests/async_program_surface_examples/112_async_main_import_alias_forward_submit.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_helper_task_submit",
            source_relative: "ramdon_tests/async_program_surface_examples/113_async_main_import_alias_helper_task_submit.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_helper_forward_submit",
            source_relative: "ramdon_tests/async_program_surface_examples/114_async_main_import_alias_helper_forward_submit.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_task_array_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/115_async_main_import_alias_task_array_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_helper_task_array_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/116_async_main_import_alias_helper_task_array_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_projected_task_array_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/117_async_main_projected_task_array_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_void_task_array_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/118_async_main_void_task_array_for_await.ql",
            expected_exit: 2,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_aggregate_task_array_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/119_async_main_awaited_aggregate_task_array_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_nested_aggregate_task_array_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/120_async_main_awaited_nested_aggregate_task_array_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_awaited_aggregate_task_array_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/121_async_main_import_alias_awaited_aggregate_task_array_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_inline_awaited_task_array_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/122_async_main_inline_awaited_task_array_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_tuple_projected_task_array_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/123_async_main_awaited_tuple_projected_task_array_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_array_projected_task_array_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/124_async_main_awaited_array_projected_task_array_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_tuple_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/125_async_main_tuple_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_task_tuple_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/126_async_main_task_tuple_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_helper_task_tuple_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/127_async_main_import_alias_helper_task_tuple_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_projected_task_tuple_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/128_async_main_projected_task_tuple_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_aggregate_task_tuple_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/129_async_main_awaited_aggregate_task_tuple_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_tuple_projected_task_tuple_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/130_async_main_awaited_tuple_projected_task_tuple_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_awaited_aggregate_task_tuple_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/131_async_main_import_alias_awaited_aggregate_task_tuple_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_inline_awaited_task_tuple_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/132_async_main_inline_awaited_task_tuple_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_nested_aggregate_task_tuple_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/133_async_main_awaited_nested_aggregate_task_tuple_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_array_projected_task_tuple_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/134_async_main_awaited_array_projected_task_tuple_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_task_tuple_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/135_async_main_import_alias_task_tuple_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_void_task_tuple_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/136_async_main_void_task_tuple_for_await.ql",
            expected_exit: 2,
        },
        ExecutableExampleCase {
            name: "async_main_const_tuple_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/137_async_main_const_tuple_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_static_array_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/138_async_main_static_array_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_projected_const_tuple_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/139_async_main_import_alias_projected_const_tuple_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_projected_static_array_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/140_async_main_import_alias_projected_static_array_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_const_tuple_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/141_async_main_import_alias_const_tuple_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_static_array_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/142_async_main_import_alias_static_array_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_call_root_projected_task_handle_consumes",
            source_relative: "ramdon_tests/async_program_surface_examples/143_async_main_call_root_projected_task_handle_consumes.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_call_root_fixed_shape_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/144_async_main_call_root_fixed_shape_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_call_root_fixed_shape_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/145_async_main_import_alias_call_root_fixed_shape_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_nested_call_root_fixed_shape_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/146_async_main_nested_call_root_fixed_shape_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_nested_call_root_fixed_shape_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/147_async_main_import_alias_nested_call_root_fixed_shape_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_call_root_projected_task_handle_consumes",
            source_relative: "ramdon_tests/async_program_surface_examples/148_async_main_import_alias_call_root_projected_task_handle_consumes.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_nested_call_root_projected_task_handle_consumes",
            source_relative: "ramdon_tests/async_program_surface_examples/149_async_main_import_alias_nested_call_root_projected_task_handle_consumes.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_awaited_aggregate_projected_task_handle_consumes",
            source_relative: "ramdon_tests/async_program_surface_examples/150_async_main_import_alias_awaited_aggregate_projected_task_handle_consumes.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_aggregate_projected_task_handle_consumes",
            source_relative: "ramdon_tests/async_program_surface_examples/151_async_main_awaited_aggregate_projected_task_handle_consumes.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_inline_projected_fixed_shape_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/152_async_main_inline_projected_fixed_shape_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_inline_projected_task_handle_consumes",
            source_relative: "ramdon_tests/async_program_surface_examples/153_async_main_inline_projected_task_handle_consumes.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_inline_projected_task_handle_consumes",
            source_relative: "ramdon_tests/async_program_surface_examples/154_async_main_import_alias_inline_projected_task_handle_consumes.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_inline_projected_fixed_shape_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/155_async_main_import_alias_inline_projected_fixed_shape_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_aggregate_projected_fixed_shape_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/156_async_main_awaited_aggregate_projected_fixed_shape_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_awaited_aggregate_projected_fixed_shape_for_await",
            source_relative: "ramdon_tests/async_program_surface_examples/157_async_main_import_alias_awaited_aggregate_projected_fixed_shape_for_await.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_nested_call_root_projected_task_handle_consumes",
            source_relative: "ramdon_tests/async_program_surface_examples/158_async_main_nested_call_root_projected_task_handle_consumes.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_inline_projected_fixed_shape_for_await_without_parens",
            source_relative: "ramdon_tests/async_program_surface_examples/159_async_main_inline_projected_fixed_shape_for_await_without_parens.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_match_guards",
            source_relative: "ramdon_tests/async_program_surface_examples/160_async_main_awaited_match_guards.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_match_aggregate_guard_calls",
            source_relative: "ramdon_tests/async_program_surface_examples/161_async_main_awaited_match_aggregate_guard_calls.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_awaited_match_guards",
            source_relative: "ramdon_tests/async_program_surface_examples/162_async_main_import_alias_awaited_match_guards.ql",
            expected_exit: 62,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_match_nested_call_root_guards",
            source_relative: "ramdon_tests/async_program_surface_examples/163_async_main_awaited_match_nested_call_root_guards.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_match_call_backed_nested_call_root_guards",
            source_relative: "ramdon_tests/async_program_surface_examples/164_async_main_awaited_match_call_backed_nested_call_root_guards.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_match_alias_backed_nested_call_root_guards",
            source_relative: "ramdon_tests/async_program_surface_examples/165_async_main_awaited_match_alias_backed_nested_call_root_guards.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_match_binding_backed_nested_call_root_guards",
            source_relative: "ramdon_tests/async_program_surface_examples/166_async_main_awaited_match_binding_backed_nested_call_root_guards.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_match_projection_backed_nested_call_root_guards",
            source_relative: "ramdon_tests/async_program_surface_examples/167_async_main_awaited_match_projection_backed_nested_call_root_guards.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_match_item_backed_nested_call_root_guards",
            source_relative: "ramdon_tests/async_program_surface_examples/168_async_main_awaited_match_item_backed_nested_call_root_guards.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_match_item_backed_inline_combos",
            source_relative: "ramdon_tests/async_program_surface_examples/169_async_main_awaited_match_item_backed_inline_combos.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_match_call_backed_combos",
            source_relative: "ramdon_tests/async_program_surface_examples/170_async_main_awaited_match_call_backed_combos.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_match_inline_aggregate_call_args",
            source_relative: "ramdon_tests/async_program_surface_examples/171_async_main_awaited_match_inline_aggregate_call_args.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_match_inline_projection_roots",
            source_relative: "ramdon_tests/async_program_surface_examples/172_async_main_awaited_match_inline_projection_roots.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_awaited_match_nested_call_root_inline_combos",
            source_relative: "ramdon_tests/async_program_surface_examples/173_async_main_awaited_match_nested_call_root_inline_combos.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_spawned_aggregate_results",
            source_relative: "ramdon_tests/async_program_surface_examples/174_async_main_spawned_aggregate_results.ql",
            expected_exit: 21,
        },
        ExecutableExampleCase {
            name: "async_main_zero_sized_and_recursive_aggregate_results",
            source_relative: "ramdon_tests/async_program_surface_examples/175_async_main_zero_sized_and_recursive_aggregate_results.ql",
            expected_exit: 22,
        },
        ExecutableExampleCase {
            name: "async_main_zero_sized_helper_task_handle_flows",
            source_relative: "ramdon_tests/async_program_surface_examples/176_async_main_zero_sized_helper_task_handle_flows.ql",
            expected_exit: 5,
        },
        ExecutableExampleCase {
            name: "async_main_zero_sized_projected_task_handle_consumes",
            source_relative: "ramdon_tests/async_program_surface_examples/177_async_main_zero_sized_projected_task_handle_consumes.ql",
            expected_exit: 6,
        },
        ExecutableExampleCase {
            name: "async_main_zero_sized_projected_task_handle_reinits",
            source_relative: "ramdon_tests/async_program_surface_examples/178_async_main_zero_sized_projected_task_handle_reinits.ql",
            expected_exit: 7,
        },
        ExecutableExampleCase {
            name: "async_main_zero_sized_conditional_task_handle_flows",
            source_relative: "ramdon_tests/async_program_surface_examples/179_async_main_zero_sized_conditional_task_handle_flows.ql",
            expected_exit: 6,
        },
        ExecutableExampleCase {
            name: "async_main_zero_sized_returned_task_handle_shapes",
            source_relative: "ramdon_tests/async_program_surface_examples/180_async_main_zero_sized_returned_task_handle_shapes.ql",
            expected_exit: 5,
        },
        ExecutableExampleCase {
            name: "async_main_zero_sized_aggregate_params",
            source_relative: "ramdon_tests/async_program_surface_examples/181_async_main_zero_sized_aggregate_params.ql",
            expected_exit: 14,
        },
        ExecutableExampleCase {
            name: "async_main_zero_sized_call_root_projected_task_handle_consumes",
            source_relative: "ramdon_tests/async_program_surface_examples/182_async_main_zero_sized_call_root_projected_task_handle_consumes.ql",
            expected_exit: 6,
        },
        ExecutableExampleCase {
            name: "async_main_import_alias_zero_sized_projected_task_handle_consumes",
            source_relative: "ramdon_tests/async_program_surface_examples/183_async_main_import_alias_zero_sized_projected_task_handle_consumes.ql",
            expected_exit: 6,
        },
        ExecutableExampleCase {
            name: "async_main_zero_sized_inline_projected_task_handle_consumes",
            source_relative: "ramdon_tests/async_program_surface_examples/184_async_main_zero_sized_inline_projected_task_handle_consumes.ql",
            expected_exit: 4,
        },
        ExecutableExampleCase {
            name: "async_main_zero_sized_nested_call_root_projected_task_handle_consumes",
            source_relative: "ramdon_tests/async_program_surface_examples/185_async_main_zero_sized_nested_call_root_projected_task_handle_consumes.ql",
            expected_exit: 4,
        },
        ExecutableExampleCase {
            name: "async_main_recursive_aggregate_params",
            source_relative: "ramdon_tests/async_program_surface_examples/186_async_main_recursive_aggregate_params.ql",
            expected_exit: 6,
        },
        ExecutableExampleCase {
            name: "async_main_spawned_recursive_aggregate_params",
            source_relative: "ramdon_tests/async_program_surface_examples/187_async_main_spawned_recursive_aggregate_params.ql",
            expected_exit: 6,
        },
        ExecutableExampleCase {
            name: "async_main_conditional_task_handle_flows",
            source_relative: "ramdon_tests/async_program_surface_examples/188_async_main_conditional_task_handle_flows.ql",
            expected_exit: 6,
        },
        ExecutableExampleCase {
            name: "async_main_spawn_bound_task_handles",
            source_relative: "ramdon_tests/async_program_surface_examples/189_async_main_spawn_bound_task_handles.ql",
            expected_exit: 3,
        },
        ExecutableExampleCase {
            name: "async_main_returned_task_handle_shapes",
            source_relative: "ramdon_tests/async_program_surface_examples/190_async_main_returned_task_handle_shapes.ql",
            expected_exit: 21,
        },
        ExecutableExampleCase {
            name: "async_main_projected_task_handle_reinit_families",
            source_relative: "ramdon_tests/async_program_surface_examples/191_async_main_projected_task_handle_reinit_families.ql",
            expected_exit: 50,
        },
        ExecutableExampleCase {
            name: "async_main_guard_refined_dynamic_path_families",
            source_relative: "ramdon_tests/async_program_surface_examples/192_async_main_guard_refined_dynamic_path_families.ql",
            expected_exit: 144,
        },
        ExecutableExampleCase {
            name: "async_main_static_alias_projected_root_dynamic_reinit_families",
            source_relative: "ramdon_tests/async_program_surface_examples/193_async_main_static_alias_projected_root_dynamic_reinit_families.ql",
            expected_exit: 42,
        },
        ExecutableExampleCase {
            name: "async_main_helper_task_handle_flows",
            source_relative: "ramdon_tests/async_program_surface_examples/194_async_main_helper_task_handle_flows.ql",
            expected_exit: 28,
        },
        ExecutableExampleCase {
            name: "async_main_task_handle_payload_families",
            source_relative: "ramdon_tests/async_program_surface_examples/195_async_main_task_handle_payload_families.ql",
            expected_exit: 61,
        },
        ExecutableExampleCase {
            name: "async_main_aggregate_param_families",
            source_relative: "ramdon_tests/async_program_surface_examples/196_async_main_aggregate_param_families.ql",
            expected_exit: 136,
        },
        ExecutableExampleCase {
            name: "async_main_aggregate_result_families",
            source_relative: "ramdon_tests/async_program_surface_examples/197_async_main_aggregate_result_families.ql",
            expected_exit: 62,
        },
        ExecutableExampleCase {
            name: "async_main_dynamic_task_handle_path_families",
            source_relative: "ramdon_tests/async_program_surface_examples/198_async_main_dynamic_task_handle_path_families.ql",
            expected_exit: 207,
        },
        ExecutableExampleCase {
            name: "async_main_aliased_projected_root_repackage_families",
            source_relative: "ramdon_tests/async_program_surface_examples/199_async_main_aliased_projected_root_repackage_families.ql",
            expected_exit: 690,
        },
        ExecutableExampleCase {
            name: "async_main_aliased_projected_root_spawn_families",
            source_relative: "ramdon_tests/async_program_surface_examples/200_async_main_aliased_projected_root_spawn_families.ql",
            expected_exit: 772,
        },
        ExecutableExampleCase {
            name: "async_unsafe_function_bodies",
            source_relative: "ramdon_tests/async_program_surface_examples/201_async_unsafe_function_bodies.ql",
            expected_exit: 7,
        },
        ExecutableExampleCase {
            name: "async_assignment_expressions",
            source_relative: "ramdon_tests/async_program_surface_examples/202_async_assignment_expressions.ql",
            expected_exit: 27,
        },
        ExecutableExampleCase {
            name: "async_dynamic_task_array_assignments",
            source_relative: "ramdon_tests/async_program_surface_examples/203_async_dynamic_task_array_assignments.ql",
            expected_exit: 11,
        },
        ExecutableExampleCase {
            name: "async_tuple_assignment_expressions",
            source_relative: "ramdon_tests/async_program_surface_examples/204_async_tuple_assignment_expressions.ql",
            expected_exit: 19,
        },
        ExecutableExampleCase {
            name: "async_projected_root_dynamic_task_array_assignments",
            source_relative: "ramdon_tests/async_program_surface_examples/205_async_projected_root_dynamic_task_array_assignments.ql",
            expected_exit: 12,
        },
        ExecutableExampleCase {
            name: "async_local_assignment_expressions",
            source_relative: "ramdon_tests/async_program_surface_examples/206_async_local_assignment_expressions.ql",
            expected_exit: 31,
        },
        ExecutableExampleCase {
            name: "async_projected_root_tuple_assignment_expressions",
            source_relative: "ramdon_tests/async_program_surface_examples/207_async_projected_root_tuple_assignment_expressions.ql",
            expected_exit: 19,
        },
        ExecutableExampleCase {
            name: "async_scalar_dynamic_array_assignments",
            source_relative: "ramdon_tests/async_program_surface_examples/208_async_scalar_dynamic_array_assignments.ql",
            expected_exit: 23,
        },
        ExecutableExampleCase {
            name: "async_projected_root_assignment_expressions",
            source_relative: "ramdon_tests/async_program_surface_examples/209_async_projected_root_assignment_expressions.ql",
            expected_exit: 13,
        },
        ExecutableExampleCase {
            name: "async_dynamic_assignment_expressions",
            source_relative: "ramdon_tests/async_program_surface_examples/210_async_dynamic_assignment_expressions.ql",
            expected_exit: 46,
        },
        ExecutableExampleCase {
            name: "async_nested_projected_dynamic_assignment_expressions",
            source_relative: "ramdon_tests/async_program_surface_examples/211_async_nested_projected_dynamic_assignment_expressions.ql",
            expected_exit: 20,
        },
        ExecutableExampleCase {
            name: "async_nested_projected_tuple_assignment_expressions",
            source_relative: "ramdon_tests/async_program_surface_examples/212_async_nested_projected_tuple_assignment_expressions.ql",
            expected_exit: 22,
        },
        ExecutableExampleCase {
            name: "async_nested_projected_assignment_expressions",
            source_relative: "ramdon_tests/async_program_surface_examples/213_async_nested_projected_assignment_expressions.ql",
            expected_exit: 16,
        },
        ExecutableExampleCase {
            name: "async_call_root_nested_projected_assignment_expressions",
            source_relative: "ramdon_tests/async_program_surface_examples/214_async_call_root_nested_projected_assignment_expressions.ql",
            expected_exit: 14,
        },
        ExecutableExampleCase {
            name: "async_import_alias_call_root_nested_projected_assignment_expressions",
            source_relative: "ramdon_tests/async_program_surface_examples/215_async_import_alias_call_root_nested_projected_assignment_expressions.ql",
            expected_exit: 14,
        },
        ExecutableExampleCase {
            name: "async_inline_nested_projected_assignment_expressions",
            source_relative: "ramdon_tests/async_program_surface_examples/216_async_inline_nested_projected_assignment_expressions.ql",
            expected_exit: 14,
        },
        ExecutableExampleCase {
            name: "async_call_root_nested_projected_dynamic_assignment_expressions",
            source_relative: "ramdon_tests/async_program_surface_examples/217_async_call_root_nested_projected_dynamic_assignment_expressions.ql",
            expected_exit: 14,
        },
        ExecutableExampleCase {
            name: "async_import_alias_call_root_nested_projected_dynamic_assignment_expressions",
            source_relative: "ramdon_tests/async_program_surface_examples/218_async_import_alias_call_root_nested_projected_dynamic_assignment_expressions.ql",
            expected_exit: 14,
        },
        ExecutableExampleCase {
            name: "async_inline_nested_projected_dynamic_assignment_expressions",
            source_relative: "ramdon_tests/async_program_surface_examples/219_async_inline_nested_projected_dynamic_assignment_expressions.ql",
            expected_exit: 14,
        },
        ExecutableExampleCase {
            name: "async_call_root_nested_projected_tuple_assignment_expressions",
            source_relative: "ramdon_tests/async_program_surface_examples/220_async_call_root_nested_projected_tuple_assignment_expressions.ql",
            expected_exit: 22,
        },
        ExecutableExampleCase {
            name: "async_import_alias_call_root_nested_projected_tuple_assignment_expressions",
            source_relative: "ramdon_tests/async_program_surface_examples/221_async_import_alias_call_root_nested_projected_tuple_assignment_expressions.ql",
            expected_exit: 22,
        },
        ExecutableExampleCase {
            name: "async_inline_nested_projected_tuple_assignment_expressions",
            source_relative: "ramdon_tests/async_program_surface_examples/222_async_inline_nested_projected_tuple_assignment_expressions.ql",
            expected_exit: 22,
        },
        ExecutableExampleCase {
            name: "async_const_backed_tuple_assignment_expressions",
            source_relative: "ramdon_tests/async_program_surface_examples/223_async_const_backed_tuple_assignment_expressions.ql",
            expected_exit: 22,
        },
        ExecutableExampleCase {
            name: "async_main_projected_const_item_values",
            source_relative: "ramdon_tests/async_program_surface_examples/224_async_main_projected_const_item_values.ql",
            expected_exit: 5,
        },
        ExecutableExampleCase {
            name: "async_main_guarded_arithmetic_forwarded_task_handle_flows",
            source_relative: "ramdon_tests/async_program_surface_examples/225_async_main_guarded_arithmetic_forwarded_task_handle_flows.ql",
            expected_exit: 36,
        },
    ];

    // 迁移后的 `go`/`Task[T]` 程序链接 ql-runtime 静态库（ABI v1.1 符号），
    // 与 fiber 样例一致，按需构建一次并作为 `--link-input` 传入。
    let Some(staticlib) = support::fiber_runtime_staticlib() else {
        eprintln!("skipping concurrency program examples: ql-runtime staticlib unavailable");
        return;
    };
    let link_inputs = vec!["--link-input".to_string(), staticlib.display().to_string()];

    assert_fiber_example_cases_run(
        &workspace_root,
        &cases,
        &link_inputs,
        "concurrency executable example regressions",
    );
}

/// Examples that need a package/workspace layout cannot be built as one loose
/// source file. These run through `ql run <project dir>` instead, which builds
/// the workspace, links the executable, and keeps the example's documented exit
/// code as the asserted result.
#[test]
fn project_executable_examples_build_and_run() {
    let workspace_root = workspace_root();
    if !toolchain_available("project executable example test") {
        return;
    }

    let cases = [
        ProjectExecutableExampleCase {
            name: "sync_method_autodiscovery",
            project_relative: "ramdon_tests/executable_examples/119_sync_method_autodiscovery",
            expected_exit: 16,
        },
        ProjectExecutableExampleCase {
            name: "cross_package_trait_default_method",
            project_relative: "ramdon_tests/executable_examples/132_cross_package_trait_default_method",
            expected_exit: 42,
        },
        // S1：跨包泛型 `Drop`。依赖包的 `Splat[T]` 析构体只以签名进入 `.qi`，
        // 消费方要镜像函数体；同时 `Splat[Leaf]` 的 `Leaf` 字段也要析构，
        // 两层都生效时返回 42（静默泄漏时日志不是 701，返回 80）。
        ProjectExecutableExampleCase {
            name: "cross_package_generic_drop",
            project_relative: "ramdon_tests/executable_examples/177_cross_package_generic_drop",
            expected_exit: 42,
        },
        // S4.5：`std.io.File` 的大读写走受控阻塞池（`std.task.spawn_blocking`），
        // 项目示例才可能 import `std.io`，所以这两条放在项目用例里。
        ProjectExecutableExampleCase {
            name: "file_io_fiber_threshold",
            project_relative: "ramdon_tests/executable_examples/159_file_io_fiber_threshold",
            expected_exit: 42,
        },
        ProjectExecutableExampleCase {
            name: "file_io_threshold_edges",
            project_relative: "ramdon_tests/executable_examples/160_file_io_threshold_edges",
            expected_exit: 42,
        },
        ProjectExecutableExampleCase {
            name: "hashmap_string_keys",
            project_relative: "ramdon_tests/executable_examples/162_hashmap_string_keys",
            expected_exit: 42,
        },
        // 泛型容器：`HashMap[K, V]` 的符号表用法（120 个 String 键，哈希/比较/
        // 释放都是调用方传进来的函数值；跨包泛型实例化走依赖接口复核）。
        ProjectExecutableExampleCase {
            name: "hashmap_generic_symbol_table",
            project_relative: "ramdon_tests/executable_examples/170_hashmap_generic_symbol_table",
            expected_exit: 42,
        },
        // `std.memory.Box[T]` 所有权契约：`box_get` 只借（返回指针）、`box_set`
        // 覆盖前先析构旧值、`box_take` 恰好搬出一次、`box_take_default` 换而不
        // 拿空、`box_free` 析构一次并由 `block_is_owned`（HeapValidate）闸门拒绝
        // 第二次 free。跨包泛型体 + 调用方定义的 Drop 载荷，只有项目示例能表达。
        ProjectExecutableExampleCase {
            name: "memory_box_ownership",
            project_relative: "ramdon_tests/executable_examples/176_memory_box_ownership",
            expected_exit: 42,
        },
        // M6b1.5：跨包 `var self` 方法返回的载荷在丢弃点析构。`std.array.Vec.pop`
        // 的接收者是就地借用，返回值是接收者存储里的那一份；`v.pop();` 在语句
        // 位置丢弃它时，元素必须析构一次。`main` 返回析构日志：泄漏时 0、正确时
        // 1，于是退出码直接体现泄漏是否修复。
        ProjectExecutableExampleCase {
            name: "cross_package_discarded_owning_method",
            project_relative:
                "ramdon_tests/executable_examples/178_cross_package_discarded_owning_method",
            expected_exit: 1,
        },
        // strutil：`std.string` 词法面（find/slice/trim 的字节偏移契约）。
        // 成功路径返回 42（语义结果约定）：扫描/边界检查全过且源块已释放才
        // 返回 42，空操作 `return 0` 不再能冒充通过。
        ProjectExecutableExampleCase {
            name: "string_lexer_scan",
            project_relative: "ramdon_tests/executable_examples/168_string_lexer_scan",
            expected_exit: 42,
        },
        // `std.env`：host `argc/argv` 视图、环境变量与 cwd。同样是项目示例，
        // 因为要 import `std.env`/`std.option`/`std.string`。
        ProjectExecutableExampleCase {
            name: "stdlib_env",
            project_relative: "ramdon_tests/executable_examples/165_sync_stdlib_env",
            expected_exit: 42,
        },
        // std.fs 的纯字符串路径工具（`join`/`basename`/`dirname`/`extension`/
        // `is_absolute`）：只有项目示例才能 import `std.fs` 并释放结果堆块。
        ProjectExecutableExampleCase {
            name: "path_string_tools",
            project_relative: "ramdon_tests/executable_examples/167_path_string_tools",
            expected_exit: 42,
        },
        // `std.io.File` 随作用域自动关闭（`impl Drop` → `fclose`）：不写
        // `close` 也要 flush + 关句柄。188：写 10000 字节（不是 CRT 4096 字节
        // 缓冲的整数倍，约 1808 字节留在用户态）后不 `close`，函数返回后重
        // 新 `read_file` 必须读回 10000；189：析构后立刻 `remove_file` 同一
        // 路径必须成功（Windows 上未 `fclose` 的句柄会让删除拿共享冲突），
        // 再写一轮证明句柄已放掉。
        ProjectExecutableExampleCase {
            name: "file_scope_drop_flush",
            project_relative: "ramdon_tests/executable_examples/188_file_scope_drop_flush",
            expected_exit: 42,
        },
        ProjectExecutableExampleCase {
            name: "file_drop_releases_handle",
            project_relative:
                "ramdon_tests/executable_examples/189_file_drop_releases_handle",
            expected_exit: 42,
        },
    ];

    let mut failures = Vec::new();
    for case in &cases {
        if let Err(message) = run_project_executable_example_case(&workspace_root, case) {
            failures.push(message);
        }
    }

    assert!(
        failures.is_empty(),
        "project executable example regressions:\n\n{}",
        failures.join("\n\n")
    );
}

#[derive(Clone, Copy)]
struct ProjectExecutableExampleCase {
    name: &'static str,
    project_relative: &'static str,
    expected_exit: i32,
}

fn run_project_executable_example_case(
    workspace_root: &Path,
    case: &ProjectExecutableExampleCase,
) -> Result<(), String> {
    let project_path = workspace_root.join(case.project_relative);
    let mut command = ql_command(workspace_root);
    command.current_dir(workspace_root);
    command.arg("run").arg(&project_path);
    let output = run_command_capture(
        &mut command,
        format!("`ql run` project example `{}`", case.name),
    );
    let (stdout, stderr) = expect_exit_code(
        case.name,
        "project executable example run",
        &output,
        case.expected_exit,
    )?;
    // `ql run` 自动链接宿主 ql-runtime 静态库时，可能输出「产物比源码旧/自动重建」的
    // informational note（见 crates/ql-cli/src/runtime_link.rs）。这不是被运行程序自己的
    // 输出，项目可执行示例的静默断言不应据此失败。
    let stderr = strip_runtime_link_notes(&stderr);
    expect_silent_output(
        case.name,
        "project executable example run",
        &stdout,
        &stderr,
    )?;
    Ok(())
}

/// 过滤 `ql run` 自动链接 ql-runtime 时输出的两条 informational note
/// （`runtime_link.rs` 中的「已有 libql_runtime.a 比源码旧，自动重新构建」与
/// 「libql_runtime.a 比 ql-runtime 里较新的文件旧……复用现有产物」）。它们只在
/// 产物 mtime 落后于源码 mtime（例如刚做完 worktree 检出）时出现，与被测程序无关。
fn strip_runtime_link_notes(stderr: &str) -> String {
    stderr
        .lines()
        .filter(|line| {
            !line.starts_with("note: 已有 libql_runtime.a")
                && !line.starts_with("note: libql_runtime.a 比 ql-runtime")
        })
        .collect::<Vec<_>>()
        .join("\n")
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
