mod support;

use support::diagnostic_messages;

/// A generic receiver whose members the bare single-file analysis cannot type
/// (no `use` is resolved, so the receiver is not a `Ty::Item`).
const GENERIC_RECEIVER: &str = r#"
fn probe[T](v: T, index: Int) -> Int {
    let place: *mut Int = unsafe { v.store + index }
    return 0
}
"#;

#[test]
fn an_unknown_numeric_operand_does_not_borrow_the_other_operand_type() {
    assert_eq!(diagnostic_messages(GENERIC_RECEIVER), Vec::<String>::new(),);
}

#[test]
fn an_unknown_numeric_operand_still_accepts_a_concrete_annotation() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let value: Int = unknown_total + 1
    return value
}
"#,
    );

    assert_eq!(diagnostics, Vec::<String>::new());
}
