//! 循环体是语句位置：体尾 `if/else` 的值被丢弃，两个分支不必同型。这里固定
//! IR，确保 `while` 体尾的 `if` 仍按语句生成（不落进需要统一类型的值临时量），
//! 同时不再触发 “if branches must produce a consistent type”。

mod support;

use support::codegen::{PassCase, run_pass_case};
use support::workspace_root;

/// `while` 体尾 `if/else`：then 分支尾是 `Int` 赋值、else 分支尾是 `Bool`
/// 赋值；两个分支都按语句检查，IR 里各走各的基本块。
#[test]
fn loop_body_tail_if_is_checked_in_statement_position() {
    let workspace_root = workspace_root();
    let case = PassCase {
        name: "loop_body_tail_if_statement_llvm_ir",
        source_relative: "fixtures/codegen/pass/loop_body_tail_if_statement.ql",
        emit: "llvm-ir",
        expected_relative: "tests/codegen/pass/loop_body_tail_if_statement.ll",
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };
    if let Err(message) = run_pass_case(&workspace_root, &case) {
        panic!("loop-body tail `if` statement-position LLVM IR regression:\n\n{message}");
    }
}
