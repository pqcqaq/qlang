mod support;

use support::codegen::{PassCase, run_pass_case};
use support::workspace_root;

/// 重新赋值覆盖一个仍持有值的析构 place 的 IR 形状：在 store 之前按
/// `$drop_flag` 检查并调用旧值的析构函数，随后 store 新值、把标志置回 true。
/// 旧值与新值各析构一次，不会漏掉旧值（P1 泄漏），也不会因为“移走后再赋值”而
/// 析构两次——自赋值与经参数搬回的赋值路径上，标志在检查前已被清成 false。
#[test]
fn reassign_drop_old_value_ir_matches() {
    let workspace_root = workspace_root();
    let case = PassCase {
        name: "reassign_drop_old_value_build",
        source_relative: "fixtures/codegen/pass/reassign_drop_old_value.ql",
        emit: "llvm-ir",
        expected_relative: "tests/codegen/pass/reassign_drop_old_value.ll",
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };

    if let Err(message) = run_pass_case(&workspace_root, &case) {
        panic!("reassign drop of the overwritten value IR regression:\n\n{message}");
    }
}
