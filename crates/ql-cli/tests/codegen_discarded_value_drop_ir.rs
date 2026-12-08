mod support;

use support::codegen::{PassCase, run_pass_case};
use support::workspace_root;

/// M6b1：被丢弃的临时值（表达式语句、`let _ = ...`、语句位置的 `if` / 块）
/// 在丢弃点各调用一次析构函数，作用域退出不重复析构。
#[test]
fn discard_statement_drop_ir_matches() {
    let workspace_root = workspace_root();
    let case = PassCase {
        name: "discard_statement_drop_build",
        source_relative: "fixtures/codegen/pass/discard_statement_drop.ql",
        emit: "llvm-ir",
        expected_relative: "tests/codegen/pass/discard_statement_drop.ll",
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };

    if let Err(message) = run_pass_case(&workspace_root, &case) {
        panic!("discard_statement_drop IR regression:\n\n{message}");
    }
}

/// M6b1 安全闸：方法调用（任意接收者）、`extern "c"` 声明、bridge 复制出来的
/// 泛型特化的返回值都不插析构；同一份 IR 里的自由函数丢弃仍各析构一次，
/// 证明排除是形状判断而不是整条语句被跳过。
#[test]
fn discard_gate_shared_receiver_ir_matches() {
    let workspace_root = workspace_root();
    let case = PassCase {
        name: "discard_gate_shared_receiver_build",
        source_relative: "fixtures/codegen/pass/discard_gate_shared_receiver.ql",
        emit: "llvm-ir",
        expected_relative: "tests/codegen/pass/discard_gate_shared_receiver.ll",
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };

    if let Err(message) = run_pass_case(&workspace_root, &case) {
        panic!("discard_gate_shared_receiver IR regression:\n\n{message}");
    }
}

/// M6b1：循环体里的丢弃每轮析构一次，析构调用在回边之前。
#[test]
fn discard_loop_body_drop_ir_matches() {
    let workspace_root = workspace_root();
    let case = PassCase {
        name: "discard_loop_body_drop_build",
        source_relative: "fixtures/codegen/pass/discard_loop_body_drop.ql",
        emit: "llvm-ir",
        expected_relative: "tests/codegen/pass/discard_loop_body_drop.ll",
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };

    if let Err(message) = run_pass_case(&workspace_root, &case) {
        panic!("discard_loop_body_drop IR regression:\n\n{message}");
    }
}

/// M6c：语句位置、无 else 的 `if`，then 分支尾临时值在 then 块 scope exit
/// 析构。修复前这条形状走 outer 值目标、被外层丢弃跳过（MIR 里没有 drop
/// glue）；修复后按分支降级，块尾 `make_item()` 的 `Item` 在分支退出路径上
/// 调用一次 `Item::drop`。同一份 fixture 的第二个 if 是反向对照：then 尾是
/// 不需要析构的 `Int` 调用，仍走值路径。
#[test]
fn if_stmt_then_temp_drop_ir_matches() {
    let workspace_root = workspace_root();
    let case = PassCase {
        name: "if_stmt_then_temp_drop_build",
        source_relative: "fixtures/codegen/pass/if_stmt_then_temp_drop.ql",
        emit: "llvm-ir",
        expected_relative: "tests/codegen/pass/if_stmt_then_temp_drop.ll",
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };

    if let Err(message) = run_pass_case(&workspace_root, &case) {
        panic!("if_stmt_then_temp_drop IR regression:\n\n{message}");
    }
}