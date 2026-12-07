use ql_borrowck::{analyze_module as analyze_borrowck, render_result};
use ql_diagnostics::Diagnostic;
use ql_hir::lower_module as lower_hir;
use ql_mir::lower_module as lower_mir;
use ql_parser::parse_source;
use ql_resolve::resolve_module;
use ql_typeck::analyze_module as analyze_types;

fn diagnostic_messages(source: &str) -> Vec<String> {
    borrowck_diagnostics(source)
        .into_iter()
        .map(|diagnostic| diagnostic.message)
        .collect()
}

fn borrowck_diagnostics(source: &str) -> Vec<Diagnostic> {
    let ast = parse_source(source).expect("source should parse");
    let hir = lower_hir(&ast);
    let resolution = resolve_module(&hir);
    let typeck = analyze_types(&hir, &resolution);
    let mir = lower_mir(&hir, &resolution);
    let borrowck = analyze_borrowck(&hir, &resolution, &typeck, &mir);

    borrowck.diagnostics().to_vec()
}

fn render_output(source: &str) -> String {
    let ast = parse_source(source).expect("source should parse");
    let hir = lower_hir(&ast);
    let resolution = resolve_module(&hir);
    let typeck = analyze_types(&hir, &resolution);
    let mir = lower_mir(&hir, &resolution);
    let borrowck = analyze_borrowck(&hir, &resolution, &typeck, &mir);
    render_result(&borrowck, &mir)
}

#[test]
fn reports_use_after_move_from_move_self_method() {
    let diagnostics = diagnostic_messages(
        r#"
struct User {
    name: String,
}

impl User {
    fn into_json(move self) -> String {
        return self.name
    }
}

fn main() -> String {
    let user = User { name: "ql" }
    user.into_json()
    return user.name
}
"#,
    );

    assert!(diagnostics.contains(&"local `user` was used after move".to_string()));
}

#[test]
fn reports_maybe_moved_after_branch_join() {
    let diagnostics = diagnostic_messages(
        r#"
struct User {
    name: String,
}

impl User {
    fn into_json(move self) -> String {
        return self.name
    }
}

fn main(flag: Bool) -> String {
    let user = User { name: "ql" }
    if flag {
        user.into_json()
    } else {
        ""
    }
    return user.name
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"local `user` may have been moved on another control-flow path".to_string())
    );
}

#[test]
fn reassigning_a_local_makes_it_available_again() {
    let diagnostics = diagnostic_messages(
        r#"
struct User {
    name: String,
}

impl User {
    fn into_json(move self) -> String {
        return self.name
    }
}

fn fresh_user() -> User {
    return User { name: "new" }
}

fn main() -> String {
    let user = User { name: "old" }
    user.into_json();
    user = fresh_user();
    return user.name
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn move_receivers_consume_after_argument_evaluation() {
    let diagnostics = diagnostic_messages(
        r#"
struct User {
    name: String,
}

impl User {
    fn rename(move self, to: String) -> User {
        return User { name: to }
    }
}

fn main() -> User {
    let user = User { name: "ql" }
    return user.rename(user.name)
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn move_closure_captures_consume_direct_locals() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let value = 1
    let capture = move () => value
    return value
}
"#,
    );

    assert!(diagnostics.contains(&"local `value` was used after move".to_string()));
}

#[test]
fn closure_captures_read_moved_direct_locals() {
    let diagnostics = diagnostic_messages(
        r#"
struct User {
    name: String,
}

impl User {
    fn into_json(move self) -> String {
        return self.name
    }
}

fn main() -> String {
    let user = User { name: "ql" }
    user.into_json();
    let inspect = () => user.name
    return ""
}
"#,
    );

    assert!(diagnostics.contains(&"local `user` was used after move".to_string()));
}

#[test]
fn move_closure_capture_diagnostics_anchor_to_the_captured_name() {
    let source = r#"
fn main() -> Int {
    let value = 1
    let capture = move () => value
    return value
}
"#;
    let diagnostics = borrowck_diagnostics(source);
    let diagnostic = diagnostics
        .iter()
        .find(|diagnostic| diagnostic.message == "local `value` was used after move")
        .expect("expected move-closure capture diagnostic");
    let capture_span = diagnostic
        .labels
        .iter()
        .find(|label| label.message.as_deref() == Some("captured here by `move` closure"))
        .expect("expected move-closure capture label")
        .span;
    let expected_start = source
        .find("move () => value")
        .expect("closure expression should exist")
        + "move () => ".len();

    assert_eq!(capture_span.start, expected_start);
    assert_eq!(capture_span.len(), "value".len());
}

#[test]
fn readonly_and_mutable_receivers_do_not_count_as_move() {
    let diagnostics = diagnostic_messages(
        r#"
struct Counter {
    value: Int,
}

impl Counter {
    fn read(self) -> Int {
        return self.value
    }

    fn bump(var self) -> Int {
        self.value = self.value + 1
        return self.value
    }
}

fn main() -> Int {
    let counter = Counter { value: 1 }
    counter.bump()
    return counter.read()
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn ambiguous_method_candidates_do_not_trigger_consumption() {
    let diagnostics = diagnostic_messages(
        r#"
struct User {
    name: String,
}

impl User {
    fn into_json(move self) -> String {
        return self.name
    }
}

extend User {
    fn into_json(move self) -> String {
        return self.name
    }
}

fn main() -> String {
    let user = User { name: "ql" }
    user.into_json();
    return user.name
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics for ambiguous method candidates, got {diagnostics:?}"
    );
}

#[test]
fn reports_deferred_cleanup_use_after_prior_cleanup_move() {
    let diagnostics = diagnostic_messages(
        r#"
struct User {
    name: String,
}

impl User {
    fn into_json(move self) -> String {
        return self.name
    }
}

fn main() -> String {
    let user = User { name: "ql" }
    defer user.name
    defer user.into_json()
    return ""
}
"#,
    );

    assert!(diagnostics.contains(&"local `user` was used after move".to_string()));
}

#[test]
fn reports_maybe_moved_from_conditional_cleanup() {
    let diagnostics = diagnostic_messages(
        r#"
struct User {
    name: String,
}

impl User {
    fn into_json(move self) -> String {
        return self.name
    }
}

fn main(flag: Bool) -> String {
    let user = User { name: "ql" }
    defer user.name
    defer if flag { user.into_json() } else { "" }
    return ""
}
"#,
    );

    assert!(
        diagnostics
            .contains(&"local `user` may have been moved on another control-flow path".to_string())
    );
}

#[test]
fn deferred_root_write_reinitializes_for_later_cleanup_reads() {
    let diagnostics = diagnostic_messages(
        r#"
struct User {
    name: String,
}

impl User {
    fn into_json(move self) -> String {
        return self.name
    }
}

fn fresh_user() -> User {
    return User { name: "new" }
}

fn main() -> String {
    let user = User { name: "old" }
    defer user.name
    defer {
        user = fresh_user();
        ""
    }
    defer user.into_json()
    return ""
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn renders_block_state_facts_for_debugging() {
    let rendered = render_output(
        r#"
struct User {
    name: String,
}

impl User {
    fn into_json(move self) -> String {
        return self.name
    }
}

fn main() -> String {
    let user = User { name: "ql" }
    user.into_json()
    return user.name
}
"#,
    );

    assert!(rendered.contains("ownership main"));
    assert!(rendered.contains("bb0 in=["));
    assert!(rendered.contains("consume(move self into_json)"));
}

#[test]
fn renders_cleanup_effects_for_debugging() {
    let rendered = render_output(
        r#"
struct User {
    name: String,
}

impl User {
    fn into_json(move self) -> String {
        return self.name
    }
}

fn main() -> String {
    let user = User { name: "ql" }
    defer user.name
    defer user.into_json()
    return ""
}
"#,
    );

    assert!(rendered.contains("consume(move self into_json)"));
    assert!(rendered.contains("read @"));
}

#[test]
fn renders_move_closure_capture_effects_for_debugging() {
    let rendered = render_output(
        r#"
fn main() -> Int {
    let value = 1
    let capture = move () => value
    return value
}
"#,
    );

    assert!(rendered.contains("consume(move closure capture)"));
}

#[test]
fn allows_dynamic_array_index_assignment_for_non_task_elements() {
    let diagnostics = diagnostic_messages(
        r#"
fn main(index: Int) -> Int {
    var values = [1, 2, 3]
    values[index] = 4
    return values[index]
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected dynamic non-task array assignment to avoid borrowck regressions, got {diagnostics:?}"
    );
}

#[test]
fn allows_nested_dynamic_array_index_assignment_for_non_task_elements() {
    let diagnostics = diagnostic_messages(
        r#"
fn main(row: Int, col: Int) -> Int {
    var matrix = [[1, 2, 3], [4, 5, 6]]
    matrix[row][col] = 9
    return matrix[row][col]
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected nested dynamic non-task array assignment to avoid borrowck regressions, got {diagnostics:?}"
    );
}

#[test]
fn renders_closure_escape_facts_for_debugging() {
    let rendered = render_output(
        r#"
fn apply(f: () -> Int) -> Int {
    return f()
}

fn make_adder(delta: Int) -> (Int) -> Int {
    let add = move (x) => x + delta
    return add
}

fn main() -> Int {
    let base = 1
    let first = move () => base
    let wrapped = () => first
    return apply(first)
}
"#,
    );

    assert!(rendered.contains("closures:"));
    assert!(rendered.contains("escapes=[return@"));
    assert!(rendered.contains("call-arg@"));
    assert!(rendered.contains("captured-by-cl"));
    assert!(rendered.contains("escapes=[local-only]"));
}

#[test]
fn renders_copy_like_escape_kinds_for_debugging() {
    let rendered = render_output(
        r#"
fn apply(f: () -> Int) -> Int {
    return f()
}

struct Wrap {
    f: () -> Int,
}

fn main() -> Int {
    let base = 1
    let w = Wrap { f: move () => base }
    let pair = (move () => base, 0)
    let values = [move () => base]
    go apply(move () => base)
    return base
}
"#,
    );

    assert!(rendered.contains("struct-field@"));
    assert!(rendered.contains("tuple-element@"));
    assert!(rendered.contains("array-element@"));
    assert!(rendered.contains("task-spawn@"));
}

#[test]
fn non_terminating_loops_keep_the_analysis_stable() {
    // A `loop` with no `break` lowers to a self-loop whose exit block is
    // unreachable. The fixpoint pass never visits that block, so the diagnostic
    // replay has no earlier exit state to compare against; it must still produce
    // diagnostics without panicking. The four shapes below cover the empty loop,
    // `continue`, `while true`, and a conditional `break`.
    for source in [
        r#"
fn main() -> Void {
    loop { }
}
"#,
        r#"
fn main() -> Void {
    loop { continue }
}
"#,
        r#"
fn main() -> Void {
    while true { }
}
"#,
        r#"
fn main(flag: Bool) -> Void {
    loop {
        if flag { break }
    }
}
"#,
    ] {
        assert!(diagnostic_messages(source).is_empty());
    }
}

#[test]
fn non_terminating_loop_still_reports_use_after_move() {
    let diagnostics = diagnostic_messages(
        r#"
struct User {
    name: String,
}

impl User {
    fn into_json(move self) -> String {
        return self.name
    }
}

fn main() -> String {
    let user = User { name: "ql" }
    loop {
        user.into_json()
        return user.name
    }
}
"#,
    );

    assert!(diagnostics.contains(&"local `user` was used after move".to_string()));
}
