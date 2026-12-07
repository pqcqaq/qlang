//! Second editor-surface round: Task handle intrinsics beyond `join`, the M4.2b
//! operator protocol surface, and named/default arguments at the call site.

mod support;

use ql_analysis::SymbolKind;
use support::{analyzed, nth_offset, nth_span};

const TASK_HANDLE: &str = r#"
package app.demo

fn work(value: Int) -> Int {
    value + 1
}

fn main() -> Int {
    let handle = go work(1)
    let ready = handle.try_join()
    scope {
        handle.cancel()
    }
    handle.join()
}
"#;

const OPERATOR_PROTOCOL_SURFACE: &str = r#"
package app.demo

struct Scalar {
    value: Int,
}

impl Scalar {
    fn op_add(self, other: Scalar) -> Scalar {
        Scalar { value: self.value + other.value }
    }

    fn op_sub(self, other: Scalar) -> Scalar {
        Scalar { value: self.value - other.value }
    }

    fn op_mul(self, other: Scalar) -> Scalar {
        Scalar { value: self.value * other.value }
    }

    fn op_div(self, other: Scalar) -> Scalar {
        Scalar { value: self.value / other.value }
    }

    fn op_rem(self, other: Scalar) -> Scalar {
        Scalar { value: self.value % other.value }
    }

    fn op_lt(self, other: Scalar) -> Bool {
        self.value < other.value
    }

    fn op_le(self, other: Scalar) -> Bool {
        self.value <= other.value
    }

    fn op_gt(self, other: Scalar) -> Bool {
        self.value > other.value
    }

    fn op_ge(self, other: Scalar) -> Bool {
        self.value >= other.value
    }
}

fn main() -> Int {
    let first = Scalar { value: 1 }
    let second = Scalar { value: 2 }
    let total = first + second
    let ordered = first < second
    let explicit = first.op_add(second)
    if ordered {
        return total.value + explicit.value
    }
    return 0
}
"#;

const NAMED_DEFAULT_ARGS: &str = r#"
package app.demo

fn scale(value: Int, factor: Int = 2) -> Int {
    value * factor
}

fn main() -> Int {
    scale(3, factor: 4)
}
"#;

#[test]
fn hovers_task_try_join_intrinsic() {
    let analysis = analyzed(TASK_HANDLE);
    let offset = nth_offset(TASK_HANDLE, "try_join()", 1);

    let hover = analysis
        .hover_at(offset)
        .expect("try_join should hover on a task handle");
    assert_eq!(hover.kind, SymbolKind::Method);
    assert_eq!(hover.name, "try_join");
    assert_eq!(
        hover.detail, "fn try_join(self) -> Option[Int]",
        "{hover:?}"
    );
    assert_eq!(hover.definition_span, None);
}

#[test]
fn hovers_task_cancel_intrinsic() {
    let analysis = analyzed(TASK_HANDLE);
    let offset = nth_offset(TASK_HANDLE, "cancel()", 1);

    let hover = analysis
        .hover_at(offset)
        .expect("cancel should hover on a task handle");
    assert_eq!(hover.kind, SymbolKind::Method);
    assert_eq!(hover.name, "cancel");
    assert_eq!(hover.detail, "fn cancel(self) -> Void", "{hover:?}");
    assert_eq!(hover.definition_span, None);
}

#[test]
fn completes_try_join_and_cancel_with_their_signatures() {
    let analysis = analyzed(TASK_HANDLE);
    let offset = nth_offset(TASK_HANDLE, "try_join()", 1);

    let completions = analysis
        .completions_at(offset)
        .expect("task handle should complete members");
    let try_join = completions
        .iter()
        .find(|item| item.label == "try_join")
        .expect("try_join should complete");
    assert_eq!(try_join.kind, SymbolKind::Method);
    assert_eq!(
        try_join.detail, "fn try_join(self) -> Option[Int]",
        "{try_join:?}"
    );
    let cancel = completions
        .iter()
        .find(|item| item.label == "cancel")
        .expect("cancel should complete");
    assert_eq!(cancel.kind, SymbolKind::Method);
    assert_eq!(cancel.detail, "fn cancel(self) -> Void", "{cancel:?}");
}

#[test]
fn hovers_task_handle_intrinsic_inside_a_scope_block() {
    let analysis = analyzed(TASK_HANDLE);
    let offset = nth_offset(TASK_HANDLE, "cancel()", 1);

    let hover = analysis
        .hover_at(offset)
        .expect("task handle call inside a scope block should hover");
    assert_eq!(hover.kind, SymbolKind::Method);
    assert_eq!(hover.name, "cancel");
    assert_eq!(hover.detail, "fn cancel(self) -> Void", "{hover:?}");
}

#[test]
fn completes_all_operator_protocol_methods() {
    let analysis = analyzed(OPERATOR_PROTOCOL_SURFACE);
    let offset = nth_offset(OPERATOR_PROTOCOL_SURFACE, "first.op_add", 1) + "first.".len();

    let completions = analysis
        .completions_at(offset)
        .expect("operator receiver should complete members");
    let labels = completions
        .iter()
        .map(|item| item.label.as_str())
        .collect::<Vec<_>>();
    for method in [
        "op_add", "op_sub", "op_mul", "op_div", "op_rem", "op_lt", "op_le", "op_gt", "op_ge",
    ] {
        assert!(labels.contains(&method), "{labels:?}");
    }
    let op_le = completions
        .iter()
        .find(|item| item.label == "op_le")
        .expect("op_le should complete");
    assert_eq!(op_le.kind, SymbolKind::Method);
    assert_eq!(op_le.detail, "fn op_le(self, other: Scalar) -> Bool");
}

#[test]
fn hover_on_a_binary_operand_reports_the_protocol_struct() {
    let analysis = analyzed(OPERATOR_PROTOCOL_SURFACE);
    let offset = nth_offset(OPERATOR_PROTOCOL_SURFACE, "first + second", 1);

    let hover = analysis
        .hover_at(offset)
        .expect("left operand of a binary operator should hover");
    assert_eq!(hover.name, "first");
    assert_eq!(hover.kind, SymbolKind::Local);
}

#[test]
fn hovers_the_operator_protocol_method_at_its_explicit_call_site() {
    // HIR 的 `Binary` 只保留 `BinaryOp` 枚举、没有运算符 token span，所以 `first + second`
    // 里的 `+` 无法定位到符号；这里给邻近覆盖：显式方法调用形式 `first.op_add(second)` 的
    // 调用点必须解析到 impl 里的 `op_add`。
    let analysis = analyzed(OPERATOR_PROTOCOL_SURFACE);
    let offset = nth_offset(OPERATOR_PROTOCOL_SURFACE, "op_add", 2);

    let hover = analysis
        .hover_at(offset)
        .expect("explicit op_add call should hover");
    assert_eq!(hover.kind, SymbolKind::Method);
    assert_eq!(hover.name, "op_add");
    assert_eq!(
        hover.definition_span,
        Some(nth_span(OPERATOR_PROTOCOL_SURFACE, "op_add", 1)),
    );
}

#[test]
fn hovers_the_defaulted_parameter_at_a_named_argument_call_site() {
    let analysis = analyzed(NAMED_DEFAULT_ARGS);
    let offset = nth_offset(NAMED_DEFAULT_ARGS, "factor: 4", 1);

    let hover = analysis
        .hover_at(offset)
        .expect("named argument label should hover");
    assert_eq!(hover.kind, SymbolKind::Parameter);
    assert_eq!(hover.detail, "param factor: Int = 2", "{hover:?}");
}
