//! 长度泛型数组 `[T; N]` 在类型检查阶段的调用记录与冲突诊断。
//!
//! 默认路径（文本特化）与单体实例化路径共用这套类型检查：调用点必须能把
//! 长度参数 `N` 绑定到一个具体的数组长度，才能让后面的实例化键和 ABI 都
//! 具体化；同一个调用里同一个长度参数被两个不同长度钉住时要给出明确诊断，
//! 而不是留到后端报“只能当函数调用用”。

mod support;

use support::diagnostic_messages;

fn assert_no_diagnostics(source: &str) {
    let diagnostics = diagnostic_messages(source);
    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_one_concrete_length_for_every_call() {
    assert_no_diagnostics(
        r#"
fn first[T, N](values: [T; N]) -> T {
    return values[0]
}

fn sum_int[N](values: [Int; N]) -> Int {
    var total = 0
    for value in values {
        total = total + value
    }
    return total
}

fn main() -> Int {
    let a: [Int; 3] = [1, 2, 3]
    let b: [Int; 4] = [10, 20, 30, 40]
    return first(a) + sum_int(a) + sum_int(b)
}
"#,
    );
}

#[test]
fn accepts_a_generic_body_that_delegates_the_same_length() {
    assert_no_diagnostics(
        r#"
fn inner[T, N](values: [T; N]) -> [T; N] {
    return values
}

fn outer[T, N](values: [T; N]) -> [T; N] {
    return inner(values)
}

fn main() -> Int {
    let a: [Int; 3] = [1, 2, 3]
    let b: [Int; 3] = outer(a)
    return b[0]
}
"#,
    );
}

#[test]
fn reports_conflicting_length_arguments_at_the_call() {
    let diagnostics = diagnostic_messages(
        r#"
fn same_len[N](xs: [Int; N], ys: [Int; N]) -> Int {
    return N
}

fn main() -> Int {
    let a: [Int; 3] = [1, 2, 3]
    let b: [Int; 4] = [1, 2, 3, 4]
    return same_len(a, b)
}
"#,
    );
    assert_eq!(
        diagnostics,
        vec!["array length argument `4` conflicts with `3` for `N`".to_string()],
        "a call may not pin one length parameter to two different lengths"
    );
}
