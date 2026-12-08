mod support;

use support::codegen::{run_pass_case, PassCase};
use support::workspace_root;

/// 枚举 drop glue 的 IR 形状：读 tag，`switch` 到活跃 variant，只析构该 variant 的 payload 字段，然后继续执行块尾的终结指令。
#[test]
fn enum_drop_glue_ir_matches() {
    let workspace_root = workspace_root();
    let case = PassCase {
        name: "enum_drop_glue_build",
        source_relative: "fixtures/codegen/pass/enum_drop_glue.ql",
        emit: "llvm-ir",
        expected_relative: "tests/codegen/pass/enum_drop_glue.ll",
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };

    if let Err(message) = run_pass_case(&workspace_root, &case) {
        panic!("enum_drop_glue IR regression:\n\n{message}");
    }
}

/// 枚举自身有 Drop 的 IR 顺序：先调用枚举析构函数，再按 tag 析构当前 variant 的 payload。
#[test]
fn enum_own_drop_then_payload_ir_matches() {
    let workspace_root = workspace_root();
    let case = PassCase {
        name: "enum_own_drop_then_payload_build",
        source_relative: "fixtures/codegen/pass/enum_own_drop_then_payload.ql",
        emit: "llvm-ir",
        expected_relative: "tests/codegen/pass/enum_own_drop_then_payload.ll",
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };

    if let Err(message) = run_pass_case(&workspace_root, &case) {
        panic!("enum_own_drop_then_payload IR regression:\n\n{message}");
    }
}

/// 枚举变体构造的所有权转移：payload 从来源局部搬进枚举后，来源局部的 drop flag 必须被清掉，否则枚举析构时会把 payload 析构两次。
#[test]
fn enum_construct_moves_payload_ir_matches() {
    let workspace_root = workspace_root();
    let case = PassCase {
        name: "enum_construct_moves_payload_build",
        source_relative: "fixtures/codegen/pass/enum_construct_moves_payload.ql",
        emit: "llvm-ir",
        expected_relative: "tests/codegen/pass/enum_construct_moves_payload.ll",
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };

    if let Err(message) = run_pass_case(&workspace_root, &case) {
        panic!("enum_construct_moves_payload IR regression:\n\n{message}");
    }
}

/// `?` 提前返回路径上的枚举析构：错误边必须先检查并析构本作用域已经拥有的局部
/// （`guard` 的 `$drop_flag` 检查 + Leaf drop 调用），再把传播的错误 payload 搬进
/// 重建的枚举返回；成功边继续按块尾析构。
#[test]
fn enum_question_mark_drops_owned_locals_ir_matches() {
    let workspace_root = workspace_root();
    let case = PassCase {
        name: "enum_question_mark_drops_owned_locals_build",
        source_relative: "fixtures/codegen/pass/enum_question_mark_drops_owned_locals.ql",
        emit: "llvm-ir",
        expected_relative: "tests/codegen/pass/enum_question_mark_drops_owned_locals.ll",
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };

    if let Err(message) = run_pass_case(&workspace_root, &case) {
        panic!("enum question-mark local drop IR regression:\n\n{message}");
    }
}
