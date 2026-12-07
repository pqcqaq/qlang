//! M6c2a: `for` loops over owning arrays/tuples consume the iterable, so the
//! iterable is moved for the whole loop. These cases pin the diagnostics that
//! make the new semantics safe: writing the iterable inside the body and using
//! it again after the loop are rejected instead of silently double-dropping.

use ql_borrowck::{analyze_module as analyze_borrowck, render_result};
use ql_diagnostics::Diagnostic;
use ql_hir::lower_module as lower_hir;
use ql_mir::lower_module as lower_mir;
use ql_parser::parse_source;
use ql_resolve::resolve_module;
use ql_typeck::analyze_module as analyze_types;

fn diagnostic_messages(source: &str) -> Vec<String> {
    borrowck_diagnostics(source)
        .iter()
        .map(|diagnostic| diagnostic.message.clone())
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

const OWNING_LEAF: &str = r#"
struct Leaf {
    stamp: Int,
}

impl Drop for Leaf {
    fn drop(move self) -> Void {
        let ignored: Int = self.stamp
        return
    }
}
"#;

#[test]
fn rejects_writing_the_iterated_array_inside_the_loop_body() {
    let source = format!(
        "{OWNING_LEAF}

fn main() -> Int {{
    let items: [Leaf; 2] = [Leaf {{ stamp: 1 }}, Leaf {{ stamp: 2 }}]
    for item in items {{
        items[0] = Leaf {{ stamp: 9 }}
    }}
    return 0
}}
"
    );

    let messages = diagnostic_messages(&source);
    assert!(
        messages.iter().any(|message| message
            .contains("cannot be modified while it is being iterated by a `for` loop")),
        "expected a write-to-iterable diagnostic, got {messages:?}"
    );
}

#[test]
fn rejects_reusing_the_array_after_a_consuming_loop() {
    let source = format!(
        "{OWNING_LEAF}

fn main() -> Int {{
    let items: [Leaf; 2] = [Leaf {{ stamp: 1 }}, Leaf {{ stamp: 2 }}]
    for item in items {{
        let _ = item.stamp
    }}
    let again: [Leaf; 2] = items
    return again[0].stamp
}}
"
    );

    let messages = diagnostic_messages(&source);
    assert!(
        messages
            .iter()
            .any(|message| message == "local `items` was used after move"),
        "expected a use-after-move diagnostic, got {messages:?}"
    );
}

#[test]
fn rejects_a_second_consuming_loop_over_the_same_array() {
    let source = format!(
        "{OWNING_LEAF}

fn main() -> Int {{
    let items: [Leaf; 2] = [Leaf {{ stamp: 1 }}, Leaf {{ stamp: 2 }}]
    for item in items {{
        let _ = item.stamp
    }}
    for item in items {{
        let _ = item.stamp
    }}
    return 0
}}
"
    );

    let messages = diagnostic_messages(&source);
    assert!(
        messages
            .iter()
            .any(|message| message == "local `items` was used after move"),
        "expected the second loop to be rejected, got {messages:?}"
    );
}

#[test]
fn keeps_copy_element_loops_writable_and_reusable() {
    let source = r#"
fn main() -> Int {
    let values: [Int; 2] = [1, 2]
    for value in values {
        values[0] = value
    }
    let again: [Int; 2] = values
    return again[0]
}
"#;

    let messages = diagnostic_messages(source);
    assert!(
        messages.is_empty(),
        "copy arrays must stay usable, got {messages:?}"
    );
    let ast = parse_source(source).expect("source should parse");
    let hir = lower_hir(&ast);
    let resolution = resolve_module(&hir);
    let typeck = analyze_types(&hir, &resolution);
    let mir = lower_mir(&hir, &resolution);
    let borrowck = analyze_borrowck(&hir, &resolution, &typeck, &mir);
    let _ = render_result(&borrowck, &mir);
}
