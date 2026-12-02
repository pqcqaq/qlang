mod support;

use support::diagnostic_messages;

const ENUM_SOURCE: &str = r#"
enum Opt {
    Some(Int),
    None,
}
"#;

#[test]
fn accepts_lowercase_bindings_and_struct_destructuring() {
    let diagnostics = diagnostic_messages(
        r#"
struct Pair {
    left: Int,
    right: Int,
}

fn pair_value() -> Pair {
    return Pair { left: 20, right: 22 }
}

fn values() -> (Int, Int) {
    return (4, 6)
}

fn main() -> Int {
    let pair = pair_value()
    let Pair { left, right: current } = pair
    let (first, _) = values()
    var counter: Int = 0
    return left + current + first + counter
}
"#,
    );

    assert_eq!(diagnostics, Vec::<String>::new());
}

#[test]
fn rejects_an_uppercase_binding_that_names_a_constant() {
    let diagnostics = diagnostic_messages(
        r#"
const N: Int = 2

fn main() -> Int {
    let N: Int = 5
    return N
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec![
            "`let` accepts only an irrefutable pattern, but constant `N` can fail to match; the binding would be skipped instead. Move it into a `match`".to_string()
        ]
    );
}

#[test]
fn rejects_an_uppercase_mutable_binding_that_names_a_constant() {
    let diagnostics = diagnostic_messages(
        r#"
const N: Int = 2

fn main() -> Int {
    var N: Int = 5
    return N
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec![
            "`var` accepts only an irrefutable pattern, but constant `N` can fail to match; the binding would be skipped instead. Move it into a `match`".to_string()
        ]
    );
}

#[test]
fn rejects_an_enum_variant_pattern_in_a_let() {
    let diagnostics = diagnostic_messages(&format!(
        r#"{ENUM_SOURCE}
fn main() -> Int {{
    let opt = Opt.Some(3)
    let Opt.Some(value) = opt
    return value
}}
"#
    ));

    assert_eq!(
        diagnostics,
        vec![
            "`let` accepts only an irrefutable pattern, but enum variant pattern `Opt.Some` can fail to match; the binding would be skipped instead. Move it into a `match`".to_string()
        ]
    );
}

#[test]
fn rejects_a_unit_variant_pattern_in_a_let() {
    let diagnostics = diagnostic_messages(&format!(
        r#"{ENUM_SOURCE}
fn main() -> Int {{
    let opt = Opt.Some(3)
    let Opt.None = opt
    return 0
}}
"#
    ));

    assert_eq!(
        diagnostics,
        vec![
            "`let` accepts only an irrefutable pattern, but enum variant `Opt.None` can fail to match; the binding would be skipped instead. Move it into a `match`".to_string()
        ]
    );
}

#[test]
fn rejects_a_literal_pattern_in_a_let() {
    let diagnostics = diagnostic_messages(
        r#"
fn main() -> Int {
    let 1 = 1
    return 0
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec![
            "`let` accepts only an irrefutable pattern, but an integer literal can fail to match; the binding would be skipped instead. Move it into a `match`".to_string()
        ]
    );
}

#[test]
fn keeps_the_single_pattern_syntax_diagnostic_for_a_rejected_root() {
    let diagnostics = diagnostic_messages(
        r#"
struct Point {
    x: Int,
}

fn main(point: Point) -> Int {
    let Point = point
    return 0
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec!["path pattern syntax is not supported for `Point`".to_string()]
    );
}
