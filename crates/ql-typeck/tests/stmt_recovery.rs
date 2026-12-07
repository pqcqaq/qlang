//! S2 语句级诊断恢复的边界测试。
//!
//! typeck 的恢复粒度是语句：一条语句检查失败只吸收它自己的下游，块内后续语句
//! 继续检查。本文件钉住三条边界——（1）同一函数体内多条独立错误全部报出；
//! （2）未解析类型（`lower_type` 保守降级为 `Ty::Unknown`）只吸收该语句下游，
//! 不吞掉无关语句的错误；（3）嵌套块与返回位置的恢复不越过各自的边界。
//!
//! 注意：`diagnostic_messages` 只返回 typeck 诊断（resolve 的
//! `unresolved type` 在 `ResolutionMap::diagnostics` 里），所以这里的断言
//! 专门检查"级联是否被吸收"，而不是"未解析类型是否被报告"。

mod support;

use support::diagnostic_messages;

#[test]
fn independent_statement_errors_are_all_reported() {
    let diagnostics = diagnostic_messages(
        r#"
fn f() {
    let a: Int = "s"
    let b: Bool = 1
    let c: Int = true
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec![
            "local binding value has type mismatch: expected `Int`, found `String`".to_string(),
            "local binding value has type mismatch: expected `Bool`, found `Int`".to_string(),
            "local binding value has type mismatch: expected `Int`, found `Bool`".to_string(),
        ]
    );
}

#[test]
fn a_nested_block_error_does_not_skip_the_following_statement() {
    let diagnostics = diagnostic_messages(
        r#"
fn f() {
    if true {
        let a: Int = "s"
    }
    let b: Bool = 1
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec![
            "local binding value has type mismatch: expected `Int`, found `String`".to_string(),
            "local binding value has type mismatch: expected `Bool`, found `Int`".to_string(),
        ]
    );
}

#[test]
fn an_unresolved_annotation_only_absorbs_its_own_statement() {
    let diagnostics = diagnostic_messages(
        r#"
fn f() {
    let a: Missing = 1
    let b: Int = true
}
"#,
    );

    // 未解析注解保守降级为吸收型：不产生 `expected `Missing`, found `Int``
    // 之类的级联；紧随其后的独立语句错误仍然照常报出。
    assert_eq!(
        diagnostics,
        vec!["local binding value has type mismatch: expected `Int`, found `Bool`".to_string()]
    );
}

#[test]
fn multiple_unresolved_annotations_and_real_errors_are_each_reported_once() {
    let diagnostics = diagnostic_messages(
        r#"
fn f() {
    let a: Missing = 1
    let b: Other = 2
    let c: Int = "s"
    let d: Bool = 3
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec![
            "local binding value has type mismatch: expected `Int`, found `String`".to_string(),
            "local binding value has type mismatch: expected `Bool`, found `Int`".to_string(),
        ]
    );
}

#[test]
fn an_unresolved_return_type_does_not_cascade_into_the_return_value() {
    let diagnostics = diagnostic_messages(
        r#"
fn f() -> Missing {
    let a: Int = "s"
    return 1
}
"#,
    );

    // 返回类型未解析只吸收 `return` 这条语句的下游检查；
    // 函数体里另一条独立语句的错误不能被吞掉。
    assert_eq!(
        diagnostics,
        vec!["local binding value has type mismatch: expected `Int`, found `String`".to_string()]
    );
}

#[test]
fn an_unresolved_array_element_type_does_not_cascade_into_the_elements() {
    let diagnostics = diagnostic_messages(
        r#"
fn f() {
    let a: [Missing; 2] = [1, 2]
}
"#,
    );

    // 数组元素位置上的未解析类型同样降级为 `Ty::Unknown`，
    // 元素的检查被吸收，不再把未解析类型名级联成数组类型不匹配。
    assert_eq!(diagnostics, Vec::<String>::new());
}
