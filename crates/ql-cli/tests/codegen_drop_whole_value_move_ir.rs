mod support;

use support::codegen::{PassCase, run_pass_case};
use support::workspace_root;

/// 带析构类型的**合法整值移动**（绑定 → 绑定、绑定 → 参数、`move self` 接收者）
/// 的 IR 形状：每次移动都清源位置的 `$drop_flag`，所以每条路径上析构调用只出现
/// 一次。这个金样锁住"整值移动不会变成部分移动"的 codegen 事实，和
/// `tests/ui/drop_move_*.ql` 的负例互为对照。
#[test]
fn drop_whole_value_move_ir_matches() {
    let workspace_root = workspace_root();
    let case = PassCase {
        name: "drop_whole_value_move_build",
        source_relative: "fixtures/codegen/pass/drop_whole_value_move.ql",
        emit: "llvm-ir",
        expected_relative: "tests/codegen/pass/drop_whole_value_move.ll",
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };

    if let Err(message) = run_pass_case(&workspace_root, &case) {
        panic!("drop whole-value move IR regression:\n\n{message}");
    }
}
