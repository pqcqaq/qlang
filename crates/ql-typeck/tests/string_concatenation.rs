mod support;

use support::diagnostics;

/// `+` 只重载数值与指针，字符串拼接没有 lowering。
///
/// 这组测试钉住两件事：`String + String` 仍然报原来的"要数值操作数"，以及这条
/// 诊断带上指向 `concat` 的 note（否则用户只能自己猜到库层去）。数值加法不受
/// 影响，避免为了字符串把 `+` 重载成别的语义。
#[test]
fn concatenating_strings_with_plus_points_at_the_concat_method() {
    let diagnostics = diagnostics(
        r#"
fn compose(a: String, b: String) -> String {
    return a + b
}
"#,
    );

    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(
        diagnostics[0].message,
        "binary operator `+` expects numeric operands, found `String` and `String`"
    );
    assert!(
        diagnostics[0]
            .notes
            .iter()
            .any(|note| note.contains("a.concat(b)")
                && note.contains("use std.string.String.concat")),
        "expected the concat note, got {:?}",
        diagnostics[0].notes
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
