mod support;

use support::codegen::{run_pass_case, PassCase};
use support::workspace_root;

/// `for` 循环消费定长数组时，早退路径上的 `CleanupKind::DropRemaining` 的 IR 形状：
/// 数组元素用 loop header 已有的运行时 index 做剩余循环，`break` 只析构未消费后缀。
/// 这个金样锁住 M6c2a 的 straggler cleanup 语义（新文件，不改既有金样）。
#[test]
fn for_consume_break_ir_matches() {
    let workspace_root = workspace_root();
    let case = PassCase {
        name: "for_consume_break_build",
        source_relative: "fixtures/codegen/pass/for_consume_break.ql",
        emit: "llvm-ir",
        expected_relative: "tests/codegen/pass/for_consume_break.ll",
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };

    if let Err(message) = run_pass_case(&workspace_root, &case) {
        panic!("for-loop consume/break IR regression:\n\n{message}");
    }
}

/// M6c2b：消费性 `for` 的 iterable 是投影（`holder.items`）时，IR 先在循环
/// preheader 把投影装载进一个新的循环临时量，再对这个临时量走普通的整值消费
/// 与剩余清理（`drop_remaining_*` 的运行时下标循环），容器字段自身的整值析构
/// 守卫保持为 false。这个金样锁住「投影先物化、再按整值消费」的形状。
#[test]
fn for_consume_projected_iterable_ir_matches() {
    let workspace_root = workspace_root();
    let case = PassCase {
        name: "for_consume_projected_iterable_build",
        source_relative: "fixtures/codegen/pass/for_consume_projected_iterable.ql",
        emit: "llvm-ir",
        expected_relative: "tests/codegen/pass/for_consume_projected_iterable.ll",
        mock_compiler: false,
        mock_archiver: false,
        archiver_style: None,
        header_surface: None,
        expected_header_relative: None,
    };

    if let Err(message) = run_pass_case(&workspace_root, &case) {
        panic!("projected consuming iterable IR regression:\n\n{message}");
    }
}
