use super::*;

use crate::literals::check_integer_literals;

fn integer_literal_diagnostics(source: &str) -> Vec<String> {
    let ast = ql_parser::parse_source(source).expect("source should parse");
    let hir = ql_hir::lower_module(&ast);
    check_integer_literals(&hir)
        .into_iter()
        .map(|diagnostic| diagnostic.message)
        .collect()
}

#[test]
fn emits_the_full_unsigned_64_bit_range_as_decimal_constants() {
    let rendered = emit(
        r#"
fn main() -> Int {
let value: U64 = 18446744073709551615
let hex: U64 = 0xFFFFFFFFFFFFFFFF
return 0
}
"#,
    );

    // LLVM only accepts decimal integer constants, so the written hex form has to be folded.
    assert!(rendered.contains("18446744073709551615"));
    assert!(!rendered.contains("0xFFFFFFFFFFFFFFFF"));
}

#[test]
fn emits_the_i64_minimum_as_a_negated_magnitude() {
    let rendered = emit(
        r#"
fn main() -> Int {
let value: I64 = -9223372036854775808
return 0
}
"#,
    );

    assert!(!rendered.contains("0x"));
    assert!(rendered.contains("9223372036854775808"));
}

#[test]
fn rejects_integer_literals_no_integer_type_can_hold() {
    let diagnostics = integer_literal_diagnostics(
        r#"
fn main() -> Int {
let value = 18446744073709551616
return 0
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec!["integer literal `18446744073709551616` does not fit any integer type".to_string()]
    );
}

#[test]
fn rejects_integer_pattern_literals_no_integer_type_can_hold() {
    let diagnostics = integer_literal_diagnostics(
        r#"
fn main() -> Int {
let value: Int = 5
match value {
99999999999999999999999 => { return 1 }
_ => { return 0 }
}
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec!["integer literal `99999999999999999999999` does not fit any integer type".to_string()]
    );
}

#[test]
fn accepts_integer_literals_every_integer_type_can_hold() {
    let diagnostics = integer_literal_diagnostics(
        r#"
fn main() -> Int {
let signed_min: I64 = -9223372036854775808
let unsigned_max: U64 = 18446744073709551615
return 0
}
"#,
    );

    assert!(
        diagnostics.is_empty(),
        "expected every 64-bit boundary literal to pass, got {diagnostics:?}"
    );
}
