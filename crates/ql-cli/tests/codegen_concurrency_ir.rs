//! S1.5 `go` / `scope` 的 LLVM IR 黄金测试。
//!
//! 这些 golden 记录 fiber task ABI 的接线形状：只允许出现 qlrt_task_* /
//! qlrt_scope_* 的 declare 以及 `__go_thunk_*` 定义，不允许把旧的 async
//! 运行时内联进程序；参数环境、join 结果和 nursery 顺序都必须体现在 IR 里。

mod support;

use std::fs;

use support::codegen::{PassCase, run_pass_case};
use support::workspace_root;

fn concurrency_ir_stems() -> &'static [&'static str] {
    &[
        "go_handle_join",
        "go_statement_scope",
        "go_cancel_nested_scope",
        "go_try_join_handle",
        "go_handle_detach",
        "migrated_program_main_join",
        "migrated_for_task_join",
    ]
}

#[test]
fn concurrency_ir_codegen_cases_match() {
    let workspace_root = workspace_root();
    let mut failures = Vec::new();

    for stem in concurrency_ir_stems() {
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
        "concurrency LLVM IR codegen regressions:\n\n{}",
        failures.join("\n\n")
    );
}

#[test]
fn concurrency_ir_declares_fiber_runtime_instead_of_inlining_async() {
    let workspace_root = workspace_root();
    let declared_by_stem: &[(&str, &[&str])] = &[
        (
            "go_handle_join",
            &[
                "qlrt_task_spawn",
                "qlrt_task_join",
                "qlrt_task_free",
                "qlrt_scope_enter",
                "qlrt_scope_exit",
            ],
        ),
        (
            "go_statement_scope",
            &["qlrt_scope_spawn", "qlrt_scope_enter", "qlrt_scope_exit"],
        ),
        (
            "migrated_program_main_join",
            &[
                "qlrt_task_spawn",
                "qlrt_task_join",
                "qlrt_task_free",
                "qlrt_scope_enter",
                "qlrt_scope_exit",
            ],
        ),
        (
            "migrated_for_task_join",
            &["qlrt_task_spawn", "qlrt_task_join", "qlrt_task_free"],
        ),
        (
            "go_cancel_nested_scope",
            &[
                "qlrt_task_spawn",
                "qlrt_task_cancel",
                "qlrt_task_detach",
                "qlrt_scope_spawn",
                "qlrt_scope_enter",
                "qlrt_scope_exit",
            ],
        ),
        (
            "go_handle_detach",
            &["qlrt_task_spawn", "qlrt_task_detach"],
        ),
        (
            "go_try_join_handle",
            &[
                "qlrt_task_spawn",
                "qlrt_task_join",
                "qlrt_task_free",
                "qlrt_task_try_join",
                "qlrt_task_detach",
            ],
        ),
    ];

    for (stem, symbols) in declared_by_stem {
        let relative = format!("tests/codegen/pass/{stem}.ll");
        let path = workspace_root.join(&relative);
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("read golden `{}`: {error}", path.display()));

        for symbol in *symbols {
            assert!(
                text.contains("declare") && text.contains(*symbol),
                "`{relative}` must declare `{symbol}`"
            );
        }
        assert!(
            text.contains("__go_thunk_"),
            "`{relative}` must define a `__go_thunk_*` task entry"
        );
        assert!(
            !text.contains("define ptr @qlrt_async_"),
            "`{relative}` must not inline the legacy async runtime"
        );
    }
}

/// S-06 / S-07：`go` 与 `scope` 的 lowering 不是切换点——不允许在 spawn 与
/// join 之间插入抢占 tick（`qlrt_task_yield`）或主动 park。M:1 协作调度只在
/// join / yield / park / scope-exit join 处切换。
#[test]
fn go_spawn_is_not_a_switch_point() {
    let workspace_root = workspace_root();
    for stem in concurrency_ir_stems() {
        let relative = format!("tests/codegen/pass/{stem}.ll");
        let path = workspace_root.join(&relative);
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("read golden `{}`: {error}", path.display()));
        for forbidden in ["@qlrt_task_yield", "@qlrt_task_park"] {
            assert!(
                !text.contains(forbidden),
                "`{relative}` must not lower `go` to a switch point (`{forbidden}`)"
            );
        }
    }
}