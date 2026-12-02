mod support;

use support::{diagnostic_messages, rendered_diagnostics};

#[test]
fn a_diverging_body_satisfies_a_declared_return_type() {
    let source = r#"
extern "c" fn exit(code: Int) -> Never

fn fail(code: Int) -> Never {
    exit(code);
}

fn pick(value: Int) -> Int {
    if value > 0 {
        return value
    }
    fail(3)
}

fn main() -> Int {
    return pick(5)
}
"#;
    assert_eq!(diagnostic_messages(source), Vec::<String>::new());
}

#[test]
fn a_never_call_is_accepted_as_a_match_arm_value() {
    let source = r#"
extern "c" fn exit(code: Int) -> Never

fn halt(code: Int) -> Never {
    exit(code);
}

fn unwrap(value: Option) -> Int {
    return match value {
        Some(inner) => inner,
        None => halt(1),
    }
}
"#;
    assert_eq!(diagnostic_messages(source), Vec::<String>::new());
}

#[test]
fn an_unannotated_extern_call_still_reports_a_type_mismatch() {
    let source = r#"
extern "c" fn exit(code: Int)

fn fail(code: Int) -> Never {
    exit(code);
}
"#;
    let rendered = rendered_diagnostics(source);
    assert!(
        rendered.contains(
            "error: sample.ql:4:29: function body has type mismatch: expected `Never`, found `Void`"
        ),
        "{rendered}"
    );
}

#[test]
fn never_is_rejected_as_a_parameter_type() {
    let source = r#"
fn take(value: Never) -> Int {
    return 1
}
"#;
    let rendered = rendered_diagnostics(source);
    assert!(
        rendered.contains("error: sample.ql:2:16: `Never` cannot be used as a parameter type"),
        "{rendered}"
    );
    assert!(rendered.contains("`value` has type `Never`"), "{rendered}");
}

#[test]
fn never_is_rejected_as_a_field_type() {
    let source = r#"
struct Holder {
    value: Never,
}
"#;
    let rendered = rendered_diagnostics(source);
    assert!(
        rendered.contains("error: sample.ql:3:12: `Never` cannot be used as a field type"),
        "{rendered}"
    );
    assert!(rendered.contains("`value` has type `Never`"), "{rendered}");
}
