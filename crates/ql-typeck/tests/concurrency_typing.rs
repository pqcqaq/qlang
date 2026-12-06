//! S1.5 并发表面（`go` / `scope` / `Task[T]`）的类型检查测试。
//!
//! S1.5 起 `go`/`scope` 已经由 MIR 与 LLVM 后端降级到 fiber task ABI，
//! typeck 不再补“lowering 未实现”的占位诊断。因此下面的断言直接验证
//! 类型规则与仿射句柄规则本身。

mod support;

fn messages(source: &str) -> Vec<String> {
    support::diagnostic_messages(source)
}

/// 并发语法现在应当只产出真正的类型/所有权诊断。
fn type_messages(source: &str) -> Vec<String> {
    messages(source)
}

fn find_function<'a>(hir: &'a ql_hir::Module, name: &str) -> &'a ql_hir::Function {
    hir.items
        .iter()
        .find_map(|item_id| match &hir.item(*item_id).kind {
            ql_hir::ItemKind::Function(function) if function.name == name => Some(function),
            _ => None,
        })
        .unwrap_or_else(|| panic!("expected a function named `{name}`"))
}

fn main_tail(hir: &ql_hir::Module) -> ql_hir::ExprId {
    let function = find_function(hir, "main");
    let body = function.body.expect("main should have a body");
    hir.block(body)
        .tail
        .expect("main body should end in a tail expression")
}

#[test]
fn go_expression_gets_task_handle_type() {
    let (hir, result) = support::analyze(
        r#"
fn work() -> Int {
    return 1
}

fn main() -> Int {
    go work()
}
"#,
    );

    let go_expr = main_tail(&hir);
    assert!(
        matches!(hir.expr(go_expr).kind, ql_hir::ExprKind::Go(_)),
        "expected the tail expression to be a `go` node"
    );

    let ty = result
        .expr_ty(go_expr)
        .expect("a `go` expression should be typed");
    assert_eq!(format!("{ty}"), "Task[Int]");
}

#[test]
fn unconsumed_task_handle_is_reported() {
    let type_messages = type_messages(
        r#"
fn work() -> Int {
    return 1
}

fn main() -> Int {
    let handle = go work()
    return 0
}
"#,
    );

    assert!(
        type_messages
            .iter()
            .any(|message| message
                == "task handle `handle` is never consumed; join, try_join, cancel or std.task.detach it"),
        "expected the affine-handle diagnostic, got {type_messages:?}"
    );
}

#[test]
fn discarded_task_handle_with_wildcard_is_reported() {
    let type_messages = type_messages(
        r#"
fn work() -> Int {
    return 1
}

fn main() -> Int {
    let _ = go work()
    return 0
}
"#,
    );

    assert!(
        type_messages
            .iter()
            .any(|message| message.contains("a task handle cannot be discarded with `_`")),
        "expected the wildcard-discard diagnostic, got {type_messages:?}"
    );
}

#[test]
fn joining_a_task_handle_consumes_it() {
    let type_messages = type_messages(
        r#"
fn work() -> Int {
    return 1
}

fn main() -> Int {
    let handle = go work()
    return handle.join()
}
"#,
    );

    assert!(
        type_messages.is_empty(),
        "join should consume the handle without further diagnostics, got {type_messages:?}"
    );
}

#[test]
fn cancelling_a_task_handle_consumes_it() {
    let type_messages = type_messages(
        r#"
fn work() -> Int {
    return 1
}

fn main() -> Int {
    let handle = go work()
    handle.cancel()
    return 0
}
"#,
    );

    assert!(
        type_messages.is_empty(),
        "cancel should consume the handle without further diagnostics, got {type_messages:?}"
    );
}

#[test]
fn moving_a_task_handle_into_a_binding_transfers_ownership() {
    let type_messages = type_messages(
        r#"
fn work() -> Int {
    return 1
}

fn main() -> Int {
    let original = go work()
    let transferred = original
    return 0
}
"#,
    );

    // 句柄转移到 `transferred` 之后，只有新持有者需要报“未消费”；
    // 原绑定不能再报一次，否则会误导用户以为有两条泄漏。
    assert!(
        type_messages
            .iter()
            .any(|message| message.contains("task handle `transferred` is never consumed")),
        "expected the new owner to be reported, got {type_messages:?}"
    );
    assert!(
        !type_messages
            .iter()
            .any(|message| message.contains("task handle `original`")),
        "the transferred-from binding must not be reported again, got {type_messages:?}"
    );
}

#[test]
fn double_consumption_is_reported() {
    let type_messages = type_messages(
        r#"
fn work() -> Int {
    return 1
}

fn main() -> Int {
    let handle = go work()
    let first = handle.join()
    return handle.join()
}
"#,
    );

    assert!(
        type_messages
            .iter()
            .any(|message| message.contains("is used after it was already consumed or moved")),
        "expected the double-consumption diagnostic, got {type_messages:?}"
    );
}

#[test]
fn go_outside_a_function_body_is_reported() {
    let type_messages = type_messages(
        r#"
fn work() -> Int {
    return 1
}

const VALUE: Int = go work()

fn main() -> Int {
    return 0
}
"#,
    );

    assert!(
        type_messages
            .iter()
            .any(|message| message == "`go` is only allowed inside a function or closure body"),
        "expected the context diagnostic, got {type_messages:?}"
    );
}

#[test]
fn statement_form_go_inside_scope_needs_no_handle() {
    let type_messages = type_messages(
        r#"
fn work() -> Int {
    return 1
}

fn main() -> Int {
    let value = scope {
        go work();
        7
    }
    return value
}
"#,
    );

    // 语句式 `go f();` 的值被丢弃，任务挂到最近的 nursery（这里是最内层 scope），
    // 因此不产生仿射句柄诊断。
    assert!(
        type_messages.is_empty(),
        "statement-form `go` should not produce handle diagnostics, got {type_messages:?}"
    );
}

#[test]
fn lowering_is_no_longer_reported_as_deferred() {
    let diagnostics = messages(
        r#"
fn work() -> Int {
    return 1
}

fn main() -> Int {
    let handle = go work()
    return handle.join()
}
"#,
    );

    // S1.5 已把 `go`/`scope` 接到 fiber ABI，typeck 不应再报任何
    // “lowering 未实现”的占位诊断。
    assert!(
        diagnostics.is_empty(),
        "concurrency syntax should type-check cleanly, got {diagnostics:?}"
    );
}

#[test]
fn try_join_consumes_the_handle_without_lowering_diagnostics() {
    // S3：`try_join` 已由 MIR 降到 ABI，typeck 不再给“未实现”占位诊断；
    // 结果类型是 `Option[T]`，丢弃结果也合法（任务转后台）。
    let type_messages = type_messages(
        r#"
fn work() -> Int {
    return 1
}

fn main() -> Int {
    let handle = go work()
    handle.try_join()
    return 0
}
"#,
    );

    assert!(
        type_messages.is_empty(),
        "try_join should consume the handle without diagnostics, got {type_messages:?}"
    );
}

#[test]
fn try_join_result_is_an_option_of_the_task_output() {
    let type_messages = type_messages(
        r#"
fn work() -> Int {
    return 1
}

fn main() -> Int {
    let handle = go work()
    let result = handle.try_join()
    let wrong: Int = result
    return wrong
}
"#,
    );

    assert!(
        type_messages
            .iter()
            .any(|message| message.contains("found `std.option.Option[Int]`")),
        "expected the try_join value to be `Option[Int]`, got {type_messages:?}"
    );
}

#[test]
fn detaching_a_task_handle_consumes_it() {
    // `std.task.detach` 的库函数体只调用内建 `__detach` 方法；这里直接验证
    // 内建的仿射语义：脱管消费句柄。
    let type_messages = type_messages(
        r#"
fn work() -> Int {
    return 1
}

fn main() -> Int {
    let handle = go work()
    handle.__detach()
    handle.join()
    return 0
}
"#,
    );

    assert!(
        type_messages
            .iter()
            .any(|message| message.contains("used after it was already consumed or moved")),
        "expected detach to consume the handle, got {type_messages:?}"
    );
}
