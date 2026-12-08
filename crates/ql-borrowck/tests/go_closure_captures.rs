use ql_borrowck::analyze_module as analyze_borrowck;
use ql_hir::lower_module as lower_hir;
use ql_mir::lower_module as lower_mir;
use ql_parser::parse_source;
use ql_resolve::resolve_module;
use ql_typeck::analyze_module as analyze_types;

fn diagnostic_messages(source: &str) -> Vec<String> {
    let ast = parse_source(source).expect("source should parse");
    let hir = lower_hir(&ast);
    let resolution = resolve_module(&hir);
    let typeck = analyze_types(&hir, &resolution);
    let mir = lower_mir(&hir, &resolution);
    let borrowck = analyze_borrowck(&hir, &resolution, &typeck, &mir);
    borrowck
        .diagnostics()
        .iter()
        .map(|diagnostic| diagnostic.message.clone())
        .collect()
}

/// S2 + D4：`go` 的 callee 可以是 `move` 闭包；copy-like 标量捕获按 E-04
/// 复制进任务帧，借用检查不再要求 `go` 的操作数是具名函数直调。
#[test]
fn go_move_closure_with_copy_like_captures_is_allowed() {
    let messages = diagnostic_messages(
        r#"
fn main() -> Int {
    let base: Int = 40
    let offset: Int = 2
    let handle = go (move () => base + offset)()
    return handle.join()
}
"#,
    );

    assert!(
        messages.is_empty(),
        "copy-like `move` captures should cross the fiber boundary, got: {messages:?}"
    );
}

/// S2 + D4：非 `move` 闭包会把环境留在调用者栈上，任务可能比调用者活得久，
/// 必须按 E_CLOSURE_GO 拒绝。
#[test]
fn go_closure_without_move_is_rejected() {
    let messages = diagnostic_messages(
        r#"
fn main() -> Int {
    let base: Int = 40
    let handle = go (() => base)()
    return handle.join()
}
"#,
    );

    assert!(
        messages.iter().any(|message| message
            == "`go` closures must be `move`: the environment is copied into the task frame"),
        "expected the E_CLOSURE_GO diagnostic, got: {messages:?}"
    );
}

/// S2 + G1：`move` 但捕获 owning 值（`String`）的闭包跨 fiber 仍然拒绝：
/// 先命中「`move` 只能捕获 copy-like」的形状规则，再命中 G1 的 go 文案。
#[test]
fn go_move_closure_with_owning_capture_is_rejected() {
    let messages = diagnostic_messages(
        r#"
fn main() -> Int {
    let tag: String = "p2a"
    let handle = go (move () => if tag == "p2a" { 42 } else { 0 })()
    return handle.join()
}
"#,
    );

    assert!(
        messages
            .iter()
            .any(|message| message == "`move` closures can only capture copy-like values yet"),
        "expected the P2b2 shape diagnostic, got: {messages:?}"
    );
    assert!(
        messages.iter().any(|message| message
            == "a closure that captures an owning value cannot be passed to a `go` task yet"),
        "expected the G1 go escape diagnostic, got: {messages:?}"
    );
}

/// S2：非捕获闭包没有环境要跨 fiber，`move` 只是形式，仍应放行。
#[test]
fn go_move_closure_without_captures_is_allowed() {
    let messages = diagnostic_messages(
        r#"
fn main() -> Int {
    let handle = go (move () => 42)()
    return handle.join()
}
"#,
    );

    assert!(
        messages.is_empty(),
        "a non-capturing `move` closure should be spawnable, got: {messages:?}"
    );
}

/// S2 + D4：callable 绑定作为 `go` 的 callee 时被移进任务帧；同一个绑定再
/// 次跨 fiber 使用必须按「used after move」拒绝（任务帧每帧只持有一份环境，
/// 环境在任务结束时由 thunk 释放一次）。
#[test]
fn go_callable_binding_is_moved_into_the_task() {
    let messages = diagnostic_messages(
        r#"
fn main() -> Int {
    let base: Int = 40
    let f = move () => base + 2
    let first = go f()
    let second = go f()
    let a: Int = first.join()
    let b: Int = second.join()
    return a + b
}
"#,
    );

    assert!(
        messages
            .iter()
            .any(|message| message == "local `f` was used after move"),
        "spawning a callable binding twice should report a use-after-move, got: {messages:?}"
    );
}

/// S2：callable 绑定作为 `go` 的 callee 只跨 fiber 一次时不被拒绝。
#[test]
fn go_callable_binding_can_cross_the_fiber_boundary_once() {
    let messages = diagnostic_messages(
        r#"
fn main() -> Int {
    let base: Int = 40
    let f = move () => base + 2
    let handle = go f()
    return handle.join()
}
"#,
    );

    assert!(
        messages.is_empty(),
        "a `move` callable binding should be spawnable once, got: {messages:?}"
    );
}
