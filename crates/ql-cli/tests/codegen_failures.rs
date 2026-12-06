mod support;

use support::codegen::{FailCase, run_fail_case};
use support::workspace_root;

#[test]
fn codegen_failure_cases_match() {
    let workspace_root = workspace_root();
    let mut failures = Vec::new();

    for case in codegen_fail_cases() {
        if let Err(message) = run_fail_case(&workspace_root, case) {
            failures.push(message);
        }
    }

    assert!(
        failures.is_empty(),
        "codegen failure regressions:\n\n{}",
        failures.join("\n\n")
    );
}

fn codegen_fail_cases() -> &'static [FailCase] {
    &[
        FailCase {
            name: "uninferable_generic_type_parameter_build",
            source_relative: "tests/codegen/fail/uninferable_generic_type_parameter_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/uninferable_generic_type_parameter_build.stderr",
            extra_args: &[],
        },
        // 长度参数只能出现在类型与数组长度位置：`return N * value` 里的 `N`
        // 没有对应的数组长度上下文，前端要给出明确诊断，而不是留到后端
        // 报“无法降低未解析名字”或直接 ICE。
        FailCase {
            name: "generic_parameter_used_as_value_build",
            source_relative: "tests/codegen/fail/generic_parameter_used_as_value_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/generic_parameter_used_as_value_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "unsupported_extern_rust_abi_build",
            source_relative: "tests/codegen/fail/unsupported_extern_rust_abi_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/unsupported_extern_rust_abi_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "unsupported_extern_rust_abi_definition_build",
            source_relative: "tests/codegen/fail/unsupported_extern_rust_abi_definition_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/unsupported_extern_rust_abi_definition_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "unsupported_empty_array_without_expected_build",
            source_relative: "tests/codegen/fail/unsupported_empty_array_without_expected_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/unsupported_empty_array_without_expected_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "unsupported_for_build",
            source_relative: "tests/codegen/fail/unsupported_for_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/unsupported_for_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "unsupported_cleanup_for_build",
            source_relative: "tests/codegen/fail/unsupported_cleanup_for_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/unsupported_cleanup_for_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "unsupported_async_generic_main_build",
            source_relative: "tests/codegen/fail/unsupported_async_generic_main_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/unsupported_async_generic_main_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "unsupported_deferred_multi_segment_type_build",
            source_relative: "tests/codegen/fail/unsupported_deferred_multi_segment_type_build.ql",
            emit: "dylib",
            expected_stderr_relative: "tests/codegen/fail/unsupported_deferred_multi_segment_type_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "dylib_requires_export_build",
            source_relative: "tests/codegen/fail/dylib_requires_export_build.ql",
            emit: "dylib",
            expected_stderr_relative: "tests/codegen/fail/dylib_requires_export_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "executable_header_build",
            source_relative: "fixtures/codegen/pass/minimal_build.ql",
            emit: "exe",
            expected_stderr_relative: "tests/codegen/fail/executable_header_build.stderr",
            extra_args: &["--header"],
        },
        // S2 之后 `async fn`/`await`/`spawn` 已从语言里删除，句柄仿射性由
        // `go`/`Task[T]`/`join()` 表达。下面这批 fixture 是旧 async 版
        // use-after-move 用例的迁移结果，外加新语法下独有的重复消费形态；
        // 它们此前因为旧的专用 driver 被删掉而没有任何测试引用（见
        // report.md 的「游离 fixture」一节），统一挂到这里。
        FailCase {
            name: "composed_dynamic_task_handle_use_after_move_build",
            source_relative: "tests/codegen/fail/composed_dynamic_task_handle_use_after_move_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/composed_dynamic_task_handle_use_after_move_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "alias_sourced_composed_dynamic_task_handle_use_after_move_build",
            source_relative: "tests/codegen/fail/alias_sourced_composed_dynamic_task_handle_use_after_move_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/alias_sourced_composed_dynamic_task_handle_use_after_move_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "aliased_direct_task_handle_use_after_move_build",
            source_relative: "tests/codegen/fail/aliased_direct_task_handle_use_after_move_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/aliased_direct_task_handle_use_after_move_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "aliased_direct_task_handle_tuple_repackage_use_after_move_build",
            source_relative: "tests/codegen/fail/aliased_direct_task_handle_tuple_repackage_use_after_move_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/aliased_direct_task_handle_tuple_repackage_use_after_move_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "aliased_dynamic_task_handle_root_use_after_move_build",
            source_relative: "tests/codegen/fail/aliased_dynamic_task_handle_root_use_after_move_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/aliased_dynamic_task_handle_root_use_after_move_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "aliased_dynamic_task_handle_root_tuple_repackage_use_after_move_build",
            source_relative: "tests/codegen/fail/aliased_dynamic_task_handle_root_tuple_repackage_use_after_move_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/aliased_dynamic_task_handle_root_tuple_repackage_use_after_move_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "dynamic_task_array_index_assignment_after_consume_build",
            source_relative: "tests/codegen/fail/dynamic_task_array_index_assignment_after_consume_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/dynamic_task_array_index_assignment_after_consume_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "projected_root_const_dynamic_task_handle_use_after_move_build",
            source_relative: "tests/codegen/fail/projected_root_const_dynamic_task_handle_use_after_move_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/projected_root_const_dynamic_task_handle_use_after_move_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "task_handle_join_twice_build",
            source_relative: "tests/codegen/fail/task_handle_join_twice_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/task_handle_join_twice_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "task_handle_consumed_by_call_argument_build",
            source_relative: "tests/codegen/fail/task_handle_consumed_by_call_argument_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/task_handle_consumed_by_call_argument_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "task_handle_struct_field_consumed_twice_build",
            source_relative: "tests/codegen/fail/task_handle_struct_field_consumed_twice_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/task_handle_struct_field_consumed_twice_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "task_handle_array_element_consumed_twice_build",
            source_relative: "tests/codegen/fail/task_handle_array_element_consumed_twice_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/task_handle_array_element_consumed_twice_build.stderr",
            extra_args: &[],
        },
        // 以下 5 条覆盖 W2 之后仍然静默的四类仿射缺口（T-01/T-03）：字段/静态
        // 下标投影上的重复 join、跨函数转发返回后的重复 join、join 之后重新
        // 绑定再消费、以及已消费句柄装进聚合字段。诊断由 borrowck 的
        //「join/cancel 消费接收者路径」给出，与 typeck 的仿射句柄表互补：
        // typeck 只看直接局部，投影/返回值/聚合里的所有权由 borrowck 的移动
        // 状态负责。
        FailCase {
            name: "task_handle_projection_join_twice_build",
            source_relative: "tests/codegen/fail/task_handle_projection_join_twice_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/task_handle_projection_join_twice_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "task_handle_array_projection_join_twice_build",
            source_relative: "tests/codegen/fail/task_handle_array_projection_join_twice_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/task_handle_array_projection_join_twice_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "task_handle_returned_join_twice_build",
            source_relative: "tests/codegen/fail/task_handle_returned_join_twice_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/task_handle_returned_join_twice_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "task_handle_rebind_after_join_build",
            source_relative: "tests/codegen/fail/task_handle_rebind_after_join_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/task_handle_rebind_after_join_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "task_handle_consumed_into_aggregate_build",
            source_relative: "tests/codegen/fail/task_handle_consumed_into_aggregate_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/task_handle_consumed_into_aggregate_build.stderr",
            extra_args: &[],
        },
        FailCase {
            name: "task_handle_never_consumed_build",
            source_relative: "tests/codegen/fail/task_handle_never_consumed_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/task_handle_never_consumed_build.stderr",
            extra_args: &[],
        },
        // S1 之后 bound 调用本身已按实例化类型静态派发；这条残留限界属于
        // S2：泛型 `impl` 块里的默认方法没有被 CLI forwarder 复制成
        // `extend Type` 副本，具体接收者上的调用只能报清晰诊断，不能崩。
        FailCase {
            name: "trait_generic_impl_default_method_build",
            source_relative: "tests/codegen/fail/trait_generic_impl_default_method_build.ql",
            emit: "llvm-ir",
            expected_stderr_relative: "tests/codegen/fail/trait_generic_impl_default_method_build.stderr",
            extra_args: &[],
        },
    ]
}
