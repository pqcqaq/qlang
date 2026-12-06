mod support;

use support::diagnostics;

/// M4.1：`String + String` 是编译器内建的拼接，结果类型是 `String`。
///
/// 这一层只钉类型：表达式通过、结果能装进 `String` 绑定、可以链式再相加。
/// 真正的分配与字节复制在 MIR/codegen 层，由 IR 金样与可执行例子覆盖。
#[test]
fn adding_two_strings_is_allowed_and_has_string_type() {
    let diagnostics = diagnostics(
        r#"
fn compose(a: String, b: String) -> String {
    let joined: String = a + b
    return joined
}

fn chained(a: String, b: String, c: String) -> String {
    let joined: String = a + b + c
    return joined
}

fn literals() -> String {
    let joined: String = "left" + "right"
    return joined
}
"#,
    );

    assert_eq!(diagnostics, Vec::new(), "got {diagnostics:?}");
}

/// `+` 只把「两边都是 String」这一种组合变成拼接；混入数值仍走原来的
/// 数值重载诊断，并且不再附带指向 `concat` 的 note（那条 note 对混合组合
/// 不成立）。
#[test]
fn adding_a_string_and_an_integer_keeps_the_numeric_diagnostic() {
    let diagnostics = diagnostics(
        r#"
fn mixed(a: String, b: Int) -> String {
    return a + b
}
"#,
    );

    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(
        diagnostics[0].message,
        "binary operator `+` expects numeric operands, found `String` and `Int`"
    );
    assert!(
        diagnostics[0].notes.is_empty(),
        "mixed String/Int must not carry the concat note, got {:?}",
        diagnostics[0].notes
    );
}

#[test]
fn adding_an_unknown_generic_parameter_and_a_string_keeps_the_numeric_diagnostic() {
    let diagnostics = diagnostics(
        r#"
fn generic[T](value: T) -> String {
    return value + "x"
}
"#,
    );

    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert!(
        diagnostics[0].message.contains("expects numeric operands"),
        "an unknown `T` must not be treated as `String`, got {:?}",
        diagnostics[0].message
    );
}

#[test]
fn adding_integers_keeps_the_numeric_operator_without_a_string_note() {
    let diagnostics = diagnostics(
        r#"
fn total(a: Int, b: Int) -> Int {
    return a + b
}
"#,
    );

    assert_eq!(diagnostics, Vec::new());
}
