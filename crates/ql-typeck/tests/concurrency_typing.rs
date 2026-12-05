//! S1 并发表面（`go` / `scope` / `Task[T]`）的类型检查测试。
//!
//! 当前切片只实现到“解析 + 类型检查 + 仿射句柄诊断”：typeck 会对每个并发节点补一条
//! “lowering 未实现”的模块级诊断，避免后端在 MIR/codegen 未实现时生成错误代码。
//! 因此下面的断言会先过滤掉那条诊断，只验证仿射句柄规则本身。

mod support;

const LOWERING_DEFERRED: &str = "`go`/`scope` lowering to the fiber task ABI is not implemented";

fn messages(source: &str) -> Vec<String> {
    support::diagnostic_messages(source)
}

/// 去掉“lowering 未实现”那条占位诊断，只留下真正的类型/所有权诊断。
fn type_messages(source: &str) -> Vec<String> {
    messages(source)
        .into_iter()
        .filter(|message| !message.contains(LOWERING_DEFERRED))
        .collect()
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
        type_messages.iter().any(|message| message.contains(
            "a task handle cannot be discarded with `_`"
        )),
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
fn spawning_a_method_call_is_rejected() {
    let type_messages = type_messages(
        r#"
struct Counter {
    value: Int,
}

extend Counter {
    fn bump(move self) -> Int {
        return self.value + 1
    }
}

fn main() -> Int {
    let counter = Counter { value: 0 }
    go counter.bump()
    return 0
}
"#,
    );

    assert!(
        type_messages
            .iter()
            .any(|message| message.contains("`go` cannot spawn a method call")),
        "expected the method-entry diagnostic, got {type_messages:?}"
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
fn lowering_is_explicitly_deferred_for_concurrency_syntax() {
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

    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains(LOWERING_DEFERRED)),
        "the S1 slice must state that lowering is deferred, got {diagnostics:?}"
    );
}
