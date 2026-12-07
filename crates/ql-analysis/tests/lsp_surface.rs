//! Editor-surface coverage for members that resolve through impls, trait
//! defaults, task handles and contextual concurrency syntax.

mod support;

use ql_analysis::SymbolKind;
use support::{analyzed, nth_offset, nth_span};

const DEFAULT_PARAMETER: &str = r#"
package app.demo

fn scale(value: Int, factor: Int = 2) -> Int {
    value * factor
}

fn main() -> Int {
    scale(3, factor: 4)
}
"#;

const TRAIT_DEFAULT: &str = r#"
package app.demo

trait Named {
    fn name(self) -> Int

    fn loud(self) -> Int {
        self.name() + 1
    }
}

struct Value {
    n: Int,
}

impl Named for Value {
    fn name(self) -> Int {
        self.n
    }
}

fn main() -> Int {
    let value = Value { n: 1 }
    value.loud()
}
"#;

const CONCURRENCY: &str = r#"
package app.demo

fn work(value: Int) -> Int {
    value + 1
}

fn main() -> Int {
    let handle = go work(1)
    scope {
        let inner = work(2)
        inner
    }
    handle.join()
}
"#;

const IMPL_BLOCK: &str = r#"
package app.demo

struct Point {
    x: Int,
}

impl Point {
    fn origin() -> Point {
        Point { x: 0 }
    }

    fn reveal(self) -> Int {
        self.x
    }
}
"#;

#[test]
fn hovers_a_named_argument_label_as_its_parameter() {
    let analysis = analyzed(DEFAULT_PARAMETER);
    let offset = nth_offset(DEFAULT_PARAMETER, "factor: 4", 1);

    let hover = analysis
        .hover_at(offset)
        .expect("named argument label should hover");
    assert_eq!(hover.kind, SymbolKind::Parameter);
    assert_eq!(hover.name, "factor");
    assert!(hover.detail.contains("factor: Int"), "{hover:?}");
    assert_eq!(
        hover.definition_span,
        Some(nth_span(DEFAULT_PARAMETER, "factor", 1)),
    );
}

#[test]
fn hovers_a_default_parameter_with_its_default_value() {
    let analysis = analyzed(DEFAULT_PARAMETER);
    let offset = nth_offset(DEFAULT_PARAMETER, "factor", 1);

    let hover = analysis
        .hover_at(offset)
        .expect("default parameter should hover");
    assert_eq!(hover.kind, SymbolKind::Parameter);
    assert_eq!(hover.detail, "param factor: Int = 2", "{hover:?}");
}

#[test]
fn hovers_parameters_through_a_go_call() {
    let analysis = analyzed(CONCURRENCY);
    let offset = nth_offset(CONCURRENCY, "work(1)", 1);

    let hover = analysis
        .hover_at(offset)
        .expect("call inside a go expression should hover");
    assert_eq!(hover.kind, SymbolKind::Function);
    assert_eq!(hover.name, "work");
    assert_eq!(
        hover.definition_span,
        Some(nth_span(CONCURRENCY, "work", 1)),
    );
}

#[test]
fn hovers_locals_inside_a_scope_block() {
    let analysis = analyzed(CONCURRENCY);
    let offset = nth_offset(CONCURRENCY, "inner", 2);

    let hover = analysis
        .hover_at(offset)
        .expect("local inside a scope block should hover");
    assert_eq!(hover.kind, SymbolKind::Local);
    assert_eq!(hover.name, "inner");
}

#[test]
fn completes_parameters_inside_a_scope_block() {
    let analysis = analyzed(CONCURRENCY);
    let offset = nth_offset(CONCURRENCY, "inner", 2);

    let completions = analysis
        .completions_at(offset)
        .expect("scope block should have a completion site");
    assert!(
        completions
            .iter()
            .any(|item| item.label == "inner" && item.kind == SymbolKind::Local),
        "{completions:?}"
    );
}

#[test]
fn completes_trait_default_methods_on_an_implemented_type() {
    let analysis = analyzed(TRAIT_DEFAULT);
    let offset = nth_offset(TRAIT_DEFAULT, "loud()", 1);

    let completions = analysis
        .completions_at(offset)
        .expect("member completion should be available");
    let named = completions
        .iter()
        .find(|item| item.label == "loud")
        .expect("trait default method should complete");
    assert_eq!(named.kind, SymbolKind::Method);
    assert!(named.detail.contains("fn loud(self) -> Int"), "{named:?}");
}

#[test]
fn hovers_a_trait_default_method_call() {
    let analysis = analyzed(TRAIT_DEFAULT);
    let offset = nth_offset(TRAIT_DEFAULT, "loud()", 1);

    let hover = analysis
        .hover_at(offset)
        .expect("trait default method call should hover");
    assert_eq!(hover.kind, SymbolKind::Method);
    assert_eq!(hover.name, "loud");
    assert_eq!(
        hover.definition_span,
        Some(nth_span(TRAIT_DEFAULT, "loud", 1)),
    );
}

#[test]
fn goto_definition_of_a_trait_default_method_lands_on_the_trait() {
    let analysis = analyzed(TRAIT_DEFAULT);
    let offset = nth_offset(TRAIT_DEFAULT, "loud()", 1);

    let target = analysis
        .definition_at(offset)
        .expect("trait default method should have a definition");
    assert_eq!(target.kind, SymbolKind::Method);
    assert_eq!(target.name, "loud");
    assert_eq!(target.span, nth_span(TRAIT_DEFAULT, "loud", 1));
}

#[test]
fn completes_task_handle_intrinsic_methods() {
    let analysis = analyzed(CONCURRENCY);
    let offset = nth_offset(CONCURRENCY, "join()", 1);

    let completions = analysis
        .completions_at(offset)
        .expect("task handle should complete members");
    let labels = completions
        .iter()
        .map(|item| item.label.as_str())
        .collect::<Vec<_>>();
    for method in ["join", "try_join", "cancel"] {
        assert!(labels.contains(&method), "{labels:?}");
    }
    let join = completions
        .iter()
        .find(|item| item.label == "join")
        .expect("join should complete");
    assert_eq!(join.kind, SymbolKind::Method);
    assert_eq!(join.detail, "fn join(self) -> Int", "{join:?}");
}

#[test]
fn hovers_a_task_handle_intrinsic_method() {
    let analysis = analyzed(CONCURRENCY);
    let offset = nth_offset(CONCURRENCY, "join()", 1);

    let hover = analysis
        .hover_at(offset)
        .expect("join should hover on a task handle");
    assert_eq!(hover.kind, SymbolKind::Method);
    assert_eq!(hover.name, "join");
    assert_eq!(hover.detail, "fn join(self) -> Int", "{hover:?}");
    assert_eq!(hover.definition_span, None);
}

#[test]
fn document_symbols_surface_impl_and_trait_default_methods() {
    let impl_analysis = analyzed(IMPL_BLOCK);
    let symbols = impl_analysis.document_symbols();
    let names = symbols
        .iter()
        .map(|symbol| (symbol.kind, symbol.name.as_str()))
        .collect::<Vec<_>>();
    for method in ["origin", "reveal"] {
        assert!(names.contains(&(SymbolKind::Method, method)), "{names:?}");
    }

    let trait_analysis = analyzed(TRAIT_DEFAULT);
    let symbols = trait_analysis.document_symbols();
    let default = symbols
        .iter()
        .find(|symbol| symbol.kind == SymbolKind::Method && symbol.name == "loud")
        .expect("trait default method should be a document symbol");
    assert!(
        default.detail.contains("fn loud(self) -> Int"),
        "{default:?}"
    );
}

const OPERATOR_PROTOCOL: &str = r#"
package app.demo

struct Pair {
    left: Int,
    right: Int,
}

impl Pair {
    fn op_add(self, other: Pair) -> Pair {
        Pair {
            left: self.left + other.left,
            right: self.right + other.right,
        }
    }
}

fn main() -> Int {
    let first = Pair { left: 1, right: 2 }
    let second = Pair { left: 3, right: 4 }
    let total = first + second
    let sum = first.op_add(second)
    total.left + sum.left
}
"#;

const GENERIC_IMPL: &str = r#"
package app.demo

struct Box[T] {
    value: T,
}

impl[T] Box[T] {
    fn get(self) -> T {
        self.value
    }
}

fn main() -> Int {
    let boxed: Box[Int] = Box { value: 7 }
    boxed.get()
}
"#;

#[test]
fn completes_and_hovers_operator_protocol_methods() {
    let analysis = analyzed(OPERATOR_PROTOCOL);
    let call = nth_offset(OPERATOR_PROTOCOL, "first.op_add", 1) + "first.".len();

    let completions = analysis
        .completions_at(call)
        .expect("operator receiver should complete members");
    let op_add = completions
        .iter()
        .find(|item| item.label == "op_add")
        .expect("op_add should complete like a normal method");
    assert_eq!(op_add.kind, SymbolKind::Method);
    assert_eq!(
        op_add.detail, "fn op_add(self, other: Pair) -> Pair",
        "{op_add:?}"
    );

    let analysis = analyzed(OPERATOR_PROTOCOL);
    let hover = analysis
        .hover_at(nth_offset(OPERATOR_PROTOCOL, "op_add", 1))
        .expect("operator protocol method should hover");
    assert_eq!(hover.kind, SymbolKind::Method);
    assert_eq!(hover.name, "op_add");
    assert_eq!(
        hover.definition_span,
        Some(nth_span(OPERATOR_PROTOCOL, "op_add", 1)),
    );
}

#[test]
fn resolves_methods_through_a_generic_impl_instantiation() {
    let analysis = analyzed(GENERIC_IMPL);
    let call = nth_offset(GENERIC_IMPL, "get()", 1);

    let hover = analysis
        .hover_at(call)
        .expect("generic impl method should hover on an instantiated receiver");
    assert_eq!(hover.kind, SymbolKind::Method);
    assert_eq!(hover.name, "get");
    assert_eq!(hover.detail, "fn get(self) -> T", "{hover:?}");
    assert_eq!(
        hover.definition_span,
        Some(nth_span(GENERIC_IMPL, "get", 1)),
    );
}
