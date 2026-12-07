// Negative tests for the pattern-completeness work: or-pattern binding
// consistency, struct-pattern field totality, nested range rejection, and the
// positive case where or-pattern alternatives bind the same names.
mod support;

use support::diagnostic_messages;

const ENUM: &str = r#"
enum Pair {
    Left(Int),
    Right(Int),
}
"#;

const POINT: &str = r#"
struct Point {
    x: Int,
    y: Int,
}
"#;

#[test]
fn rejects_or_patterns_that_bind_different_names() {
    let diagnostics = diagnostic_messages(&format!(
        r#"{ENUM}
fn main(pair: Pair) -> Int {{
    return match pair {{
        Pair.Left(x) | Pair.Right(y) => x + y,
    }}
}}
"#
    ));
    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("or-pattern alternatives must bind the same names")),
        "expected a binding-consistency diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn accepts_or_patterns_that_bind_the_same_names() {
    let diagnostics = diagnostic_messages(&format!(
        r#"{ENUM}
fn main(pair: Pair) -> Int {{
    return match pair {{
        Pair.Left(x) | Pair.Right(x) => x,
    }}
}}
"#
    ));
    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn warns_when_a_struct_pattern_omits_fields_without_rest() {
    let diagnostics = diagnostic_messages(&format!(
        r#"{POINT}
fn main(point: Point) -> Int {{
    return match point {{
        Point {{ x }} => x,
        _ => 0,
    }}
}}
"#
    ));
    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("struct pattern is missing field")),
        "expected a missing-field diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn accepts_a_struct_pattern_that_lists_every_field_or_uses_rest() {
    let diagnostics = diagnostic_messages(&format!(
        r#"{POINT}
fn main(point: Point) -> Int {{
    let total = match point {{
        Point {{ x, y }} => x + y,
    }}
    let only_x = match point {{
        Point {{ x, .. }} => x,
    }}
    return total + only_x
}}
"#
    ));
    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn rejects_a_range_pattern_nested_inside_another_pattern() {
    let diagnostics = diagnostic_messages(
        r#"
fn main(value: (Int, Int)) -> Int {
    return match value {
        (0..10, _) => 1,
        _ => 0,
    }
}
"#,
    );
    assert!(
        diagnostics
            .iter()
            .any(|message| message.contains("range patterns are only supported at the top level")),
        "expected a nested-range diagnostic, got {diagnostics:?}"
    );
}
