mod support;

use support::{diagnostic_messages, rendered_diagnostics};

/// A struct the bridge copied out of another package's interface. Writing the
/// declaration as `extern struct` is exactly what the dependency bridge emits,
/// so these tests exercise the same shape a consumer of a package sees.
const FOREIGN_HANDLE: &str = r#"
extern struct Handle {
    opaque raw: *mut U8,
}
"#;

fn source(declaration: &str, body: &str) -> String {
    format!("{declaration}\n{body}")
}

#[test]
fn a_private_field_of_a_foreign_struct_is_not_readable() {
    let diagnostics = diagnostic_messages(&source(
        FOREIGN_HANDLE,
        r#"
fn main() -> Int {
    let handle: Handle = Handle { raw: none }
    let raw: *mut U8 = handle.raw
    return 0
}
"#,
    ));

    assert!(
        diagnostics.iter().any(
            |message| message == "field `raw` is private to the package that declares `Handle`"
        ),
        "expected a private-field read diagnostic, found {diagnostics:?}"
    );
}

#[test]
fn a_private_field_is_not_constructible_from_a_literal() {
    let diagnostics = diagnostic_messages(&source(
        FOREIGN_HANDLE,
        r#"
fn main() -> Int {
    let handle: Handle = Handle { raw: none }
    return 0
}
"#,
    ));

    assert!(
        diagnostics
            .iter()
            .any(|message| message
                == "cannot construct `Handle` outside the package that declares it: field `raw` is private"),
        "expected a private-field construction diagnostic, found {diagnostics:?}"
    );
}

#[test]
fn a_private_field_is_also_reported_when_the_literal_writes_it() {
    let diagnostics = diagnostic_messages(&source(
        FOREIGN_HANDLE,
        r#"
fn main() -> Int {
    let handle: Handle = Handle { raw: none }
    return 0
}
"#,
    ));

    assert!(
        diagnostics
            .iter()
            .filter(|message| message.contains("private"))
            .count()
            >= 1,
        "expected the literal to be rejected, found {diagnostics:?}"
    );
}

#[test]
fn a_public_field_of_a_foreign_struct_stays_readable_and_constructible() {
    let diagnostics = diagnostic_messages(&source(
        r#"
extern struct Pair {
    left: Int,
    right: Int,
}
"#,
        r#"
fn main() -> Int {
    let pair: Pair = Pair { left: 1, right: 2 }
    return pair.left
}
"#,
    ));

    assert_eq!(diagnostics, Vec::<String>::new());
}

#[test]
fn the_declaring_package_keeps_its_own_fields_reachable() {
    let diagnostics = diagnostic_messages(&source(
        r#"
struct Handle {
    raw: *mut U8,
}
"#,
        r#"
fn main() -> Int {
    let handle: Handle = Handle { raw: none }
    let raw: *mut U8 = handle.raw
    return 0
}
"#,
    ));

    assert_eq!(diagnostics, Vec::<String>::new());
}

#[test]
fn a_private_field_read_points_at_the_member_access() {
    let rendered = rendered_diagnostics(&source(
        FOREIGN_HANDLE,
        r#"
fn main() -> Int {
    let handle: Handle = Handle { raw: none }
    let raw: *mut U8 = handle.raw
    return 0
}
"#,
    ));

    assert!(
        rendered.contains("field `raw` is private to the package that declares `Handle`"),
        "expected the rendered diagnostic, found:\n{rendered}"
    );
    assert!(
        rendered.contains("member access here"),
        "expected the member-access label, found:\n{rendered}"
    );
}

#[test]
fn a_field_written_without_pub_inside_an_extern_struct_stays_private_after_siblings() {
    // Two private fields: the literal must report the missing-field shape for
    // the field the consumer did not mention, so `raw` and `length` both
    // guard the invariant rather than only the one the consumer named.
    let diagnostics = diagnostic_messages(&source(
        r#"
extern struct Buffer {
    opaque raw: *mut U8,
    opaque length: Int,
    capacity: Int,
}
"#,
        r#"
fn main() -> Int {
    let buffer: Buffer = Buffer { capacity: 1 }
    return 0
}
"#,
    ));

    assert!(
        diagnostics.iter().any(|message| message.contains("`raw`")),
        "expected a diagnostic naming `raw`, found {diagnostics:?}"
    );
    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("`length`")),
        "expected a diagnostic naming `length`, found {diagnostics:?}"
    );
}
