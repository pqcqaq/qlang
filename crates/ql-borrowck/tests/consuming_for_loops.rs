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

// --- M6c2b: projected iterables -------------------------------------------------
//
// `for item in holder.items` used to fall back to the copy path, which copied
// each element into the loop item while the container still destroyed its own
// copy at scope exit (double drop). Lowering now moves the projected value into
// a loop temporary first, so the container hands ownership over exactly like a
// `let` field move. A borrowed receiver cannot hand any part of the value away
// (the caller still owns and destroys the whole), so those loops are rejected by
// the borrow-family rule (G18) instead of becoming a runtime double free.

#[test]
fn rejects_a_projected_field_loop_over_a_borrowed_receiver() {
    let source = format!(
        "{OWNING_LEAF}

struct Holder {{
    items: [Leaf; 2],
}}

impl Holder {{
    fn scan(&self) -> Int {{
        var seen: Int = 0
        for item in self.items {{
            seen = seen + item.stamp
        }}
        return seen
    }}
}}

fn main() -> Int {{
    let holder: Holder = Holder {{ items: [Leaf {{ stamp: 1 }}, Leaf {{ stamp: 2 }}] }}
    return holder.scan()
}}
"
    );

    let messages = diagnostic_messages(&source);
    assert!(
        messages.iter().any(|message| message
            == "cannot move out of field `items` of `self` in a `&self` method because the receiver is a borrowed reference of the caller's value, which the caller still owns and destroys"),
        "expected a field-move rejection for the projected iterable, got {messages:?}"
    );
}

#[test]
fn rejects_a_projected_tuple_slot_loop_over_a_borrowed_receiver() {
    let source = format!(
        "{OWNING_LEAF}

struct Holder {{
    pair: (Leaf, Leaf),
}}

impl Holder {{
    fn scan(&self) -> Int {{
        var seen: Int = 0
        for item in self.pair {{
            seen = seen + item.stamp
        }}
        return seen
    }}
}}

fn main() -> Int {{
    let holder: Holder = Holder {{ pair: (Leaf {{ stamp: 1 }}, Leaf {{ stamp: 2 }}) }}
    return holder.scan()
}}
"
    );

    let messages = diagnostic_messages(&source);
    assert!(
        messages.iter().any(|message| message
            == "cannot move out of field `pair` of `self` in a `&self` method because the receiver is a borrowed reference of the caller's value, which the caller still owns and destroys"),
        "expected a field-move rejection for the tuple projection, got {messages:?}"
    );
}

#[test]
fn rejects_a_nested_projected_field_loop_over_a_borrowed_receiver() {
    let source = format!(
        "{OWNING_LEAF}

struct Inner {{
    items: [Leaf; 2],
}}

struct Outer {{
    inner: Inner,
}}

impl Outer {{
    fn scan(&self) -> Int {{
        var seen: Int = 0
        for item in self.inner.items {{
            seen = seen + item.stamp
        }}
        return seen
    }}
}}

fn main() -> Int {{
    let outer: Outer = Outer {{ inner: Inner {{ items: [Leaf {{ stamp: 1 }}, Leaf {{ stamp: 2 }}] }} }}
    return outer.scan()
}}
"
    );

    let messages = diagnostic_messages(&source);
    assert!(
        messages.iter().any(|message| message
            == "cannot move out of field `inner` of `self` in a `&self` method because the receiver is a borrowed reference of the caller's value, which the caller still owns and destroys"),
        "expected a field-move rejection for the nested projection, got {messages:?}"
    );
}

#[test]
fn rejects_a_projected_field_loop_out_of_a_type_that_declares_drop() {
    let source = format!(
        "{OWNING_LEAF}

struct Holder {{
    items: [Leaf; 2],
    tag: Int,
}}

impl Drop for Holder {{
    fn drop(move self) -> Void {{
        let ignored: Int = self.tag
        return
    }}
}}

fn main() -> Int {{
    let holder: Holder = Holder {{ items: [Leaf {{ stamp: 1 }}, Leaf {{ stamp: 2 }}], tag: 7 }}
    var seen: Int = 0
    for item in holder.items {{
        seen = seen + item.stamp
    }}
    return seen
}}
"
    );

    let messages = diagnostic_messages(&source);
    assert!(
        messages.iter().any(|message| message
            == "cannot move out of field `items` of `holder` because type `Holder` implements `Drop`"),
        "expected a field-move rejection for the owning container, got {messages:?}"
    );
}

#[test]
fn accepts_a_projected_field_loop_over_an_owned_local() {
    let source = format!(
        "{OWNING_LEAF}

struct Holder {{
    items: [Leaf; 2],
}}

struct Inner {{
    items: [Leaf; 2],
}}

struct Outer {{
    inner: Inner,
}}

struct Pair {{
    pair: (Leaf, Leaf),
}}

fn scan(holder: Holder) -> Int {{
    var seen: Int = 0
    for item in holder.items {{
        seen = seen + item.stamp
    }}
    return seen
}}

fn main() -> Int {{
    let holder: Holder = Holder {{ items: [Leaf {{ stamp: 1 }}, Leaf {{ stamp: 2 }}] }}
    var seen: Int = 0
    for item in holder.items {{
        seen = seen + item.stamp
    }}
    let outer: Outer = Outer {{ inner: Inner {{ items: [Leaf {{ stamp: 3 }}, Leaf {{ stamp: 4 }}] }} }}
    for item in outer.inner.items {{
        seen = seen + item.stamp
    }}
    let pair: Pair = Pair {{ pair: (Leaf {{ stamp: 5 }}, Leaf {{ stamp: 6 }}) }}
    for item in pair.pair {{
        seen = seen + item.stamp
    }}
    seen = seen + scan(Holder {{ items: [Leaf {{ stamp: 7 }}, Leaf {{ stamp: 8 }}] }})
    return seen
}}
"
    );

    let messages = diagnostic_messages(&source);
    assert!(
        messages.is_empty(),
        "owned projected iterables stay accepted, got {messages:?}"
    );
}

#[test]
fn rejects_a_projected_field_loop_over_a_move_self_receiver() {
    let source = format!(
        "{OWNING_LEAF}

struct Holder {{
    items: [Leaf; 2],
}}

impl Holder {{
    fn take(move self) -> Int {{
        var seen: Int = 0
        for item in self.items {{
            seen = seen + item.stamp
        }}
        return seen
    }}
}}

fn main() -> Int {{
    let holder: Holder = Holder {{ items: [Leaf {{ stamp: 1 }}, Leaf {{ stamp: 2 }}] }}
    return holder.take()
}}
"
    );

    let messages = diagnostic_messages(&source);
    assert!(
        messages.iter().any(|message| message
            .contains("cannot move out of field `items` of `self` because type `Holder` owns a value of type `[Leaf; 2]`")),
        "M6b2 keeps move-self field moves conservative, got {messages:?}"
    );
}
